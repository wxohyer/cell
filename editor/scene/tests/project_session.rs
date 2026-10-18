use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cell_3d::document::{SceneComponentKind, SceneDocument};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyId, PolicyRule, PrincipalContext, ScopePath, SubjectSelector};
use cell_project::{
    ProjectAccessMode, ProjectCommand, ProjectCommandId, ProjectCommandRequest,
    ProjectCommandStatus, ProjectEntryRef, ProjectResourceSession, ProjectResourceState,
};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRequestId, SemanticValue};
use cell_storage::{MemoryStorage, OperationContext, Storage, VirtualPath};
use db::{AssetId, AssetKind, AssetPath, AssetRecord, ProjectId, ResourceCatalog};
use scene_editor::{SceneProjectAdapter, entity_ref, scene_root_ref};

struct Fixture {
    principal: PrincipalContext,
    ids: SequenceIdGenerator,
    scene: AssetId,
    prefab: AssetId,
    model: AssetId,
    animation: AssetId,
    session: ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
}

// Freeze the baseline operation IDs, not only its old 89/87 cardinalities.
// Reviewed additions are tested separately so a missing old operation cannot be
// hidden by a newly registered command with the same total count.
const BASELINE_SCENE_OPERATIONS: [&str; 89] = [
    "behavior.binding_create",
    "behavior.binding_remove",
    "behavior.ensure",
    "behavior.event_create",
    "behavior.event_delete",
    "behavior.event_handler_bind",
    "behavior.event_handler_ensure",
    "behavior.event_set",
    "behavior.extract_shared",
    "behavior.function_create",
    "behavior.graph_create",
    "behavior.graph_delete",
    "behavior.graph_rename",
    "behavior.handler_remove",
    "behavior.host_node_create",
    "behavior.import_create",
    "behavior.import_refresh",
    "behavior.import_remove",
    "behavior.interface_create",
    "behavior.interface_delete",
    "behavior.interface_set",
    "behavior.local_bind",
    "behavior.local_create",
    "behavior.local_delete",
    "behavior.local_reference_create",
    "behavior.local_set",
    "behavior.remove",
    "behavior.resource_bind",
    "behavior.slot_initial_remove",
    "behavior.slot_initial_set",
    "behavior.source_set",
    "behavior.task_create",
    "behavior.type_create",
    "behavior.type_delete",
    "behavior.type_set",
    "behavior.variable_create",
    "behavior.variable_delete",
    "behavior.variable_set",
    "blueprint.node_create",
    "blueprint.node_delete",
    "blueprint.node_move",
    "blueprint.pin_connect",
    "blueprint.pin_disconnect",
    "blueprint.property_set",
    "scene.area_light_create",
    "scene.area_light_set",
    "scene.asset_reference_set",
    "scene.audio_listener_add",
    "scene.audio_listener_set",
    "scene.audio_source_add",
    "scene.audio_source_create",
    "scene.audio_source_set",
    "scene.camera_add",
    "scene.camera_controller_add",
    "scene.camera_controller_remove",
    "scene.camera_controller_replace",
    "scene.camera_controller_set",
    "scene.camera_create",
    "scene.camera_main_set",
    "scene.camera_set",
    "scene.component_add",
    "scene.component_property_set",
    "scene.component_remove",
    "scene.controlled_camera_create",
    "scene.curve_closed_set",
    "scene.curve_create",
    "scene.curve_make_editable",
    "scene.curve_set",
    "scene.effect_add",
    "scene.effect_instantiate",
    "scene.effect_set",
    "scene.entities_clone",
    "scene.entities_delete",
    "scene.entity_active_set",
    "scene.entity_clone",
    "scene.entity_create",
    "scene.entity_delete",
    "scene.entity_rename",
    "scene.entity_reorder",
    "scene.entity_reparent",
    "scene.fragment_paste",
    "scene.gaussian_instantiate",
    "scene.light_create",
    "scene.light_set",
    "scene.material_binding_set",
    "scene.parametric_mesh_create",
    "scene.parametric_mesh_set",
    "scene.prefab_instantiate",
    "scene.transform_set",
];
const SHARED_AUTHORING_ADDITIONS: [(&str, &str); 7] = [
    ("behavior.function_extract", "blueprint.graph"),
    ("blueprint.fragment_paste", "blueprint.graph"),
    ("blueprint.node_clone", "blueprint.node"),
    ("blueprint.nodes_delete", "blueprint.graph"),
    ("blueprint.nodes_duplicate", "blueprint.graph"),
    ("blueprint.nodes_move", "blueprint.graph"),
    ("blueprint.organize", "blueprint.graph"),
];
// Already registered before the Cell Player refactor; the old inventory omitted
// these three exact-library authoring operations. They do not grant execution.
const LIBRARY_AUTHORING_OPERATIONS: [(&str, &str); 3] = [
    ("blueprint.library_call_create", "blueprint.graph"),
    ("blueprint.library_call_rebind", "blueprint.node"),
    ("blueprint.library_error_mode", "blueprint.node"),
];
const SCENE_ONLY_OPERATIONS: [&str; 3] = [
    "scene.audio_listener_main_set",
    "scene.camera_main_set",
    "scene.prefab_instantiate",
];

fn assert_current_host_operation_inventory(
    schema: &cell_project::ProjectDomainSchema,
    prefab: bool,
) {
    assert_eq!(
        schema.domain.as_str(),
        if prefab { "cell.prefab" } else { "cell.scene" }
    );
    let translate = |operation: &str| {
        if prefab && let Some(suffix) = operation.strip_prefix("scene.") {
            format!("prefab.{suffix}")
        } else {
            operation.to_owned()
        }
    };
    let mut expected: BTreeSet<String> = BASELINE_SCENE_OPERATIONS
        .iter()
        .filter(|operation| !prefab || !SCENE_ONLY_OPERATIONS.contains(operation))
        .map(|operation| translate(operation))
        .collect();
    assert_eq!(expected.len(), if prefab { 87 } else { 89 });
    for (operation, target_kind) in SHARED_AUTHORING_ADDITIONS {
        assert!(
            expected.insert(operation.to_owned()),
            "addition duplicates baseline: {operation}"
        );
        let registered = schema
            .operations
            .iter()
            .find(|entry| entry.action.operation.as_str() == operation)
            .unwrap_or_else(|| panic!("missing shared authoring operation: {operation}"));
        let kinds: BTreeSet<_> = registered
            .target_kinds
            .iter()
            .map(|kind| kind.as_str())
            .collect();
        assert_eq!(
            kinds,
            BTreeSet::from([target_kind]),
            "wrong target scope: {operation}"
        );
    }
    for (operation, target_kind) in LIBRARY_AUTHORING_OPERATIONS {
        assert!(expected.insert(operation.to_owned()));
        let registered = schema
            .operations
            .iter()
            .find(|entry| entry.action.operation.as_str() == operation)
            .unwrap_or_else(|| panic!("missing exact-library author operation: {operation}"));
        assert_eq!(
            registered
                .target_kinds
                .iter()
                .map(|kind| kind.as_str())
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([target_kind])
        );
        assert_eq!(
            registered
                .action
                .permission
                .as_ref()
                .map(|permission| permission.as_str()),
            Some("project.domain.edit")
        );
        assert!(registered.action.reversible);
        assert_eq!(
            registered.action.risk,
            cell_semantics::ActionRisk::Reversible
        );
        let parameter = |name: &str| {
            registered
                .action
                .parameters
                .iter()
                .find(|parameter| parameter.name.as_str() == name)
                .unwrap_or_else(|| panic!("missing {operation} parameter {name}"))
        };
        match operation {
            "blueprint.library_call_create" => {
                for name in ["blueprint.library_spec", "blueprint.callable_ref"] {
                    assert!(parameter(name).schema.required);
                    assert_eq!(
                        parameter(name).schema.kind,
                        Some(cell_semantics::SemanticValueKind::Text)
                    );
                }
                assert!(!parameter("blueprint.package_source").schema.required);
            }
            "blueprint.library_call_rebind" => assert_eq!(
                parameter("blueprint.rebind_mode").schema.allowed,
                vec![
                    cell_semantics::SemanticValue::Text("restore_exact".into()),
                    cell_semantics::SemanticValue::Text("compatible_upgrade".into())
                ]
            ),
            "blueprint.library_error_mode" => assert_eq!(
                parameter("blueprint.error_mode").schema.allowed,
                vec![
                    cell_semantics::SemanticValue::Text("propagate".into()),
                    cell_semantics::SemanticValue::Text("capture_business".into())
                ]
            ),
            _ => unreachable!(),
        }
    }
    // The subtree plane is an entity property in both host domains. Preserve the
    // frozen baseline set and add this specific reviewed command explicitly.
    let section_operation = translate("scene.section_plane_set");
    assert!(expected.insert(section_operation.clone()));
    let section = schema
        .operations
        .iter()
        .find(|entry| entry.action.operation.as_str() == section_operation)
        .expect("Scene and Prefab must expose the entity subtree section command");
    assert_eq!(
        section
            .target_kinds
            .iter()
            .map(|kind| kind.as_str())
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([if prefab {
            "prefab.entity"
        } else {
            "scene.entity"
        }])
    );
    assert!(section.action.reversible);
    assert_eq!(section.action.parameters.len(), 1);
    let parameter = &section.action.parameters[0];
    assert_eq!(parameter.name.as_str(), translate("scene.section_plane"));
    assert!(parameter.schema.required);
    assert_eq!(
        parameter.schema.kind, None,
        "the exact parameter accepts JSON Text or Null for inheritance"
    );
    if !prefab {
        assert!(expected.insert("scene.audio_listener_main_set".into()));
        let listener = schema
            .operations
            .iter()
            .find(|entry| entry.action.operation.as_str() == "scene.audio_listener_main_set")
            .expect("Scene must expose its authored main listener");
        assert_eq!(
            listener
                .target_kinds
                .iter()
                .map(|kind| kind.as_str())
                .collect::<BTreeSet<_>>(),
            BTreeSet::from(["scene.document"])
        );
    }
    let actual: BTreeSet<String> = schema
        .operations
        .iter()
        .map(|entry| entry.action.operation.as_str().to_owned())
        .collect();
    assert_eq!(
        actual.len(),
        schema.operations.len(),
        "operation IDs must be unique"
    );
    assert_eq!(expected.len(), if prefab { 98 } else { 101 });
    let missing: Vec<_> = expected.difference(&actual).cloned().collect();
    let unexpected: Vec<_> = actual.difference(&expected).cloned().collect();
    assert_eq!(
        actual, expected,
        "missing operations: {missing:?}; unexpected operations: {unexpected:?}"
    );
    if prefab {
        for operation in SCENE_ONLY_OPERATIONS {
            assert!(
                !actual.contains(&translate(operation)),
                "Scene-only operation leaked into Prefab: {operation}"
            );
        }
        assert!(
            actual
                .iter()
                .all(|operation| !operation.starts_with("scene."))
        );
        assert!(
            schema
                .operations
                .iter()
                .flat_map(|entry| &entry.target_kinds)
                .all(|kind| !kind.as_str().starts_with("scene.")),
            "Prefab targets must use their own namespace"
        );
    }
}

fn assert_section_affordances(snapshot: &cell_semantics::SemanticSnapshot, prefab: bool) {
    let prefix = if prefab { "prefab" } else { "scene" };
    let entity_kind = format!("{prefix}.entity");
    let operation = format!("{prefix}.section_plane_set");
    let property = name(&format!("{prefix}.section_plane"));
    let mut entities = 0;
    for node in &snapshot.nodes {
        let is_entity = node.reference.kind.as_str() == entity_kind;
        assert_eq!(
            node.affordances
                .iter()
                .any(|action| action.operation.as_str() == operation),
            is_entity,
            "section affordance must target the actual entity, never document/component/graph: {:?}",
            node.reference
        );
        if is_entity {
            entities += 1;
            assert_eq!(
                node.properties[&property].value,
                SemanticValue::Null,
                "fresh entity sections explicitly expose the inheritance value"
            );
        }
    }
    assert!(entities > 0, "target-scope proof requires a real entity");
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
                SceneComponentKind::SkinnedMeshRenderer { model, .. }
                    if *model == fixture.model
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
        assert!(
            std::str::from_utf8(&saved.bytes)
                .unwrap()
                .starts_with("{\n  ")
        );
        let source: VirtualPath = "project://Content/Scenes/Gameplay.scene".parse().unwrap();
        assert_eq!(
            fixture
                .session
                .storage()
                .read(&source, &OperationContext::default())
                .unwrap()
                .as_slice(),
            saved.bytes.as_slice()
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

    use cell_3d::document::SceneValue;
    use cell_project::ProjectDomainAdapter;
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
        .duplicate_document_with_identities(
            source,
            destination,
            &adapter.encode(&scene).unwrap(),
            &cell_project::ProjectDocumentIdentityMap {
                assets: std::clone::Clone::clone(
                    &[(source, destination), (internal_asset, internal_copy)].into(),
                ),
                ..Default::default()
            },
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
        let other_revision = other.session.revision();
        let other_history = other.session.history_state();
        // Opaque preparation ownership is checked before Head/revision matching.
        // A foreign Session must reject this ticket, rather than treat it as its
        // own reviewed command with a stale revision.
        let rejected = other.session.apply_prepared(other_plan).await;
        assert_eq!(rejected.status, ProjectCommandStatus::Rejected);
        assert_eq!(
            rejected.diagnostics[0].code,
            cell_project::ProjectErrorCode::InvalidTarget
        );
        assert!(rejected.diff.changes.is_empty());
        assert_eq!(other.session.state(), &other_before);
        assert_eq!(other.session.revision(), other_revision);
        assert_eq!(other.session.history_state(), other_history);
        fixture.execute(command, None).await;
        let after = fixture.session.state().clone();
        let after_revision = fixture.session.revision();
        let after_history = fixture.session.history_state();
        let conflict = fixture.session.apply_prepared(stale).await;
        assert_eq!(conflict.status, ProjectCommandStatus::Conflict);
        assert_eq!(
            conflict.diagnostics[0].code,
            cell_project::ProjectErrorCode::RevisionConflict
        );
        assert!(conflict.diff.changes.is_empty());
        assert_eq!(fixture.session.state(), &after);
        assert_eq!(fixture.session.revision(), after_revision);
        assert_eq!(fixture.session.history_state(), after_history);
    });
}

#[test]
fn scene_discovery_affordances_and_prepared_diff_follow_current_document() {
    use cell_project::ProjectDomainQuery;
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let query = ProjectDomainQuery::new(f.scene);
        let before = f.session.query_domain(&f.principal, &query).await.unwrap();
        // Includes shared authoring, physical lights, Camera, active-state, Audio and subtree sections.
        assert_eq!(before.schema.operations.len(), 101);
        assert_current_host_operation_inventory(&before.schema, false);
        for operation in [
            "scene.controlled_camera_create",
            "scene.entities_delete",
            "scene.entities_clone",
            "scene.fragment_paste",
            "scene.audio_source_create",
            "scene.audio_source_add",
            "scene.audio_source_set",
            "scene.audio_listener_add",
            "scene.audio_listener_set",
            "scene.audio_listener_main_set",
        ] {
            assert!(
                before.schema.operations.iter().any(|candidate| candidate
                    .action
                    .operation
                    .as_str()
                    == operation)
            );
        }
        assert!(f.session.state().working_copies.is_empty());
        let command = f.action(
            before
                .snapshot
                .nodes
                .iter()
                .find(|node| node.reference == scene_root_ref(f.scene))
                .unwrap()
                .reference
                .clone(),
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
        assert_eq!(after.snapshot.nodes.len(), 4);
        assert_section_affordances(&after.snapshot, false);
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
            2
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
            4
        );
    });
}

#[test]
fn prefab_definition_single_root_edit_copy_history_and_reopen_are_separate_from_scene() {
    use cell_project::{ProjectDomainQuery, ProjectErrorCode};
    use scene_editor::PrefabProjectAdapter;
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.session
            .register_domain_adapter(Arc::new(PrefabProjectAdapter::new()))
            .unwrap();
        let query = ProjectDomainQuery::new(f.prefab);
        let before = f.session.query_domain(&f.principal, &query).await.unwrap();
        assert_eq!(before.schema.domain.as_str(), "cell.prefab");
        // Prefab excludes Scene-only placement while retaining shared typed operations.
        assert_eq!(before.schema.operations.len(), 98);
        assert_current_host_operation_inventory(&before.schema, true);
        assert_section_affordances(&before.snapshot, true);
        for operation in [
            "prefab.audio_source_create",
            "prefab.audio_source_add",
            "prefab.audio_source_set",
            "prefab.audio_listener_add",
            "prefab.audio_listener_set",
        ] {
            assert!(
                before.schema.operations.iter().any(|candidate| candidate
                    .action
                    .operation
                    .as_str()
                    == operation)
            );
        }
        assert!(!before.schema.operations.iter().any(
            |operation| operation.action.operation.as_str() == "prefab.audio_listener_main_set"
        ));
        assert!(
            before
                .schema
                .operations
                .iter()
                .any(|operation| operation.action.operation.as_str()
                    == "prefab.controlled_camera_create")
        );
        assert!(
            !before
                .schema
                .operations
                .iter()
                .any(|operation| operation.action.operation.as_str() == "prefab.camera_main_set")
        );
        assert_eq!(before.snapshot.nodes.len(), 4);
        assert_eq!(
            before,
            f.session.query_domain(&f.principal, &query).await.unwrap()
        );
        assert!(f.session.state().working_copies.is_empty());
        let root = before
            .snapshot
            .nodes
            .iter()
            .find(|node| node.reference.kind.as_str() == "prefab.entity")
            .unwrap()
            .reference
            .clone();
        let action = |target, operation: &str, arguments, revision| SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target,
            operation: name(operation),
            arguments,
            expected_revision: Some(revision),
            dry_run: false,
        };
        let create = ProjectCommand::ApplySemanticAction {
            asset: f.prefab,
            request: action(
                root.clone(),
                "prefab.entity_create",
                [(name("prefab.name"), SemanticValue::Text("Child".into()))].into(),
                0,
            ),
        };
        let request = f.request(create, None);
        let plan = f.session.prepare_command(&request).await.unwrap();
        let diff = plan.changes().to_vec();
        let result = f.session.apply_prepared(plan).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(result.diff.changes, diff);
        let adapter = PrefabProjectAdapter::new();
        let bytes = f.session.state().working_copies[&f.prefab].bytes.clone();
        let document = adapter.decode(&bytes).unwrap();
        assert_eq!(document.scene.entities.len(), 2);
        assert!(SceneProjectAdapter::new().decode(&bytes).is_err());
        assert!(
            adapter
                .decode(&SceneProjectAdapter::new().encode(&document.scene).unwrap())
                .is_err()
        );
        let mut nested = document.clone();
        nested
            .scene
            .instantiate_prefab(&mut f.ids, Some(document.root), f.prefab, "Nested")
            .unwrap();
        assert_eq!(
            adapter.encode(&nested).unwrap_err().code,
            ProjectErrorCode::Unsupported
        );
        let child = f
            .session
            .query_domain(&f.principal, &query)
            .await
            .unwrap()
            .snapshot
            .nodes
            .into_iter()
            .find(|node| node.label == "Child")
            .unwrap();
        let add = ProjectCommand::ApplySemanticAction {
            asset: f.prefab,
            request: action(
                child.reference,
                "prefab.component_add",
                [(
                    name("prefab.component_kind"),
                    SemanticValue::Text("camera".into()),
                )]
                .into(),
                1,
            ),
        };
        f.execute(add, None).await;
        f.execute(
            ProjectCommand::CommitWorkingCopy {
                asset: f.prefab,
                message: "Definition".into(),
            },
            None,
        )
        .await;
        let saved = adapter
            .decode(&f.session.state().working_copies[&f.prefab].bytes)
            .unwrap();
        let rejected = ProjectCommand::ApplySemanticAction {
            asset: f.prefab,
            request: action(root, "prefab.entity_delete", Default::default(), 2),
        };
        let rejected = f.request(rejected, None);
        assert_eq!(
            f.session
                .prepare_command(&rejected)
                .await
                .err()
                .unwrap()
                .code,
            ProjectErrorCode::Unsupported
        );
        let copy = f.request(
            ProjectCommand::DuplicateAssets {
                assets: vec![f.prefab],
                destination: ProjectEntryRef::Project {
                    id: f.session.state().catalog.project_id,
                },
            },
            None,
        );
        let plan = f.session.prepare_command(&copy).await.unwrap();
        let copied = plan.affected_assets()[0];
        assert_eq!(
            f.session.apply_prepared(plan).await.status,
            ProjectCommandStatus::Applied
        );
        let copied_doc = adapter
            .decode(&f.session.state().working_copies[&copied].bytes)
            .unwrap();
        assert_ne!(copied_doc.root, saved.root);
        assert!(
            copied_doc
                .scene
                .entities
                .keys()
                .all(|id| !saved.scene.entities.contains_key(id))
        );
        f.execute(ProjectCommand::Undo, None).await;
        f.execute(ProjectCommand::Redo, None).await;
        let instantiate = f.action(
            scene_root_ref(f.scene),
            "scene.prefab_instantiate",
            [(
                name("scene.prefab"),
                SemanticValue::Text(f.prefab.to_string()),
            )]
            .into(),
            0,
        );
        f.execute(instantiate, None).await;
        assert!(
            f.session
                .state()
                .catalog
                .dependencies
                .iter()
                .any(|edge| edge.source == f.scene && edge.target == f.prefab)
        );
        let source_id = f.prefab;
        let deletion = f.request(
            ProjectCommand::DeleteEntries {
                targets: vec![ProjectEntryRef::Asset { id: source_id }],
            },
            None,
        );
        assert!(f.session.prepare_command(&deletion).await.is_err());
        let mut reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::ReadOnly,
            SequenceIdGenerator::new(80_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(PrefabProjectAdapter::new()))
            .unwrap();
        let view = reopened.query_domain(&f.principal, &query).await.unwrap();
        assert!(view.read_only);
        assert_eq!(
            adapter
                .decode(&reopened.state().working_copies[&source_id].bytes)
                .unwrap(),
            saved
        );
    });
}

#[test]
fn scene_reference_type_permission_and_history_checks_protect_dependency_targets() {
    use cell_project::ProjectErrorCode;
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let wrong = f.action(
            scene_root_ref(f.scene),
            "scene.prefab_instantiate",
            [(
                name("scene.prefab"),
                SemanticValue::Text(f.model.to_string()),
            )]
            .into(),
            0,
        );
        let wrong = f.request(wrong, None);
        assert_eq!(
            f.session.prepare_command(&wrong).await.err().unwrap().code,
            ProjectErrorCode::InvalidTarget
        );
        assert!(f.session.state().working_copies.is_empty());
        let command = f.action(
            scene_root_ref(f.scene),
            "scene.prefab_instantiate",
            [(
                name("scene.prefab"),
                SemanticValue::Text(f.prefab.to_string()),
            )]
            .into(),
            0,
        );
        f.execute(command, None).await;
        f.execute(ProjectCommand::Undo, None).await;
        let mut policies = f.session.state().catalog.policies.clone();
        policies
            .insert(PolicyRule::new(
                f.ids.generate(),
                SubjectSelector::Principal(f.principal.principal()),
                "asset.view".parse().unwrap(),
                db::asset_scope(&f.session.state().catalog, f.prefab).unwrap(),
                Effect::Deny,
            ))
            .unwrap();
        f.session
            .replace_policies_from_trusted_host(policies)
            .await
            .unwrap();
        let state = f.session.state().clone();
        let redo = f.request(ProjectCommand::Redo, None);
        let result = f.session.execute(&redo).await;
        assert_eq!(
            result.diagnostics[0].code,
            ProjectErrorCode::PermissionDenied
        );
        assert_eq!(f.session.state(), &state);
    });
}

#[test]
fn deletion_checks_current_author_references_even_when_catalog_index_is_missing() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let command = f.action(
            scene_root_ref(f.scene),
            "scene.prefab_instantiate",
            [(
                name("scene.prefab"),
                SemanticValue::Text(f.prefab.to_string()),
            )]
            .into(),
            0,
        );
        f.execute(command, None).await;
        let publisher = cell_project::publication::ProjectPublisher::new(f.session.into_storage());
        let (head, catalog, session) = publisher.load_state().await.unwrap().unwrap();
        let mut catalog: serde_json::Value = serde_json::from_slice(&catalog).unwrap();
        let mut session: serde_json::Value = serde_json::from_slice(&session).unwrap();
        catalog["dependencies"] = serde_json::json!([]);
        session["revision"] = (head.generation + 1).into();
        let ready = publisher
            .prepare(
                f.ids.generate(),
                Some(&head),
                head.generation + 1,
                &serde_json::to_vec(&catalog).unwrap(),
                &serde_json::to_vec(&session).unwrap(),
                &[],
            )
            .await
            .unwrap();
        publisher.publish(ready).await.unwrap();
        let mut reopened = ProjectResourceSession::open(
            publisher.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(80_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(SceneProjectAdapter::new()))
            .unwrap();
        let request = ProjectCommandRequest {
            command_id: f.ids.generate(),
            expected_revision: reopened.revision(),
            principal: f.principal,
            label: "Delete referenced definition".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::DeleteEntries {
                targets: vec![ProjectEntryRef::Asset { id: f.prefab }],
            },
        };
        assert_eq!(
            reopened.prepare_command(&request).await.err().unwrap().code,
            cell_project::ProjectErrorCode::InvalidTarget
        );
        assert!(reopened.state().catalog.assets.contains_key(&f.prefab));
    });
}
