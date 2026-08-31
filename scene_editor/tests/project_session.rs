use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyId, PolicyRule, PrincipalContext, ScopePath, SubjectSelector};
use cell_project::{
    ProjectAccessMode, ProjectCommand, ProjectCommandId, ProjectCommandRequest,
    ProjectCommandStatus, ProjectEntryRef, ProjectResourceSession, ProjectResourceState,
};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRequestId, SemanticValue};
use cell_storage::{MemoryStorage, OperationContext, Storage, VirtualPath};
use db::{AssetId, AssetKind, AssetPath, AssetRecord, ProjectId, ResourceCatalog};
use scene_editor::{
    SceneComponentKind, SceneDocument, SceneProjectAdapter, entity_ref, scene_root_ref,
};

struct Fixture {
    principal: PrincipalContext,
    ids: SequenceIdGenerator,
    scene: AssetId,
    prefab: AssetId,
    model: AssetId,
    material: AssetId,
    animation: AssetId,
    session: ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
}

impl Fixture {
    async fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(1_000);
        let project = ids.generate::<ProjectId>();
        let scene = ids.generate();
        let prefab = ids.generate();
        let model = ids.generate();
        let material = ids.generate();
        let animation = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(project, "Scene Domain");
        let now = chrono::Utc::now();
        for (id, kind, path) in [
            (scene, AssetKind::Scene, "Scenes/Main.scene"),
            (prefab, AssetKind::Prefab, "Prefabs/Robot.prefab"),
            (model, AssetKind::Model, "Models/Robot.glb"),
            (material, AssetKind::Material, "Materials/Robot.material"),
            (
                animation,
                AssetKind::Animation,
                "Animations/RobotIdle.animation",
            ),
        ] {
            catalog.assets.insert(
                id,
                AssetRecord {
                    id,
                    kind,
                    path: AssetPath::new(path).unwrap(),
                    display_name: path.rsplit('/').next().unwrap().into(),
                    tags: BTreeSet::new(),
                    current_revision: None,
                    created_at: now,
                    updated_at: now,
                },
            );
        }
        let scope = "project"
            .parse::<ScopePath>()
            .unwrap()
            .child(project.to_string())
            .unwrap();
        for capability in [
            "project.domain.edit",
            "project.domain.commit",
            "project.resource.rename",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate::<PolicyId>(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    scope.clone(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        let mut session = ProjectResourceSession::create(
            MemoryStorage::default(),
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(10_000),
            Default::default(),
        )
        .await
        .unwrap();
        session
            .register_domain_adapter(Arc::new(SceneProjectAdapter::new()))
            .unwrap();
        Self {
            principal,
            ids: SequenceIdGenerator::new(20_000),
            scene,
            prefab,
            model,
            material,
            animation,
            session,
        }
    }

    fn request(
        &mut self,
        command: ProjectCommand,
        merge_key: Option<String>,
    ) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.ids.generate::<ProjectCommandId>(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: format!("{command:?}"),
            merge_key,
            dry_run: false,
            command,
        }
    }

    async fn execute(&mut self, command: ProjectCommand, merge_key: Option<String>) {
        let request = self.request(command, merge_key);
        let result = self.session.execute(&request).await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.diagnostics
        );
    }

    fn action(
        &mut self,
        target: cell_semantics::SemanticRef,
        operation: &str,
        arguments: BTreeMap<SemanticName, SemanticValue>,
        revision: u64,
    ) -> ProjectCommand {
        ProjectCommand::ApplySemanticAction {
            asset: self.scene,
            request: SemanticActionRequest {
                request_id: self.ids.generate::<SemanticRequestId>(),
                target,
                operation: name(operation),
                arguments,
                expected_revision: Some(revision),
                dry_run: false,
            },
        }
    }
}

#[test]
fn scene_prefab_components_transform_and_explorer_share_history() {
    pollster::block_on(async {
        let mut fixture = Fixture::new().await;
        let create = fixture.action(
            scene_root_ref(fixture.scene),
            "scene.entity_create",
            BTreeMap::from([(name("scene.name"), SemanticValue::Text("Camera Rig".into()))]),
            0,
        );
        fixture.execute(create, None).await;
        let adapter = SceneProjectAdapter::new();
        let scene = adapter
            .decode(&fixture.session.state().working_copies[&fixture.scene].bytes)
            .unwrap();
        let entity = scene.roots[0];

        let transform = |x: f64, revision: u64, fixture: &mut Fixture| {
            fixture.action(
                entity_ref(fixture.scene, entity),
                "scene.transform_set",
                transform_arguments(x, 2.0, 3.0),
                revision,
            )
        };
        let first_transform = transform(1.0, 1, &mut fixture);
        fixture
            .execute(first_transform, Some(format!("scene.transform:{entity}")))
            .await;
        let history_after_first_transform = fixture.session.history_state().undo_len;
        let second_transform = transform(5.0, 2, &mut fixture);
        fixture
            .execute(second_transform, Some(format!("scene.transform:{entity}")))
            .await;
        assert_eq!(
            fixture.session.history_state().undo_len,
            history_after_first_transform,
            "continuous Gizmo writes must merge"
        );

        let add_renderer = fixture.action(
            entity_ref(fixture.scene, entity),
            "scene.component_add",
            BTreeMap::from([
                (
                    name("scene.component_kind"),
                    SemanticValue::Text("skinned_mesh_renderer".into()),
                ),
                (
                    name("scene.model"),
                    SemanticValue::Text(fixture.model.to_string()),
                ),
                (
                    name("scene.materials"),
                    SemanticValue::List(vec![SemanticValue::Text(fixture.material.to_string())]),
                ),
            ]),
            3,
        );
        fixture.execute(add_renderer, None).await;
        let add_animator = fixture.action(
            entity_ref(fixture.scene, entity),
            "scene.component_add",
            BTreeMap::from([
                (
                    name("scene.component_kind"),
                    SemanticValue::Text("animator".into()),
                ),
                (
                    name("scene.clips"),
                    SemanticValue::List(vec![SemanticValue::Text(fixture.animation.to_string())]),
                ),
            ]),
            4,
        );
        fixture.execute(add_animator, None).await;
        let instantiate = fixture.action(
            scene_root_ref(fixture.scene),
            "scene.prefab_instantiate",
            BTreeMap::from([
                (
                    name("scene.prefab"),
                    SemanticValue::Text(fixture.prefab.to_string()),
                ),
                (
                    name("scene.name"),
                    SemanticValue::Text("Robot Prefab".into()),
                ),
            ]),
            5,
        );
        fixture.execute(instantiate, None).await;
        fixture
            .execute(
                ProjectCommand::RenameEntry {
                    target: ProjectEntryRef::Asset { id: fixture.scene },
                    name: "Gameplay.scene".into(),
                },
                None,
            )
            .await;

        let edited = adapter
            .decode(&fixture.session.state().working_copies[&fixture.scene].bytes)
            .unwrap();
        assert_eq!(edited.transform(entity).unwrap().translation[0], 5.0);
        assert!(edited.entities.values().any(|entity| {
            entity
                .prefab_source
                .as_ref()
                .is_some_and(|source| source.prefab == fixture.prefab)
        }));
        assert!(edited.components.values().any(|component| {
            matches!(
                &component.kind,
                SceneComponentKind::SkinnedMeshRenderer { model, materials, .. }
                    if *model == fixture.model && materials == &[fixture.material]
            )
        }));
        assert!(edited.components.values().any(|component| {
            matches!(
                &component.kind,
                SceneComponentKind::Animator { clips, .. } if clips == &[fixture.animation]
            )
        }));

        fixture.execute(ProjectCommand::Undo, None).await;
        assert_eq!(
            fixture.session.state().catalog.assets[&fixture.scene]
                .path
                .as_str(),
            "Scenes/Main.scene"
        );
        fixture.execute(ProjectCommand::Redo, None).await;
        fixture
            .execute(
                ProjectCommand::CommitWorkingCopy {
                    asset: fixture.scene,
                    message: "Save Scene".into(),
                },
                None,
            )
            .await;
        let saved = &fixture.session.state().working_copies[&fixture.scene];
        assert!(!saved.dirty);
        let source: VirtualPath = "project://Content/Scenes/Gameplay.scene".parse().unwrap();
        assert_eq!(
            fixture
                .session
                .storage()
                .read(&source, &OperationContext::default())
                .unwrap(),
            saved.bytes
        );

        let storage = fixture.session.into_storage();
        let reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(30_000),
            Default::default(),
        )
        .await
        .unwrap();
        let reopened_scene = adapter
            .decode(&reopened.state().working_copies[&fixture.scene].bytes)
            .unwrap();
        assert_eq!(
            reopened_scene.transform(entity).unwrap().translation[0],
            5.0
        );
        assert!(!reopened.history_state().can_undo);
    });
}

#[test]
fn thousand_entity_scene_roundtrips_deterministically() {
    let mut ids = SequenceIdGenerator::default();
    let mut scene = SceneDocument::new("Large");
    for index in 0..1_000 {
        scene
            .create_entity(&mut ids, None, format!("Entity {index:04}"))
            .unwrap();
    }
    let adapter = SceneProjectAdapter::new();
    let first = adapter.encode(&scene).unwrap();
    let decoded = adapter.decode(&first).unwrap();
    let second = adapter.encode(&decoded).unwrap();
    assert_eq!(first, second);
    assert_eq!(decoded.entities.len(), 1_000);
    assert_eq!(decoded.components.len(), 1_000);
}

fn transform_arguments(x: f64, y: f64, z: f64) -> BTreeMap<SemanticName, SemanticValue> {
    BTreeMap::from([
        (name("scene.translation_x"), SemanticValue::Number(x)),
        (name("scene.translation_y"), SemanticValue::Number(y)),
        (name("scene.translation_z"), SemanticValue::Number(z)),
        (name("scene.rotation_x"), SemanticValue::Number(0.0)),
        (name("scene.rotation_y"), SemanticValue::Number(0.0)),
        (name("scene.rotation_z"), SemanticValue::Number(0.0)),
        (name("scene.rotation_w"), SemanticValue::Number(1.0)),
        (name("scene.scale_x"), SemanticValue::Number(1.0)),
        (name("scene.scale_y"), SemanticValue::Number(1.0)),
        (name("scene.scale_z"), SemanticValue::Number(1.0)),
    ])
}

fn name(value: &str) -> SemanticName {
    SemanticName::new(value).unwrap()
}
