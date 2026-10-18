use super::*;
use crate::{
    application_run::ApplicationRun,
    application_runtime_host::ApplicationRuntimeHost,
    frozen_scene_input::prepare_scene,
    run_compile::prepare_run,
    run_input::{FrozenRunInput, RunReadPolicy},
    runtime_ui_host::RuntimeUiHost,
};
use cell_id::{IdGenerator, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_player::runtime_scene_host::test_support::statically_writes_camera_for_test as statically_writes_camera;
use cell_player::runtime_scene_host::test_support::{
    SourceAllocationProbe as SourceAllocationBudget, VolumeUsage as VolumeFrameUsage,
    allocate_effect_identity_for_test as allocate_effect_identity,
    append_prefab_projection_for_test as append_prefab_projection,
    check_effect_totals_for_test as check_effect_totals,
};
use cell_player::scene::execution::SceneRenderSource;
use cell_project::*;
use cell_runtime::{CancelDisposition, HostTaskLifetime};
use cell_storage::MemoryStorage;
use db::{AssetId, AssetKind, BlobId, ResourceCatalog};

#[test]
fn combining_runtime_prefab_rejects_total_light_budget_before_mutating_projection() {
    use cell_3d::{
        light::{AreaLight, PunctualLight},
        projection::{
            ProjectedAreaLight, ProjectedComponentId, ProjectedEntityId, ProjectedLight,
            ProjectedLightId, SceneProjection,
        },
    };
    use cell_id::IdGeneratorExt;
    let mut ids = SequenceIdGenerator::new(77);
    let mut output = SceneProjection {
        lights: (0..30)
            .map(|_| ProjectedLight {
                id: ProjectedLightId::Author(ProjectedComponentId::Author(ids.generate())),
                light: PunctualLight::Point {
                    color_linear: [1.; 3],
                    intensity_candela: 1.,
                    range_meters: None,
                },
                world: math::core::Affine3d::IDENTITY,
            })
            .collect(),
        ..Default::default()
    };
    let source = SceneProjection {
        area_lights: (0..3)
            .map(|_| ProjectedAreaLight {
                component: ProjectedComponentId::Author(ids.generate()),
                entity: ProjectedEntityId::Author(ids.generate()),
                light: AreaLight {
                    color_linear: [1.; 3],
                    luminous_flux_lm: 1.,
                    width_meters: 1.,
                    height_meters: 1.,
                },
                world: math::core::Affine3d::IDENTITY,
            })
            .collect(),
        ..Default::default()
    };
    let before = output.clone();
    assert_eq!(
        append_prefab_projection(&mut output, &source, ids.generate()),
        Err(RuntimeSceneHostError::Budget)
    );
    assert_eq!(output, before);
}

type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;
struct ReadPort<'a> {
    session: &'a Session,
    principal: &'a PrincipalContext,
    manifest: db::ProjectManifest,
}
impl ProjectSessionQueryPort for ReadPort<'_> {
    fn manifest(&self) -> &db::ProjectManifest {
        &self.manifest
    }
    fn authorize_asset_views(
        &self,
        project: db::ProjectId,
        assets: &[AssetId],
        revision: ProjectRevision,
    ) -> std::result::Result<(), ProjectSessionPortError> {
        self.session
            .authorize_asset_views(self.principal, project, assets, revision)
    }
    fn current_explorer_snapshot(
        &self,
    ) -> std::result::Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        Ok(project_explorer_snapshot_from_resource_state(
            &self.manifest,
            self.session.state(),
            self.session.revision(),
            false,
        ))
    }
    fn current_catalog(&self) -> std::result::Result<ResourceCatalog, ProjectSessionPortError> {
        Ok(self.session.state().catalog.clone())
    }
    fn history_state(&self) -> std::result::Result<ProjectHistoryState, ProjectSessionPortError> {
        Ok(self.session.history_state())
    }
}
struct Fixture {
    session: Session,
    root: AssetId,
    prefab: AssetId,
    entity: SceneEntityId,
    prepared: Arc<PreparedRunInput>,
}
async fn execute(session: &mut Session, principal: &PrincipalContext, command: ProjectCommand) {
    let result = session
        .execute(&ProjectCommandRequest {
            command_id: SystemIdGenerator.generate(),
            expected_revision: session.revision(),
            principal: principal.clone(),
            label: "Scene runtime fixture author Command".into(),
            merge_key: None,
            dry_run: false,
            command,
        })
        .await;
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
}
fn behavior(ids: &mut SequenceIdGenerator) -> SceneBehaviorAttachment {
    SceneBehaviorAttachment {
        slot_id: ids.generate(),
        source: blueprint_editor::BehaviorSource::Inline {
            definition: Box::new(blueprint_editor::BlueprintDefinition::new(ids.generate())),
        },
        slot: Default::default(),
    }
}
fn install_trial_handler(
    attachment: &mut SceneBehaviorAttachment,
    host_event: &str,
    ids: &mut SequenceIdGenerator,
) {
    use blueprint_editor::*;
    let definition = attachment.inline_definition_mut().unwrap();
    let graph = ids.generate();
    let entry = ids.generate();
    let event = ids.generate();
    let mut data = GraphData::default();
    data.nodes
        .push(NodeData::new(entry, NodeTemplate::BeginPlay));
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: host_event.into(),
        locals: vec![],
        data,
    });
    definition.events.push(EventDeclaration {
        host_event: None,
        entry: None,
        id: event,
        name: host_event.into(),
        parameters: vec![],
    });
    definition.main_event_graph = Some(graph);
    definition.handlers.push(EventHandlerDeclaration {
        id: ids.generate(),
        event,
        graph,
        entry,
        target: None,
        host_event: host_event.into(),
    });
}
async fn fixture() -> Fixture {
    fixture_impl(false).await
}
async fn fixture_impl(trial: bool) -> Fixture {
    fixture_with_audio(trial, false).await
}
async fn fixture_with_audio(trial: bool, unbound_audio: bool) -> Fixture {
    let mut ids = SequenceIdGenerator::new(73_500_000);
    let project = ids.generate();
    let root = ids.generate();
    let prefab = ids.generate();
    let principal = PrincipalContext::new(ids.generate());
    let mut catalog = ResourceCatalog::new(project, "Runtime Scene proof");
    for capability in [
        "asset.view",
        "project.checkpoint",
        "project.domain.edit",
        "project.domain.commit",
    ] {
        catalog
            .policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(principal.principal()),
                capability.parse().unwrap(),
                db::project_scope(&catalog).unwrap(),
                Effect::Allow,
            ))
            .unwrap();
    }
    let mut prefab_doc = PrefabDocument::new(prefab, "Engine");
    prefab_doc.scene.attachment = Some(behavior(&mut ids));
    if trial {
        install_trial_handler(
            prefab_doc.scene.attachment.as_mut().unwrap(),
            "prefab.ready",
            &mut ids,
        );
    }

    let entity = prefab_doc.root;
    let mut scene = SceneDocument::new("Lesson");
    scene.attachment = Some(behavior(&mut ids));
    if trial {
        install_trial_handler(scene.attachment.as_mut().unwrap(), "scene.ready", &mut ids);
    }
    scene
        .instantiate_prefab(&mut ids, None, prefab, "Engine A")
        .unwrap();
    scene
        .instantiate_prefab(&mut ids, None, prefab, "Engine B")
        .unwrap();
    if unbound_audio {
        scene
            .add_component(
                &mut ids,
                scene.roots[0],
                SceneComponentKind::AudioSource(Default::default()),
            )
            .unwrap();
    }
    let docs = [
        (
            root,
            AssetKind::Scene,
            "Scenes/Lesson.scene",
            "cell.scene",
            scene_editor::SceneProjectAdapter::new()
                .encode(&scene)
                .unwrap(),
        ),
        (
            prefab,
            AssetKind::Prefab,
            "Prefabs/Engine.prefab",
            "cell.prefab",
            scene_editor::PrefabProjectAdapter::new()
                .encode(&prefab_doc)
                .unwrap(),
        ),
    ];
    for (asset, kind, path, _, _) in &docs {
        catalog.assets.insert(
            *asset,
            db::AssetRecord {
                id: *asset,
                kind: kind.clone(),
                path: db::AssetPath::new(path.to_string()).unwrap(),
                display_name: path.to_string(),
                tags: Default::default(),
                current_revision: None,
                created_at: catalog.created_at,
                updated_at: catalog.updated_at,
            },
        );
    }
    let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
    for (asset, _, _, domain, bytes) in &docs {
        state.working_copies.insert(
            *asset,
            ProjectWorkingCopy {
                domain: domain.to_string(),
                revision: 4,
                bytes: Arc::new(bytes.clone()).into(),
                dirty: true,
            },
        );
    }
    let mut session = Session::create(
        MemoryStorage::default(),
        state,
        ProjectAccessMode::Writable,
        SequenceIdGenerator::new(74_500_000),
        Default::default(),
    )
    .await
    .unwrap();
    session
        .register_domain_adapter(Arc::new(scene_editor::SceneProjectAdapter::new()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(scene_editor::PrefabProjectAdapter::new()))
        .unwrap();
    // Establish a real nonzero history and confirmed author version through the formal Command path.
    let command = scene_editor::plan_scene_scalar_edit(
        root,
        &scene,
        4,
        &scene_editor::SceneEditRequest::SetTranslationAxis {
            entity: scene.roots[0],
            axis: 0,
            value: -2.,
        },
        &mut ids,
    )
    .unwrap()
    .unwrap();
    execute(&mut session, &principal, command).await;
    let mut assets = BTreeMap::new();
    let mut floating = BTreeMap::new();
    for (asset, kind, path, domain, _) in docs {
        let copy = &session.state().working_copies[&asset];
        let key = FrozenAssetKey {
            asset,
            pinned: None,
        };
        floating.insert(asset, key);
        assets.insert(
            key,
            FrozenRunAsset {
                key,
                path: db::AssetPath::new(path.to_string()).unwrap(),
                kind,
                domain: domain.into(),
                saved_revision: None,
                author_revision: Some(copy.revision),
                dirty: copy.dirty,
                bytes: Arc::new(copy.bytes.to_vec()),
                fingerprint: BlobId::for_bytes(&copy.bytes),
                references: Vec::new(),
                blobs: Default::default(),
            },
        );
    }
    let key = FrozenAssetKey {
        asset: root,
        pinned: None,
    };
    let frozen = Arc::new(FrozenRunInput {
        project,
        project_revision: session.revision(),
        root: key,
        policy: RunReadPolicy::ConfirmedAuthor,
        fingerprint: BlobId::for_bytes(b"scene fixture closure"),
        assets,
        floating,
        payload_bytes_limit: 128 * 1024 * 1024,
        author_cursor: None,
    });
    let mut prepared = prepare_run(frozen, &builtin_operation_specs()).unwrap();
    let port = ReadPort {
        session: &session,
        principal: &principal,
        manifest: db::ProjectManifest::new(project, "Runtime Scene proof"),
    };
    let scene_keys: Vec<_> = prepared.frozen.assets.keys().copied().collect();
    for key in scene_keys {
        let input = prepare_scene(&prepared.frozen, &port, key, OperationContext::default())
            .await
            .unwrap();
        prepared.scenes.insert(key, Arc::new(input));
    }
    Fixture {
        session,
        root,
        prefab,
        entity,
        prepared: Arc::new(prepared),
    }
}
fn host(f: &Fixture) -> ApplicationRuntimeHost {
    let ui = RuntimeUiHost::new(
        f.prepared.clone(),
        eui::WidgetFactoryRegistry::default(),
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        eui::Theme::dark(),
    );
    ApplicationRuntimeHost::new(f.prepared.clone(), ui).unwrap()
}
#[test]
fn audio_transport_host_registers_operations_and_rejects_wrong_or_retired_handles() {
    pollster::block_on(async {
        let f = fixture().await;
        let mut host = host(&f);
        let mut run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
        let root = run.root_owner();
        let caller = scope(&host.scene_host, root);
        let entity = host
            .scene_host
            .test_record(root)
            .unwrap()
            .targets
            .values()
            .find(|target| matches!(target, Target::Entity(_)))
            .copied()
            .unwrap();
        let wrong_kind = handle(&host.scene_host, root, entity);
        for operation in [HostOperation::AudioSeek, HostOperation::AudioGetPosition] {
            let spec = host.scene_host.operation_spec(operation).unwrap();
            assert_eq!(spec.operation, operation);
            assert_eq!(spec.inputs[0].object_kind, Some(ObjectKind::AudioSource));
            let mut args = BTreeMap::from([("target".into(), wrong_kind.clone())]);
            if operation == HostOperation::AudioSeek {
                args.insert("time".into(), Value::Float(4.0));
                assert_eq!(
                    host.scene_host.command(&caller, &call(), operation, args),
                    Err(RuntimeSceneHostError::InvalidHandle.to_string())
                );
            } else {
                assert_eq!(
                    host.scene_host.query(&caller, &call(), operation, args),
                    Err(RuntimeSceneHostError::InvalidHandle.to_string())
                );
            }
        }
        assert!(host.scene_host.observe_audio()["device"].is_null());
        run.session_mut().close_owner(root, &mut host).unwrap();
        assert!(
            host.scene_host
                .query(
                    &caller,
                    &call(),
                    HostOperation::AudioGetPosition,
                    BTreeMap::from([("target".into(), wrong_kind)])
                )
                .is_err()
        );
    });
}
#[test]
fn audio_position_query_for_unbound_component_is_invalid_without_creating_device() {
    pollster::block_on(async {
        let f = fixture_with_audio(false, true).await;
        let component = f.prepared.scenes[&f.prepared.frozen.root]
            .source
            .scene
            .components
            .values()
            .find(|component| matches!(component.kind, SceneComponentKind::AudioSource(_)))
            .unwrap()
            .id;
        let before = f.session.state().clone();
        let mut host = host(&f);
        let mut run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
        let root = run.root_owner();
        let caller = scope(&host.scene_host, root);
        let target = handle(
            &host.scene_host,
            root,
            Target::AudioSource(ProjectedComponentId::Author(component)),
        );
        let query = host
            .scene_host
            .query(
                &caller,
                &call(),
                HostOperation::AudioGetPosition,
                BTreeMap::from([("target".into(), target.clone())]),
            )
            .unwrap();
        assert_eq!(
            query,
            BTreeMap::from([
                ("seconds".into(), Value::Float(0.0)),
                ("valid".into(), Value::Bool(false)),
                ("playing".into(), Value::Bool(false))
            ])
        );
        assert!(
            host.scene_host
                .command(
                    &caller,
                    &call(),
                    HostOperation::AudioSeek,
                    BTreeMap::from([
                        ("target".into(), target.clone()),
                        ("time".into(), Value::Float(4.0))
                    ])
                )
                .is_err()
        );
        assert!(host.scene_host.observe_audio()["device"].is_null());
        // A real AudioSource handle cannot cross the private Owner boundary or
        // remain usable after its owner retires, even when it has no clip.
        let other_owner = child_owners(&host.scene_host, root)[0];
        let foreign_caller = scope(&host.scene_host, other_owner);
        assert_eq!(
            host.scene_host.query(
                &foreign_caller,
                &call(),
                HostOperation::AudioGetPosition,
                BTreeMap::from([("target".into(), target.clone())])
            ),
            Err(RuntimeSceneHostError::InvalidHandle.to_string())
        );
        assert_eq!(
            host.scene_host.command(
                &foreign_caller,
                &call(),
                HostOperation::AudioSeek,
                BTreeMap::from([
                    ("target".into(), target.clone()),
                    ("time".into(), Value::Float(4.0))
                ])
            ),
            Err(RuntimeSceneHostError::InvalidHandle.to_string())
        );
        run.session_mut().close_owner(root, &mut host).unwrap();
        assert_eq!(
            host.scene_host.query(
                &caller,
                &call(),
                HostOperation::AudioGetPosition,
                BTreeMap::from([("target".into(), target.clone())])
            ),
            Err(RuntimeSceneHostError::InvalidHandle.to_string())
        );
        assert_eq!(
            host.scene_host.command(
                &caller,
                &call(),
                HostOperation::AudioSeek,
                BTreeMap::from([
                    ("target".into(), target),
                    ("time".into(), Value::Float(4.0))
                ])
            ),
            Err(RuntimeSceneHostError::InvalidHandle.to_string())
        );
        assert!(
            host.scene_host.observe_audio()["sources"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(f.session.state(), &before);
    });
}
fn scope(
    host: &cell_player::runtime_scene_host::RuntimeSceneHost,
    owner: OwnerHandle,
) -> InvocationScope {
    InvocationScope {
        run: owner.run,
        owner,
        instance: host.test_record(owner).unwrap().instance.unwrap(),
        invocation: SystemIdGenerator.generate(),
        task: SystemIdGenerator.generate(),
    }
}
fn handle(
    host: &cell_player::runtime_scene_host::RuntimeSceneHost,
    owner: OwnerHandle,
    target: Target,
) -> Value {
    Value::Handle(RuntimeHandle::Object(
        host.test_record(owner)
            .unwrap()
            .objects
            .values()
            .find(|(_, actual)| *actual == target)
            .unwrap()
            .0,
    ))
}
fn call() -> EffectCallId {
    EffectCallId {
        invocation: SystemIdGenerator.generate(),
        frame: SystemIdGenerator.generate(),
        node: "Scene fixture".into(),
        ordinal: 1,
    }
}

fn child_owners(
    host: &cell_player::runtime_scene_host::RuntimeSceneHost,
    parent: OwnerHandle,
) -> Vec<OwnerHandle> {
    host.test_record_owners()
        .into_iter()
        .filter(|owner| {
            host.test_owner(*owner)
                .is_some_and(|meta| meta.parent == Some(parent))
        })
        .collect()
}

#[test]
fn static_prefab_destroy_is_queued_once_and_retires_only_its_runtime_namespace() {
    pollster::block_on(async {
        let f = fixture().await;
        let authors = f.session.state().working_copies.clone();
        let revision = f.session.revision();
        let history = f.session.history_state();
        let mut host = host(&f);
        let mut run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
        let parent = run.root_owner();
        let children = child_owners(&host.scene_host, parent);
        let a = children[0];
        let b = children[1];
        let prefix = host.scene_host.test_record(a).unwrap().prefix.unwrap();
        let remaining = host.scene_host.test_record(b).unwrap().prefix.unwrap();
        let caller = scope(&host.scene_host, parent);
        let args = BTreeMap::from([("target".into(), Value::Handle(RuntimeHandle::Owner(a)))]);
        for _ in 0..2 {
            host.scene_host
                .command(
                    &caller,
                    &call(),
                    HostOperation::SceneDestroyPrefab,
                    args.clone(),
                )
                .unwrap();
        }
        assert!(host.scene_host.test_has_record(a));
        let plans = host.scene_host.take_prefab_close_plans(run.session());
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].target, a);
        assert_eq!(plans[0].scope, caller);
        run.session_mut().close_owner(a, &mut host).unwrap();
        assert!(
            run.session()
                .validate_handle(RuntimeHandle::Owner(a))
                .is_err()
        );
        assert!(host.scene_host.test_has_record(b));
        let render = host.scene_host.render_source(parent).unwrap();
        let projection = render.render_snapshot().unwrap().projection;
        assert!(!projection.entities.iter().any(|entity| matches!(entity.id, ProjectedEntityId::Prefab { instance, .. } if instance == prefix)));
        assert!(projection.entities.iter().any(|entity| matches!(entity.id, ProjectedEntityId::Prefab { instance, .. } if instance == remaining)));
        drop(render);
        assert!(
            host.scene_host
                .command(&caller, &call(), HostOperation::SceneDestroyPrefab, args)
                .is_err()
        );
        let other = scope(&host.scene_host, b);
        assert!(
            host.scene_host
                .command(
                    &other,
                    &call(),
                    HostOperation::SceneDestroyPrefab,
                    BTreeMap::from([(
                        "target".into(),
                        Value::Handle(RuntimeHandle::Owner(parent))
                    )])
                )
                .is_err()
        );
        assert_eq!(f.session.state().working_copies, authors);
        assert_eq!(f.session.revision(), revision);
        assert_eq!(f.session.history_state(), history);
    });
}

#[test]
fn source_allocation_budget_charges_distinct_ram_and_keeps_shared_pins() {
    let bytes: Arc<[u8]> = vec![1u8; 16].into();
    let same = bytes.clone();
    let duplicate: Arc<[u8]> = bytes.to_vec().into();
    assert_eq!(
        db::BlobId::for_bytes(&bytes),
        db::BlobId::for_bytes(&duplicate)
    );
    let mut budget = SourceAllocationBudget::default();
    for value in [&bytes, &same, &duplicate] {
        budget
            .allocation(value.as_ptr() as usize, value.len() as u64)
            .unwrap();
    }
    assert_eq!(budget.retained_bytes(), 32);
    assert_eq!(budget.allocation_count(), 2);
    // Admission uses declared actual allocation lengths; the test need not
    // allocate half a gigabyte to exercise the run-wide overflow boundary.
    assert!(
        budget
            .allocation(1, SourceAllocationBudget::MAX_BYTES)
            .is_err()
    );
    assert_eq!(same.as_ref(), &[1; 16]);
}

#[test]
fn frozen_source_pool_bounds_distinct_snapshots_and_counts_shared_source_once() {
    pollster::block_on(async {
        let f = fixture().await;
        let source = &f.prepared.scenes[&f.prepared.frozen.root].source.runtime;
        let mut budget = SourceAllocationBudget::default();
        budget.source(source).unwrap();
        let before = budget.retained_bytes();
        budget.source(&source.clone()).unwrap();
        assert_eq!(budget.retained_bytes(), before);
        let distinct: Vec<_> = (0..SourceAllocationBudget::MAX_SOURCES)
            .map(|_| Arc::new(source.as_ref().clone()))
            .collect();
        for snapshot in distinct
            .iter()
            .take(SourceAllocationBudget::MAX_SOURCES - 1)
        {
            budget.source(snapshot).unwrap();
        }
        assert_eq!(budget.source_count(), SourceAllocationBudget::MAX_SOURCES);
        assert!(budget.source(distinct.last().unwrap()).is_err());
        assert!(budget.retained_bytes() > before);
    });
}

#[test]
fn navigation_work_belongs_to_application_and_detach_does_not_cancel_preparation() {
    pollster::block_on(async {
        let f = fixture().await;
        let mut host = host(&f);
        let mut run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
        let root = run.root_owner();
        let app = run.application_owner();
        let caller = scope(&host.scene_host, root);
        assert_eq!(
            host.scene_host
                .task_lifetime(&caller, HostOperation::SceneReplace),
            HostTaskLifetime::Application(app)
        );
        assert_eq!(
            host.scene_host
                .task_lifetime(&caller, HostOperation::SceneInstantiatePrefab),
            HostTaskLifetime::Invocation
        );
        host.scene_host
            .defer_snapshot_for_test(f.prepared.frozen.root);
        let ticket = host
            .scene_host
            .begin_task(
                &caller,
                &call(),
                HostOperation::SceneReplace,
                BTreeMap::from([(
                    "resource".into(),
                    Value::Resource(frozen_reference(&f.prepared.frozen, f.root, None).unwrap()),
                )]),
            )
            .unwrap();
        let request = host.scene_host.take_preparation_requests().pop().unwrap();
        host.scene_host.cancel_task_with_disposition(
            &caller,
            ticket,
            CancelDisposition::DetachReceipt,
        );
        run.session_mut().close_owner(root, &mut host).unwrap();
        assert_eq!(host.scene_host.pending_len(), 1);
        assert_eq!(host.scene_host.test_pending()[0].service_owner, app);
        assert!(!request.context.cancellation.is_cancelled());
        assert!(
            host.scene_host
                .deliver_preparation(
                    request.sequence,
                    Ok(crate::player_input::prepare_scene(
                        &f.prepared,
                        f.prepared.scenes[&f.prepared.frozen.root].as_ref().clone()
                    )
                    .unwrap())
                )
                .unwrap()
        );
        host.scene_host.cancel_task_with_disposition(
            &caller,
            ticket,
            CancelDisposition::CancelWork,
        );
        assert_eq!(host.scene_host.pending_len(), 0);
        assert!(request.context.cancellation.is_cancelled());
        assert!(
            !host
                .scene_host
                .deliver_preparation(
                    request.sequence,
                    Err("late after application cancel".into())
                )
                .unwrap()
        );
    });
}
#[test]
fn real_project_two_static_prefab_owners_isolate_trs_active_and_preserve_author_history() {
    pollster::block_on(async {
        let f = fixture().await;
        let before = f.session.state().working_copies.clone();
        let history = f.session.history_state();
        let revision = f.session.revision();
        let mut host = host(&f);
        let mut run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
        let root = run.root_owner();
        let children = child_owners(&host.scene_host, root);
        assert_eq!(children.len(), 2);
        let (a, b) = (children[0], children[1]);
        let prefix_a = host.scene_host.test_record(a).unwrap().prefix.unwrap();
        let prefix_b = host.scene_host.test_record(b).unwrap().prefix.unwrap();
        let target_a = Target::Entity(ProjectedEntityId::Prefab {
            instance: prefix_a,
            entity: f.entity,
        });
        let target_b = ProjectedEntityId::Prefab {
            instance: prefix_b,
            entity: f.entity,
        };
        let args = BTreeMap::from([
            ("target".into(), handle(&host.scene_host, a, target_a)),
            ("translation".into(), Value::Vector([3., 1., 0.])),
            (
                "rotation_euler_degrees".into(),
                Value::Vector([0., 90., 0.]),
            ),
            ("scale".into(), Value::Vector([1., 1., 1.])),
        ]);
        let source = scope(&host.scene_host, a);
        host.command(&source, &call(), HostOperation::SceneSetTransform, args)
            .unwrap();
        assert_eq!(
            host.scene_host
                .test_state(root)
                .unwrap()
                .get_transform(match target_a {
                    Target::Entity(id) => id,
                    _ => unreachable!(),
                })
                .unwrap()
                .translation,
            [3., 1., 0.]
        );
        assert_eq!(
            host.scene_host
                .test_state(root)
                .unwrap()
                .get_transform(target_b)
                .unwrap()
                .translation,
            [0., 0., 0.]
        );
        host.command(
            &source,
            &call(),
            HostOperation::SceneSetActive,
            BTreeMap::from([
                ("target".into(), handle(&host.scene_host, a, target_a)),
                ("value".into(), Value::Bool(false)),
            ]),
        )
        .unwrap();
        assert!(
            host.scene_host
                .test_state(root)
                .unwrap()
                .get_active(target_b)
                .unwrap()
        );
        assert!(
            host.command(
                &scope(&host.scene_host, b),
                &call(),
                HostOperation::SceneSetActive,
                BTreeMap::from([
                    ("target".into(), handle(&host.scene_host, a, target_a)),
                    ("value".into(), Value::Bool(true))
                ])
            )
            .is_err()
        );
        run.stop(&mut host);
        assert!(host.scene_host.test_record_count() == 0);
        assert!(host.scene_host.active_scene().is_none());
        assert_eq!(f.session.state().working_copies, before);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(f.session.revision(), revision);
    });
}
#[test]
fn live_transform_read_modify_set_preserves_other_components_and_author_state() {
    pollster::block_on(async {
        let f = fixture().await;
        let before = f.session.state().working_copies.clone();
        let history = f.session.history_state();
        let mut host = host(&f);
        let mut run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
        let root = run.root_owner();
        let owner = child_owners(&host.scene_host, root)[0];
        let entity = ProjectedEntityId::Prefab {
            instance: host.scene_host.test_record(owner).unwrap().prefix.unwrap(),
            entity: f.entity,
        };
        let target = handle(&host.scene_host, owner, Target::Entity(entity));
        let source = scope(&host.scene_host, owner);
        host.command(
            &source,
            &call(),
            HostOperation::SceneSetTransform,
            BTreeMap::from([
                ("target".into(), target.clone()),
                ("translation".into(), Value::Vector([3., 4., 5.])),
                (
                    "rotation_euler_degrees".into(),
                    Value::Vector([23., 41., -17.]),
                ),
                ("scale".into(), Value::Vector([2., 3., 4.])),
            ]),
        )
        .unwrap();
        for (component, value) in [
            ("translation", [10., 20., 30.]),
            ("rotation_euler_degrees", [11., -32., 49.]),
            ("scale", [5., 6., 7.]),
        ] {
            let prior = host
                .scene_host
                .test_state(root)
                .unwrap()
                .get_transform(entity)
                .unwrap();
            let mut args = host
                .query(
                    &source,
                    &call(),
                    HostOperation::SceneGetTransform,
                    BTreeMap::from([("target".into(), target.clone())]),
                )
                .unwrap();
            args.insert("target".into(), target.clone());
            args.insert(component.into(), Value::Vector(value));
            host.command(&source, &call(), HostOperation::SceneSetTransform, args)
                .unwrap();
            let next = host
                .scene_host
                .test_state(root)
                .unwrap()
                .get_transform(entity)
                .unwrap();
            if component != "translation" {
                assert_eq!(next.translation, prior.translation);
            }
            if component != "scale" {
                assert_eq!(next.scale, prior.scale);
            }
            if component != "rotation_euler_degrees" {
                let dot = next
                    .rotation
                    .into_iter()
                    .zip(prior.rotation)
                    .map(|(a, b)| a * b)
                    .sum::<f64>()
                    .abs();
                assert!(
                    (dot - 1.).abs() < 1e-10,
                    "Euler roundtrip keeps equivalent rotation"
                );
            }
        }
        let result = host
            .scene_host
            .test_state(root)
            .unwrap()
            .get_transform(entity)
            .unwrap();
        assert_eq!(result.translation, [10., 20., 30.]);
        assert_eq!(result.scale, [5., 6., 7.]);
        run.stop(&mut host);
        assert_eq!(f.session.state().working_copies, before);
        assert_eq!(f.session.history_state(), history);
    });
}

#[test]
fn query_static_prefab_returns_only_public_owner_and_rejects_foreign_component() {
    pollster::block_on(async {
        let f = fixture().await;
        let mut host = host(&f);
        let run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
        let root = run.root_owner();
        let source = scope(&host.scene_host, root);
        let component=host.scene_host.test_record(root).unwrap().targets.values().find(|target|matches!(target,Target::Component(ProjectedComponentId::Author(id)) if matches!(host.scene_host.test_record(root).unwrap().prepared_source.scene.components[id].kind,SceneComponentKind::PrefabInstance {..}))).copied().unwrap();
        let result = host
            .query(
                &source,
                &call(),
                HostOperation::SceneGetPrefabInstance,
                BTreeMap::from([("target".into(), handle(&host.scene_host, root, component))]),
            )
            .unwrap();
        let Value::Handle(RuntimeHandle::Owner(child)) = result["instance"] else {
            panic!()
        };
        assert_eq!(
            host.scene_host.test_owner(child).unwrap().parent,
            Some(root)
        );
        let child_scope = scope(&host.scene_host, child);
        assert!(
            host.query(
                &child_scope,
                &call(),
                HostOperation::SceneGetPrefabInstance,
                BTreeMap::from([("target".into(), handle(&host.scene_host, root, component))])
            )
            .is_err()
        );
    });
}
#[test]
fn malformed_provenance_block_hash_and_late_preparation_cannot_enter_runtime() {
    pollster::block_on(async {
        let f = fixture().await;
        let mut host = RuntimeSceneHost::new(f.prepared.clone());
        let key = f.prepared.frozen.root;
        let good = f.prepared.scenes[&key].as_ref();
        let mut bad = good.clone();
        let mut source = (*bad.source).clone();
        source.provenance = None;
        bad.source = Arc::new(source);
        assert!(host.supply_snapshot(bad).is_err());
        let mut bad = good.clone();
        let mut source = (*bad.source).clone();
        source
            .blocks
            .insert(BlobId::for_bytes(b"correct"), Arc::from(&b"wrong"[..]));
        bad.source = Arc::new(source);
        assert!(host.supply_snapshot(bad).is_err());
        assert!(!host.deliver_preparation(42, Ok(good.clone())).unwrap());
        assert!(host.test_prepared_count() == 0);
    });
}

#[test]
fn dynamic_prefab_uses_view_namespace_and_retirement_removes_every_composed_entity() {
    pollster::block_on(async {
        let f = fixture().await;
        let mut host = host(&f);
        let mut run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
        let root = run.root_owner();
        let base = host
            .scene_host
            .render_source(root)
            .unwrap()
            .render_snapshot()
            .unwrap()
            .projection
            .entities
            .len();
        let owner = run
            .session_mut()
            .create_owner(OwnerKind::Prefab, Some(root))
            .unwrap();
        let source = scope(&host.scene_host, root);
        let plan = RuntimeInstallPlan {
            call: call(),
            service_owner: source.owner,
            scope: source,
            ticket: HostTaskHandle {
                instance: source.instance,
                task: SystemIdGenerator.generate(),
                generation: 1,
            },
            key: FrozenAssetKey {
                asset: f.prefab,
                pinned: None,
            },
            kind: TaskKind::Instantiate(root),
            context: OperationContext::default(),
            error: None,
        };
        host.scene_host.stage_runtime_owner(owner, &plan).unwrap();
        crate::application_run::prepare_runtime_instance(
            &f.prepared,
            plan.key,
            run.session_mut(),
            &mut host,
            owner,
        )
        .unwrap();
        run.session_mut().mount_owner(owner, &mut host).unwrap();
        host.prepare_runtime_children(run.session_mut(), owner)
            .unwrap();
        host.scene_host.commit_install(&plan, owner).unwrap();
        let prefix = host.scene_host.test_record(owner).unwrap().prefix.unwrap();
        let rendered = host.scene_host.render_source(root).unwrap();
        let frame = rendered.render_snapshot().unwrap();
        assert_eq!(frame.projection.entities.len(), base + 1);
        assert_eq!(frame.additional_sources.len(), 1);
        assert!(frame.projection.entities.iter().any(|entity| entity.id
            == ProjectedEntityId::Prefab {
                instance: prefix,
                entity: f.entity
            }));
        assert_eq!(
            frame.source.scene,
            host.scene_host
                .test_record(root)
                .unwrap()
                .prepared_source
                .scene
        );
        drop(frame);
        drop(rendered);
        run.session_mut().close_owner(owner, &mut host).unwrap();
        assert_eq!(
            host.scene_host
                .render_source(root)
                .unwrap()
                .render_snapshot()
                .unwrap()
                .projection
                .entities
                .len(),
            base
        );
    });
}

#[test]
fn failed_or_cancelled_preparation_completes_plan_without_replacing_current_scene() {
    pollster::block_on(async {
        let f = fixture().await;
        let mut host = host(&f);
        let run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
        let root = run.root_owner();
        let caller = scope(&host.scene_host, root);
        let resource = frozen_reference(&f.prepared.frozen, f.prefab, None).unwrap();
        host.scene_host.defer_snapshot_for_test(FrozenAssetKey {
            asset: f.prefab,
            pinned: None,
        });
        let ticket = host
            .scene_host
            .begin_task(
                &caller,
                &call(),
                HostOperation::SceneInstantiatePrefab,
                BTreeMap::from([
                    ("resource".into(), Value::Resource(resource)),
                    ("scene".into(), Value::Handle(RuntimeHandle::Owner(root))),
                ]),
            )
            .unwrap();
        let request = host.scene_host.take_preparation_requests().pop().unwrap();
        assert!(
            host.scene_host
                .deliver_preparation(
                    request.sequence,
                    Err("canonical payload hash mismatch".into())
                )
                .unwrap()
        );
        let plans = host.scene_host.take_install_plans(run.session());
        assert_eq!(plans.len(), 1);
        assert!(plans[0].error.as_ref().unwrap().contains("hash mismatch"));
        assert_eq!(plans[0].ticket, ticket);
        assert_eq!(host.scene_host.active_scene(), Some(root));
        let ticket = host
            .scene_host
            .begin_task(
                &caller,
                &call(),
                HostOperation::SceneInstantiatePrefab,
                BTreeMap::from([
                    ("resource".into(), Value::Resource(resource)),
                    ("scene".into(), Value::Handle(RuntimeHandle::Owner(root))),
                ]),
            )
            .unwrap();
        let request = host.scene_host.take_preparation_requests().pop().unwrap();
        host.scene_host.cancel_task(&caller, ticket);
        assert!(request.context.cancellation.is_cancelled());
        assert!(
            !host
                .scene_host
                .deliver_preparation(request.sequence, Err("late".into()))
                .unwrap()
        );
        assert!(host.scene_host.take_install_plans(run.session()).is_empty());
        assert_eq!(host.scene_host.active_scene(), Some(root));
    });
}

#[test]
fn rejecting_debug_effect_cancels_only_its_exact_external_preparation() {
    pollster::block_on(async {
        let f = fixture().await;
        let mut host = host(&f);
        let run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
        let root = run.root_owner();
        let scope = scope(&host.scene_host, root);
        let key = FrozenAssetKey {
            asset: f.prefab,
            pinned: None,
        };
        host.scene_host.defer_snapshot_for_test(key);
        let resource = frozen_reference(&f.prepared.frozen, f.prefab, None).unwrap();
        let mut effects = Vec::new();
        for _ in 0..2 {
            let effect = call();
            let ticket = host
                .scene_host
                .begin_task(
                    &scope,
                    &effect,
                    HostOperation::SceneInstantiatePrefab,
                    BTreeMap::from([
                        ("resource".into(), Value::Resource(resource)),
                        ("scene".into(), Value::Handle(RuntimeHandle::Owner(root))),
                    ]),
                )
                .unwrap();
            effects.push(DebugInstallIdentity {
                scope,
                call: effect,
                ticket: Some(ticket),
            });
        }
        let requests = host.scene_host.take_preparation_requests();
        assert_eq!(requests.len(), 2);
        let rejected = host.scene_host.cancel_debug_install(&effects[0]);
        assert_eq!(
            rejected,
            vec![(TaskKind::Instantiate(root), effects[0].ticket.unwrap())]
        );
        assert!(requests[0].context.cancellation.is_cancelled());
        assert!(!requests[1].context.cancellation.is_cancelled());
        assert_eq!(host.scene_host.pending_len(), 1);
        assert!(host.scene_host.cancel_debug_install(&effects[0]).is_empty());
        assert_eq!(
            host.scene_host.test_pending()[0].ticket,
            effects[1].ticket.unwrap()
        );
    });
}

#[test]
fn namespace_composition_preserves_light_cloud_bounds_and_rejects_nested_aliases() {
    use cell_3d::projection::*;
    let mut ids = SequenceIdGenerator::new(74_980_000);
    let entity = ids.generate();
    let component = ids.generate();
    let instance = ids.generate();
    let mut source = SceneProjection::default();
    source.entities.push(ProjectedEntity {
        id: ProjectedEntityId::Author(entity),
        parent: None,
        name: "dynamic".into(),
        world: Default::default(),
        active: true,
    });
    source.gaussians.push(ProjectedGaussian {
        component: ProjectedComponentId::Author(component),
        entity: ProjectedEntityId::Author(entity),
        source: ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        },
        world: Default::default(),
    });
    source.lights.push(ProjectedLight {
        id: ProjectedLightId::Author(ProjectedComponentId::Author(component)),
        light: cell_3d::light::PunctualLight::Directional {
            color_linear: [1.; 3],
            illuminance_lux: 1.,
        },
        world: Default::default(),
    });
    source.bounds = Some(WorldBounds {
        min: [-1.; 3],
        max: [1.; 3],
    });
    let mut output = SceneProjection::default();
    append_prefab_projection(&mut output, &source, instance).unwrap();
    assert_eq!(
        output.gaussians[0].component,
        ProjectedComponentId::Prefab {
            instance,
            component
        }
    );
    assert_eq!(
        output.gaussians[0].entity,
        ProjectedEntityId::Prefab { instance, entity }
    );
    assert_eq!(output.bounds, source.bounds);
    assert_eq!(
        output.lights[0].id,
        ProjectedLightId::Author(ProjectedComponentId::Prefab {
            instance,
            component
        })
    );
    assert!(
        append_prefab_projection(&mut SceneProjection::default(), &output, ids.generate()).is_err()
    );
}

#[test]
fn effect_identity_uses_full_owner_generation_and_never_reuses_retired_ids() {
    let mut ids = SequenceIdGenerator::new(75_120_000);
    let run = ids.generate();
    let first = OwnerHandle {
        run,
        owner: ids.generate(),
        generation: 1,
    };
    let second = OwnerHandle {
        run,
        owner: first.owner,
        generation: 2,
    };
    let mut map = BTreeMap::new();
    let mut next = 0;
    let a = allocate_effect_identity(&mut map, &mut next, first, 7).unwrap();
    let b = allocate_effect_identity(&mut map, &mut next, second, 7).unwrap();
    assert_ne!(a, b);
    assert_eq!(
        allocate_effect_identity(&mut map, &mut next, first, 7).unwrap(),
        a
    );
    map.retain(|(owner, _), _| *owner != first);
    let revived = allocate_effect_identity(&mut map, &mut next, first, 7).unwrap();
    assert!(revived > b);
}
#[test]
fn aggregate_effect_budget_applies_to_composed_scene_not_each_child() {
    let limits = render::effects::EffectRenderLimits::default();
    assert!(check_effect_totals(8, 16_384, 32, VolumeFrameUsage::default(), limits).is_ok());
    for (instances, particles, surfaces) in
        [(9, 1, 1), (2, 16_385, 0), (1, 1, 33), (1, usize::MAX, 0)]
    {
        assert_eq!(
            check_effect_totals(
                instances,
                particles,
                surfaces,
                VolumeFrameUsage::default(),
                limits
            ),
            Err(RuntimeSceneHostError::Budget)
        );
    }
    for volumes in [
        VolumeFrameUsage {
            count: limits.max_volumes + 1,
            ..Default::default()
        },
        VolumeFrameUsage {
            ray_steps: limits.max_volume_ray_steps as usize + 1,
            ..Default::default()
        },
        VolumeFrameUsage {
            bytes: limits.max_frame_bytes as usize,
            ..Default::default()
        },
        VolumeFrameUsage {
            bytes: usize::MAX,
            ..Default::default()
        },
    ] {
        assert_eq!(
            check_effect_totals(1, 1, 1, volumes, limits),
            Err(RuntimeSceneHostError::Budget),
        );
    }
}

#[test]
fn explicit_prefab_graph_trial_renders_real_prefab_root_without_author_tab_or_scene_owner() {
    pollster::block_on(async {
        let f = fixture_impl(true).await;
        let before = serde_json::to_vec(f.session.state()).unwrap();
        let key = FrozenAssetKey {
            asset: f.prefab,
            pinned: None,
        };
        let document = scene_editor::PrefabProjectAdapter::new()
            .decode(&f.prepared.frozen.assets[&key].bytes)
            .unwrap();
        let definition = document
            .scene
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap();
        let mut frozen = f.prepared.frozen.as_ref().clone();
        frozen.root = key;
        let context = crate::blueprint_actions::BlueprintEditContext {
            project: frozen.project,
            asset: key.asset,
            graph: blueprint_editor::GraphTarget::Definition {
                definition: definition.id,
                graph: definition.graphs[0].id,
            },
            project_revision: frozen.project_revision,
            document_revision: frozen.assets[&key].author_revision.unwrap(),
        };
        let mut prepared = crate::run_compile::prepare_graph_trial(
            Arc::new(frozen),
            &builtin_operation_specs(),
            context,
        )
        .unwrap();
        prepared.scenes = f.prepared.scenes.clone();
        let prepared = Arc::new(prepared);
        let ui = RuntimeUiHost::new(
            prepared.clone(),
            eui::WidgetFactoryRegistry::default(),
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            eui::Theme::dark(),
        );
        let mut host = ApplicationRuntimeHost::new(prepared.clone(), ui).unwrap();
        let mut run = ApplicationRun::start(prepared, &mut host).unwrap();
        let root = run.root_owner();
        assert_eq!(
            host.scene_host.test_owner(root).unwrap().kind,
            OwnerKind::Prefab
        );
        assert_eq!(
            host.scene_host.test_owner(root).unwrap().parent,
            Some(run.application_owner())
        );
        assert_eq!(host.scene_host.active_scene(), Some(root));
        let render = host.scene_host.render_source(root).unwrap();
        let frame = render.render_snapshot().unwrap();
        assert_eq!(
            frame.source.root_kind,
            editor_resources::scene::SceneRootKind::Prefab
        );
        assert!(
            frame
                .projection
                .entities
                .iter()
                .any(|entity| entity.id == ProjectedEntityId::Author(document.root))
        );
        drop(frame);
        drop(render);
        run.stop(&mut host);
        assert_eq!(serde_json::to_vec(f.session.state()).unwrap(), before);
    });
}

// A direct symbolic-analysis fixture reuses actual current compiled graph, definition source,
// endpoint and complete per-slot BindingOwner identities. It never invokes a VM or publishes.
fn direct_camera_writer(
    prototype: &CompiledProgram,
    prototype_plan: &InstanceBindingPlan,
    entity: SceneEntityId,
    variable: bool,
    ids: &mut SequenceIdGenerator,
) -> (
    CompiledProgram,
    InstanceBindingPlan,
    blueprint_editor::BindingId,
) {
    let mut program = prototype.clone();
    let mut plan = prototype_plan.clone();
    assert_eq!(program.definition_source, Some(plan.definition_source));
    assert_eq!(program.owner.project, plan.binding_owner.project);
    assert_eq!(program.owner.resource, plan.binding_owner.asset);
    let graph_id = *program
        .graphs
        .keys()
        .next()
        .expect("real current trial graph");
    let binding = ids.generate();
    let var = ids.generate();
    program.required_bindings.insert(
        binding,
        CompiledBindingRequirement::Local {
            object_kind: ObjectKind::Entity,
        },
    );
    plan.bindings.insert(
        binding,
        ResolvedBinding::Local(OwnerLocalSource {
            owner: plan.binding_owner,
            kind: ObjectKind::Entity,
            object: entity.into_raw(),
        }),
    );
    let mut graph = program.graphs[&graph_id].as_ref().clone();
    let source_id = ids.next_raw().to_string();
    let writer_id = ids.next_raw().to_string();
    let source_kind = if variable {
        program
            .variables
            .insert(var, (ValueType::Handle, Value::None));
        plan.variable_bindings.insert(var, binding);
        NodeKind::GetVariable {
            variable: var,
            ty: ValueType::Handle,
        }
    } else {
        NodeKind::GetBinding {
            binding,
            ty: ValueType::Handle,
        }
    };
    graph.add_node(Node::new(source_id.clone(), source_kind));
    let spec = builtin_operation_specs()
        .into_iter()
        .find(|s| s.operation == HostOperation::SceneSetTransform)
        .unwrap();
    let mut writer = Node::new(
        writer_id.clone(),
        NodeKind::HostCommand {
            operation: spec.operation,
            inputs: spec
                .inputs
                .iter()
                .map(|p| (p.name.clone(), p.ty.clone()))
                .collect(),
            outputs: spec
                .outputs
                .iter()
                .map(|p| (p.name.clone(), p.ty.clone()))
                .collect(),
        },
    );
    writer
        .inputs
        .insert("entity".into(), (source_id, "out".into()));
    for name in ["translation", "rotation_euler_degrees", "scale"] {
        let id = ids.next_raw().to_string();
        graph.add_node(Node::new(
            id.clone(),
            NodeKind::Const {
                value: Value::Vector(if name == "scale" { [1.; 3] } else { [0.; 3] }),
            },
        ));
        writer.inputs.insert(name.into(), (id, "out".into()));
    }
    graph.add_node(writer);
    let entry = program
        .entries
        .values()
        .find(|entry| entry.graph == graph_id)
        .expect("current authored prefab.ready entry");
    graph
        .nodes
        .get_mut(&entry.node)
        .unwrap()
        .execution_outputs
        .insert("then".into(), writer_id);
    program.graphs.insert(graph_id, Arc::new(graph));
    (program, plan, binding)
}
#[test]
fn direct_symbolic_camera_pose_analysis_checks_full_owner_entity_and_object_kind() {
    pollster::block_on(async {
        let f = fixture_impl(true).await;
        let key = FrozenAssetKey {
            asset: f.root,
            pinned: None,
        };
        let entity = f.prepared.scenes[&key].source.scene.roots[0];
        let prototype = &f.prepared.programs[&key];
        let plan = &f.prepared.binding_plans[&key];
        let foreign = f.prepared.binding_plans[&FrozenAssetKey {
            asset: f.prefab,
            pinned: None,
        }]
            .binding_owner;
        let before = f.session.state().clone();
        let history = f.session.history_state();
        let mut ids = SequenceIdGenerator::new(75_990_000);
        for variable in [false, true] {
            let (program, mut plan, binding) =
                direct_camera_writer(prototype, plan, entity, variable, &mut ids);
            assert!(statically_writes_camera(&program, &plan, entity));
            let local = match plan.bindings[&binding] {
                ResolvedBinding::Local(local) => local,
                _ => unreachable!(),
            };
            let other_entity = f.prepared.scenes[&FrozenAssetKey {
                asset: f.root,
                pinned: None,
            }]
                .source
                .scene
                .roots[1];
            plan.bindings.insert(
                binding,
                ResolvedBinding::Local(OwnerLocalSource {
                    object: other_entity.into_raw(),
                    ..local
                }),
            );
            assert!(!statically_writes_camera(&program, &plan, entity));
            let document = &f.prepared.scenes[&key].source.scene;
            let component = *document.entities[&entity]
                .components
                .iter()
                .find(|id| {
                    matches!(
                        document.components[id].kind,
                        SceneComponentKind::Transform(_)
                    )
                })
                .unwrap();
            plan.bindings.insert(
                binding,
                ResolvedBinding::Local(OwnerLocalSource {
                    kind: ObjectKind::Component,
                    object: component.into_raw(),
                    ..local
                }),
            );
            let mut component_program = program.clone();
            component_program.required_bindings.insert(
                binding,
                CompiledBindingRequirement::Local {
                    object_kind: ObjectKind::Component,
                },
            );
            assert!(!statically_writes_camera(&component_program, &plan, entity));
            plan.bindings.insert(
                binding,
                ResolvedBinding::Local(OwnerLocalSource {
                    owner: foreign,
                    ..local
                }),
            );
            assert!(!statically_writes_camera(&program, &plan, entity));
        }
        assert_eq!(f.session.state(), &before);
        assert_eq!(f.session.history_state(), history);
    });
}
#[test]
fn camera_pose_preflight_reports_direct_write_conflict_before_runtime_start_and_allows_disabled_controller()
 {
    pollster::block_on(async {
        let f = fixture_impl(true).await;
        let key = FrozenAssetKey {
            asset: f.root,
            pinned: None,
        };
        let prefab_key = FrozenAssetKey {
            asset: f.prefab,
            pinned: None,
        };
        let entity = f.prepared.scenes[&key].source.scene.roots[0];
        let before = f.session.state().clone();
        let history = f.session.history_state();
        let mut ids = SequenceIdGenerator::new(76_990_000);
        let (program, plan, _) = direct_camera_writer(
            &f.prepared.programs[&key],
            &f.prepared.binding_plans[&key],
            entity,
            false,
            &mut ids,
        );
        let mut prefab = scene_editor::PrefabProjectAdapter::new()
            .decode(&f.prepared.frozen.assets[&prefab_key].bytes)
            .unwrap();
        let mut input = Arc::try_unwrap(f.prepared).ok().expect("unique input");
        // Prefab remains a legal reusable definition: ordinary camera/controller, no main.
        prefab
            .scene
            .add_component(
                &mut ids,
                f.entity,
                SceneComponentKind::Camera {
                    projection: CameraProjection::Perspective,
                    field_of_view: 60.,
                    orthographic_height: 10.,
                    near: 0.1,
                    far: 1000.,
                },
            )
            .unwrap();
        prefab
            .scene
            .add_component(
                &mut ids,
                f.entity,
                SceneComponentKind::OrbitCameraController(Default::default()),
            )
            .unwrap();
        assert!(prefab.scene.main_camera.is_none());
        prefab.validate_metadata().unwrap();
        prefab.validate().unwrap();
        Arc::make_mut(&mut Arc::make_mut(input.scenes.get_mut(&prefab_key).unwrap()).source)
            .scene = prefab.scene;
        let mut context = Arc::new(offline_player_context(&Arc::new(input)));
        let host = cell_player::runtime_scene_host::RuntimeSceneHost::new(context.clone());
        assert!(host.validate_camera_pose_drivers().is_ok());
        drop(host);
        let input = Arc::get_mut(&mut context).unwrap();
        input.programs.insert(key, Arc::new(program));
        input.binding_plans.insert(key, plan);
        let snapshot =
            Arc::make_mut(&mut Arc::make_mut(input.scenes.get_mut(&key).unwrap()).source);
        let camera = snapshot
            .scene
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::Camera {
                    projection: CameraProjection::Perspective,
                    field_of_view: 60.,
                    orthographic_height: 10.,
                    near: 0.1,
                    far: 1000.,
                },
            )
            .unwrap();
        let controller = snapshot
            .scene
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::OrbitCameraController(Default::default()),
            )
            .unwrap();
        snapshot.scene.set_main_camera(Some(camera)).unwrap();
        snapshot.scene.validate_metadata().unwrap();
        snapshot.scene.validate().unwrap();
        let host = cell_player::runtime_scene_host::RuntimeSceneHost::new(context.clone());
        let error = host.validate_camera_pose_drivers().unwrap_err();
        assert!(
            error.contains("相机控制器") && error.contains("蓝图 Transform"),
            "{error}"
        );
        assert!(host.test_record_count() == 0);
        assert!(host.test_active().is_none());
        drop(host);
        let input = Arc::get_mut(&mut context).unwrap();
        let snapshot =
            Arc::make_mut(&mut Arc::make_mut(input.scenes.get_mut(&key).unwrap()).source);
        if let SceneComponentKind::OrbitCameraController(value) =
            &mut snapshot.scene.components.get_mut(&controller).unwrap().kind
        {
            value.enabled = false;
        } else {
            unreachable!()
        }
        snapshot.scene.validate_metadata().unwrap();
        let host = cell_player::runtime_scene_host::RuntimeSceneHost::new(context.clone());
        assert!(host.validate_camera_pose_drivers().is_ok());
        assert!(host.test_record_count() == 0);
        assert_eq!(f.session.state(), &before);
        assert_eq!(f.session.history_state(), history);
    });
}

/// Direct shared-Host fixture for pure pre-install driver validation. Formal
/// Project provenance admission remains covered by the real fixture tests above.
fn offline_player_context(
    input: &Arc<PreparedRunInput>,
) -> cell_player::prepared::PreparedPlayerInput {
    let mut context = crate::player_input::prepare_metadata(input).unwrap();
    for (key, source) in &input.scenes {
        let mut runtime = source.source.runtime.as_ref().clone();
        let fingerprint = input.frozen.assets[key].fingerprint;
        runtime.source_identity = Some(editor_resources::scene::SceneSourceIdentity {
            root: None,
            content_hash: fingerprint,
            source_stamp: fingerprint,
        });
        context.scenes.insert(
            *key,
            Arc::new(cell_player::prepared::PreparedSceneRuntimeInput {
                key: *key,
                source: Arc::new(runtime),
                versions: source.versions.clone(),
            }),
        );
    }
    context
}
