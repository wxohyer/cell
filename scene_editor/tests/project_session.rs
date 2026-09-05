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
            "project.resource.duplicate",
            "project.resource.create",
            "project.resource.delete",
            "project.resource.restore",
            "asset.view",
            "project.checkpoint",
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

#[test]
fn dirty_scene_copy_uses_one_identity_mapping_and_keeps_source_and_checkpoint_history() {
    pollster::block_on(async {
        let mut fixture = Fixture::new().await;
        let create = fixture.action(
            scene_root_ref(fixture.scene),
            "scene.entity_create",
            [(name("scene.name"), SemanticValue::Text("Saved root".into()))].into(),
            0,
        );
        fixture.execute(create, None).await;
        fixture
            .execute(
                ProjectCommand::CommitWorkingCopy {
                    asset: fixture.scene,
                    message: "baseline".into(),
                },
                None,
            )
            .await;
        let adapter = SceneProjectAdapter::new();
        let source_scene = adapter
            .decode(&fixture.session.state().working_copies[&fixture.scene].bytes)
            .unwrap();
        let source_root = source_scene.roots[0];
        let create = fixture.action(
            entity_ref(fixture.scene, source_root),
            "scene.entity_create",
            [(
                name("scene.name"),
                SemanticValue::Text("Unsaved child".into()),
            )]
            .into(),
            fixture.session.state().working_copies[&fixture.scene].revision,
        );
        fixture.execute(create, None).await;
        let before = fixture.session.state().clone();
        let request = fixture.request(
            ProjectCommand::DuplicateAssets {
                assets: vec![fixture.scene],
                destination: ProjectEntryRef::Folder {
                    path: AssetPath::new("Scenes").unwrap(),
                },
            },
            None,
        );
        let preview = fixture.session.prepare(&request).await.unwrap();
        let copied_id = preview.affected_assets[0];
        assert_eq!(fixture.session.state(), &before);
        let result = fixture.session.execute(&request).await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.diagnostics
        );
        assert_eq!(
            &fixture.session.state().catalog.assets[&fixture.scene],
            &before.catalog.assets[&fixture.scene]
        );
        assert_eq!(
            &fixture.session.state().working_copies[&fixture.scene],
            &before.working_copies[&fixture.scene]
        );
        let copy = &fixture.session.state().working_copies[&copied_id];
        assert!(copy.dirty);
        let draft = adapter.decode(&copy.bytes).unwrap();
        let target = &fixture.session.state().catalog.assets[&copied_id];
        let path: VirtualPath = format!("project://Content/{}", target.path.as_str())
            .parse()
            .unwrap();
        let saved_bytes = fixture
            .session
            .storage()
            .read(&path, &OperationContext::default())
            .unwrap();
        let saved = adapter.decode(&saved_bytes).unwrap();
        assert_eq!(saved.entities.len(), 1);
        assert_eq!(draft.entities.len(), 2);
        assert_eq!(saved.roots, draft.roots);
        assert_ne!(saved.roots[0], source_root);
        assert_eq!(
            saved.entities[&saved.roots[0]].components,
            draft.entities[&draft.roots[0]].components
        );
        assert!(
            draft
                .entities
                .keys()
                .all(|id| !source_scene.entities.contains_key(id))
        );
        let copied_revision = target.current_revision.unwrap();
        fixture
            .execute(
                ProjectCommand::CreateCheckpoint {
                    message: "copy baseline".into(),
                },
                None,
            )
            .await;
        fixture.execute(ProjectCommand::Undo, None).await;
        assert!(
            fixture
                .session
                .state()
                .catalog
                .retired_assets
                .contains_key(&copied_id)
        );
        assert!(
            fixture
                .session
                .state()
                .catalog
                .revisions
                .contains_key(&copied_revision)
        );
        assert!(
            fixture
                .session
                .state()
                .catalog
                .checkpoints
                .values()
                .any(|checkpoint| checkpoint.revisions.get(&copied_id) == Some(&copied_revision))
        );
        fixture.execute(ProjectCommand::Redo, None).await;
        assert_eq!(
            adapter
                .decode(&fixture.session.state().working_copies[&copied_id].bytes)
                .unwrap(),
            draft
        );
        let storage = fixture.session.into_storage();
        let reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(200_000),
            Default::default(),
        )
        .await
        .unwrap();
        assert_eq!(
            adapter
                .decode(&reopened.state().working_copies[&copied_id].bytes)
                .unwrap(),
            draft
        );
        assert_eq!(
            reopened
                .storage()
                .read(&path, &OperationContext::default())
                .unwrap(),
            saved_bytes
        );
    });
}

#[test]
fn never_saved_scene_copy_stays_a_draft_and_remaps_internal_but_not_external_references() {
    pollster::block_on(async {
        let mut fixture = Fixture::new().await;
        let create = fixture.action(
            scene_root_ref(fixture.scene),
            "scene.entity_create",
            [(name("scene.name"), SemanticValue::Text("Unsaved".into()))].into(),
            0,
        );
        fixture.execute(create, None).await;
        let source = fixture.session.state().working_copies[&fixture.scene].clone();
        let command = fixture.request(
            ProjectCommand::DuplicateAssets {
                assets: vec![fixture.scene],
                destination: ProjectEntryRef::Folder {
                    path: AssetPath::new("Scenes").unwrap(),
                },
            },
            None,
        );
        let prepared = fixture.session.prepare(&command).await.unwrap();
        let copied = prepared.affected_assets[0];
        assert_eq!(
            fixture.session.execute(&command).await.status,
            ProjectCommandStatus::Applied
        );
        assert!(
            fixture.session.state().catalog.assets[&copied]
                .current_revision
                .is_none()
        );
        assert!(fixture.session.state().working_copies[&copied].dirty);
        assert_eq!(
            fixture.session.state().working_copies[&fixture.scene],
            source
        );
        let path: VirtualPath = format!(
            "project://Content/{}",
            fixture.session.state().catalog.assets[&copied]
                .path
                .as_str()
        )
        .parse()
        .unwrap();
        assert!(fixture.session.storage().metadata(&path).is_err());
    });

    use cell_project::ProjectDomainAdapter;
    use scene_editor::SceneValue;
    let mut ids = SequenceIdGenerator::new(800_000);
    let source = ids.generate();
    let destination = ids.generate();
    let internal_asset = ids.generate();
    let internal_copy = ids.generate();
    let external_asset = ids.generate();
    let mut scene = SceneDocument::new("References");
    let root = scene.create_entity(&mut ids, None, "root").unwrap();
    scene
        .add_component(
            &mut ids,
            root,
            SceneComponentKind::Custom {
                type_name: "Links".into(),
                properties: [
                    ("self".into(), SceneValue::Entity(root)),
                    ("copied".into(), SceneValue::Asset(internal_asset)),
                    ("external".into(), SceneValue::Asset(external_asset)),
                    ("literal".into(), SceneValue::Text(root.to_string())),
                ]
                .into(),
            },
        )
        .unwrap();
    let adapter = SceneProjectAdapter::new();
    let bytes = adapter
        .duplicate_document(
            source,
            destination,
            &adapter.encode(&scene).unwrap(),
            &[(source, destination), (internal_asset, internal_copy)].into(),
        )
        .unwrap();
    let copied = adapter.decode(&bytes).unwrap();
    let properties = copied
        .components
        .values()
        .find_map(|component| {
            if let SceneComponentKind::Custom { properties, .. } = &component.kind {
                Some(properties)
            } else {
                None
            }
        })
        .unwrap();
    assert_eq!(properties["self"], SceneValue::Entity(copied.roots[0]));
    assert_eq!(properties["copied"], SceneValue::Asset(internal_copy));
    assert_eq!(properties["external"], SceneValue::Asset(external_asset));
    assert_eq!(properties["literal"], SceneValue::Text(root.to_string()));
}

#[test]
fn prepared_action_applies_reviewed_identity_and_rejects_stale_or_other_sessions() {
    pollster::block_on(async {
        let mut fixture = Fixture::new().await;
        let command = fixture.action(
            scene_root_ref(fixture.scene),
            "scene.entity_create",
            BTreeMap::from([(
                name("scene.name"),
                SemanticValue::Text("Reviewed entity".into()),
            )]),
            0,
        );
        let mut request = fixture.request(command, None);
        let before = fixture.session.state().clone();
        let history = fixture.session.history_state();
        let plan = fixture.session.prepare_command(&request).await.unwrap();
        let reviewed = plan.changes().to_vec();
        assert!(!reviewed.is_empty());
        assert_eq!(fixture.session.state(), &before);
        assert_eq!(fixture.session.history_state(), history);
        if let ProjectCommand::ApplySemanticAction { request, .. } = &mut request.command {
            request.arguments.insert(
                name("scene.name"),
                SemanticValue::Text("Unreviewed replacement".into()),
            );
        }
        let result = fixture.session.apply_prepared(plan).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        assert_eq!(result.diff.changes, reviewed);
        let document = SceneProjectAdapter::new()
            .decode(&fixture.session.state().working_copies[&fixture.scene].bytes)
            .unwrap();
        assert_eq!(
            document.entities[&document.roots[0]].name,
            "Reviewed entity"
        );
        let command = fixture.action(
            scene_root_ref(fixture.scene),
            "scene.entity_create",
            BTreeMap::from([(
                name("scene.name"),
                SemanticValue::Text("Stale entity".into()),
            )]),
            1,
        );
        let request = fixture.request(command.clone(), None);
        let stale = fixture.session.prepare_command(&request).await.unwrap();
        let other_plan = fixture.session.prepare_command(&request).await.unwrap();
        let mut other = Fixture::new().await;
        let other_before = other.session.state().clone();
        assert_eq!(
            other.session.apply_prepared(other_plan).await.status,
            ProjectCommandStatus::Conflict
        );
        assert_eq!(other.session.state(), &other_before);
        fixture.execute(command, None).await;
        let after = fixture.session.state().clone();
        assert_eq!(
            fixture.session.apply_prepared(stale).await.status,
            ProjectCommandStatus::Conflict
        );
        assert_eq!(fixture.session.state(), &after);
    });
}

#[test]
fn scene_discovery_affordances_and_prepared_diff_follow_current_document() {
    use cell_project::ProjectDomainQuery;
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let query = ProjectDomainQuery::new(f.scene);
        let before = f.session.query_domain(&f.principal, &query).await.unwrap();
        assert_eq!(before.schema.operations.len(), 10);
        assert!(f.session.state().working_copies.is_empty());
        let command = f.action(
            before.snapshot.nodes[0].reference.clone(),
            "scene.entity_create",
            [(name("scene.name"), SemanticValue::Text("Discovered".into()))].into(),
            0,
        );
        let request = f.request(command, None);
        let plan = f.session.prepare_command(&request).await.unwrap();
        let diff = plan.changes().to_vec();
        let result = f.session.apply_prepared(plan).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(result.diff.changes, diff);
        let after = f.session.query_domain(&f.principal, &query).await.unwrap();
        assert!(after.dirty);
        assert_eq!(after.snapshot.nodes.len(), 3);
        let transform = after
            .snapshot
            .nodes
            .iter()
            .find(|node| node.kind.as_str() == "scene.component.transform")
            .unwrap();
        assert!(
            !transform
                .affordances
                .iter()
                .any(|action| action.operation.as_str() == "scene.component_remove")
        );
        f.execute(ProjectCommand::Undo, None).await;
        assert_eq!(
            f.session
                .query_domain(&f.principal, &query)
                .await
                .unwrap()
                .snapshot
                .nodes
                .len(),
            1
        );
        f.execute(ProjectCommand::Redo, None).await;
        let mut reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::ReadOnly,
            SequenceIdGenerator::new(80_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(SceneProjectAdapter::new()))
            .unwrap();
        assert_eq!(
            reopened
                .query_domain(&f.principal, &query)
                .await
                .unwrap()
                .snapshot
                .nodes
                .len(),
            3
        );
    });
}
