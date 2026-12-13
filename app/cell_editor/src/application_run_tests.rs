use super::*;
use crate::run_compile::prepare_run;
use crate::run_input::{FrozenRunInput, RunReadPolicy};
use blueprint::{HostOperation, HostOperationSpec, ObjectKind, RuntimeHandle, SourceOwner};
use blueprint_editor::{
    AuthorValue, BehaviorSlot, BindingDeclaration, BindingKind, BlueprintDefinition,
    ConnectionData, EmbeddedBehavior, EventDeclaration, EventHandlerDeclaration, GraphData,
    GraphDefinition, NodeData, NodeProperty, NodeTemplate, PinType, VariableDeclaration,
    VariableId,
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDomainAdapter, ProjectRevision};
use cell_runtime::RunState;
use db::{AssetKind, BlobId};
use std::time::Duration;

#[derive(Default)]
struct TestHost {
    log: Vec<String>,
    sources: Vec<blueprint::OwnerLocalSource>,
    objects: Vec<(blueprint::OwnerLocalSource, RuntimeObjectHandle)>,
    seen: Vec<OwnerHandle>,
    retired: Vec<OwnerHandle>,
    fail: Option<&'static str>,
}
impl HostDispatcher for TestHost {
    fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
        blueprint::builtin_operation_specs()
            .into_iter()
            .find(|s| s.operation == operation)
    }
    fn prepare_owner(
        &mut self,
        owner: OwnerHandle,
        kind: OwnerKind,
        _: Option<OwnerHandle>,
    ) -> Result<(), String> {
        self.seen.push(owner);
        self.log.push(format!("prepare:{kind:?}"));
        if self.fail == Some("application-prepare") && kind == OwnerKind::Application {
            return Err("application prepare failed".into());
        }
        if self.fail == Some("owner-prepare") && kind != OwnerKind::Application {
            return Err("owner prepare failed".into());
        }
        Ok(())
    }
    fn mount_owner(&mut self, owner: OwnerHandle) -> Result<(), String> {
        self.log.push("mount".into());
        if self.fail == Some("application-mount") && self.seen.len() == 1 {
            return Err("application mount failed".into());
        }
        if self.fail == Some("mount") && self.seen.len() > 1 {
            return Err("mount failed".into());
        }
        assert!(self.seen.contains(&owner));
        Ok(())
    }
    fn retire_owner(&mut self, owner: OwnerHandle) {
        self.log.push("retire".into());
        self.retired.push(owner);
    }
}
impl ApplicationHost<crate::run_input::FrozenRunAsset> for TestHost {
    fn prepare_asset(
        &mut self,
        _: OwnerHandle,
        _: &FrozenRunAsset,
    ) -> Result<Vec<LocalSource>, String> {
        self.log.push("asset".into());
        if self.fail == Some("asset") {
            return Err("asset failed".into());
        }
        Ok(Vec::new())
    }
    fn prepare_binding_asset(
        &mut self,
        owner: OwnerHandle,
        asset: &FrozenRunAsset,
        site: blueprint::BindingOwner,
    ) -> Result<Vec<blueprint::OwnerLocalSource>, String> {
        self.prepare_asset(owner, asset)?;
        if self.sources.iter().any(|source| source.owner != site) {
            return Err("foreign physical owner".into());
        }
        Ok(self.sources.clone())
    }
    fn bind_binding_objects(
        &mut self,
        _: OwnerHandle,
        objects: &[(blueprint::OwnerLocalSource, RuntimeObjectHandle)],
    ) -> Result<(), String> {
        self.log.push("bind".into());
        self.objects = objects.to_vec();
        if self.fail == Some("bind") {
            return Err("bind failed".into());
        }
        Ok(())
    }
    fn bind_objects(
        &mut self,
        _: OwnerHandle,
        objects: &[(LocalSource, RuntimeObjectHandle)],
    ) -> Result<(), String> {
        self.log.push("bind".into());
        if !objects.is_empty() {
            return Err("static fixture has no local binding".into());
        }
        if self.fail == Some("bind") {
            return Err("bind failed".into());
        }
        Ok(())
    }
}
struct Fixture {
    input: Arc<PreparedRunInput>,
    key: FrozenAssetKey,
    variable: VariableId,
    local: Option<blueprint::OwnerLocalSource>,
    bytes: Vec<u8>,
}
fn fixture(kind: RunEntryKind, local_binding: bool) -> Fixture {
    let mut ids = SequenceIdGenerator::new(14_000_000);
    let project: db::ProjectId = ids.generate();
    let asset: db::AssetId = ids.generate();
    let mut definition = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    let event = ids.generate();
    let variable = ids.generate();
    let begin = NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
    let set = NodeData::new(ids.generate(), NodeTemplate::SetVariable);
    let mut number = NodeData::new(ids.generate(), NodeTemplate::Float);
    number.property = NodeProperty::Float(42.);
    let (begin_id, set_id, number_id) = (begin.id, set.id, number.id);
    definition.variables.push(VariableDeclaration {
        id: variable,
        name: "ready_count".into(),
        data_type: PinType::Number,
        default: AuthorValue::Number(0.),
    });
    definition.main_event_graph = Some(graph);
    definition.graphs.push(GraphDefinition {
        locals: vec![],
        id: graph,
        name: "Ready".into(),
        data: GraphData {
            presentation: Default::default(),
            nodes: vec![begin, set, number],
            ..Default::default()
        },
    });
    blueprint_editor::author_signature::configure_node(
        &mut definition,
        graph,
        set_id,
        NodeProperty::Variable(Some(variable)),
        &[],
    )
    .unwrap();
    let pin = |id, key: &str| {
        let node = definition
            .graph(graph)
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.id == id)
            .unwrap();
        (0..node.pin_count())
            .find(|i| node.pin(*i).unwrap().id.as_ref() == key)
            .map(|i| node.pins[i])
            .unwrap()
    };
    let wires = vec![
        ConnectionData {
            from_node: begin_id,
            from_pin: pin(begin_id, "then"),
            to_node: set_id,
            to_pin: pin(set_id, "exec"),
        },
        ConnectionData {
            from_node: number_id,
            from_pin: pin(number_id, "value"),
            to_node: set_id,
            to_pin: pin(set_id, "value"),
        },
    ];
    definition.graphs[0].data.connections = wires;
    definition.events.push(EventDeclaration {
        host_event: Some(
            match kind {
                RunEntryKind::Blueprint => "blueprint.ready",
                RunEntryKind::Ui => "ui.mount",
                RunEntryKind::Scene => "scene.ready",
                RunEntryKind::Prefab => "prefab.ready",
                RunEntryKind::Effect => "effect.ready",
            }
            .into(),
        ),
        entry: Some(begin_id),
        id: event,
        name: "Ready".into(),
        parameters: vec![],
    });
    definition.handlers.push(EventHandlerDeclaration {
        id: ids.generate(),
        event,
        graph,
        entry: begin_id,
        target: None,
        host_event: match kind {
            RunEntryKind::Blueprint => "blueprint.ready",
            RunEntryKind::Ui => "ui.mount",
            RunEntryKind::Scene => "scene.ready",
            RunEntryKind::Prefab => "prefab.ready",
            RunEntryKind::Effect => "effect.ready",
        }
        .into(),
    });
    let owner = SourceOwner {
        project: project.into_raw(),
        resource: asset.into_raw(),
        definition: definition.id,
    };
    let mut local = None;
    let (asset_kind, bytes) = match kind {
        RunEntryKind::Blueprint => {
            let doc = blueprint_editor::BlueprintProgramDocument::new(
                blueprint_editor::BehaviorAttachment::from_inline(
                    ids.generate(),
                    EmbeddedBehavior {
                        definition,
                        slot: BehaviorSlot::default(),
                    },
                ),
                graph,
            );
            (
                AssetKind::Blueprint,
                blueprint_editor::encode_program(&doc).unwrap(),
            )
        }
        RunEntryKind::Ui => {
            let adapter = ui_editor::UiProjectAdapter::new();
            let mut json: serde_json::Value =
                serde_json::from_slice(&adapter.create_document(asset).unwrap()).unwrap();
            let mut behavior = EmbeddedBehavior::<
                cell_project::ProjectDomainAssetReference,
                ui_editor::behavior::UiBehaviorTarget,
            > {
                definition,
                slot: BehaviorSlot::default(),
            };
            if local_binding {
                let node: ui_editor::UiNodeId =
                    serde_json::from_value(json["root"].clone()).unwrap();
                let binding = ids.generate();
                behavior.definition.bindings.push(BindingDeclaration {
                    id: binding,
                    name: "root".into(),
                    kind: BindingKind::LocalTarget,
                });
                behavior.slot.targets.insert(
                    binding,
                    ui_editor::behavior::UiBehaviorTarget::Widget { node },
                );
                local = Some(LocalSource {
                    owner,
                    kind: ObjectKind::UiWidget,
                    object: node.into_raw(),
                });
            }
            json["attachment"] = serde_json::to_value(
                blueprint_editor::BehaviorAttachment::from_inline(ids.generate(), behavior),
            )
            .unwrap();
            let bytes = serde_json::to_vec(&json).unwrap();
            adapter.validate_document(&bytes).unwrap();
            (AssetKind::Custom("ui".into()), bytes)
        }
        RunEntryKind::Scene => {
            let adapter = scene_editor::SceneProjectAdapter::new();
            let mut doc = adapter
                .decode(&adapter.create_document(asset).unwrap())
                .unwrap();
            doc.attachment = Some(blueprint_editor::BehaviorAttachment::from_inline(
                ids.generate(),
                EmbeddedBehavior {
                    definition,
                    slot: BehaviorSlot::default(),
                },
            ));
            (AssetKind::Scene, adapter.encode(&doc).unwrap())
        }
        RunEntryKind::Prefab => {
            let adapter = scene_editor::PrefabProjectAdapter::new();
            let mut doc = adapter
                .decode(&adapter.create_document(asset).unwrap())
                .unwrap();
            doc.scene.attachment = Some(blueprint_editor::BehaviorAttachment::from_inline(
                ids.generate(),
                EmbeddedBehavior {
                    definition,
                    slot: BehaviorSlot::default(),
                },
            ));
            (AssetKind::Prefab, adapter.encode(&doc).unwrap())
        }
        RunEntryKind::Effect => {
            let adapter = scene_editor::EffectAdapter::new();
            let mut effect = cell_3d::effects::ops::ParticlePreset::Fountain.build("Test FX");
            effect.attachment = Some(blueprint_editor::BehaviorAttachment::from_inline(
                ids.generate(),
                EmbeddedBehavior {
                    definition,
                    slot: BehaviorSlot::default(),
                },
            ));
            let doc = cell_3d::asset::AssetDocument::new(cell_3d::asset::AssetData::Effect(effect));
            let bytes = doc.encode().unwrap();
            adapter.validate_document(&bytes).unwrap();
            (scene_editor::effect_asset_kind(), bytes)
        }
    };
    let key = FrozenAssetKey {
        asset,
        pinned: None,
    };
    let fingerprint = BlobId::for_bytes(&bytes);
    let mut frozen = FrozenRunInput {
        project,
        project_revision: ProjectRevision::new(17),
        root: key,
        policy: RunReadPolicy::ConfirmedAuthor,
        assets: BTreeMap::from([(
            key,
            FrozenRunAsset {
                key,
                path: db::AssetPath::new("Scenes/Test.scene").unwrap(),
                kind: asset_kind,
                domain: "test".into(),
                saved_revision: None,
                author_revision: Some(4),
                dirty: true,
                bytes: Arc::new(bytes.clone()),
                fingerprint,
                references: vec![],
                blobs: BTreeMap::new(),
            },
        )]),
        fingerprint,
        floating: BTreeMap::from([(asset, key)]),
        payload_bytes_limit: 1024 * 1024,
        author_cursor: None,
    };
    if kind == RunEntryKind::Prefab {
        // Prefabs are runtime children, not project main entries. Compile the
        // exact Prefab dependency through a valid Scene root that references it.
        let root = FrozenAssetKey {
            asset: ids.generate(),
            pinned: None,
        };
        let adapter = scene_editor::SceneProjectAdapter::new();
        let mut scene = adapter
            .decode(&adapter.create_document(root.asset).unwrap())
            .unwrap();
        // Only the Prefab supplies behavior in this fixture.
        scene.attachment = None;
        scene
            .instantiate_prefab(&mut ids, None, asset, "Test Prefab")
            .unwrap();
        let scene_bytes = adapter.encode(&scene).unwrap();
        let scene_fingerprint = BlobId::for_bytes(&scene_bytes);
        frozen.assets.insert(
            root,
            FrozenRunAsset {
                key: root,
                path: db::AssetPath::new("Scenes/PrefabRoot.scene").unwrap(),
                kind: AssetKind::Scene,
                domain: "scene".into(),
                saved_revision: None,
                author_revision: Some(4),
                dirty: true,
                bytes: Arc::new(scene_bytes),
                fingerprint: scene_fingerprint,
                references: vec![cell_project::ProjectDomainAssetReference {
                    asset,
                    pinned_revision: None,
                    expected_kind: Some(AssetKind::Prefab),
                }],
                blobs: BTreeMap::new(),
            },
        );
        frozen.root = root;
        frozen.floating.insert(root.asset, root);
        frozen.fingerprint = BlobId::for_bytes(
            &[
                fingerprint.as_bytes().as_slice(),
                scene_fingerprint.as_bytes().as_slice(),
            ]
            .concat(),
        );
    }
    let input =
        Arc::new(prepare_run(Arc::new(frozen), &blueprint::builtin_operation_specs()).unwrap());
    let local = local.map(|source| blueprint::OwnerLocalSource {
        owner: input.binding_plans[&key].binding_owner,
        kind: source.kind,
        object: source.object,
    });
    Fixture {
        input,
        key,
        variable,
        local,
        bytes,
    }
}
#[test]
fn pure_blueprint_completes_without_mutating_author_input() {
    let f = fixture(RunEntryKind::Blueprint, false);
    let mut host = TestHost::default();
    let mut run = ApplicationRun::start(f.input.clone(), &mut host).unwrap();
    assert_eq!(run.root_owner(), run.application_owner());
    let instance = run.root_instance().unwrap();
    assert_eq!(instance.owner, run.root_owner());
    assert_eq!(
        run.session().variable(instance, f.variable).unwrap(),
        Value::Float(0.)
    );
    assert_eq!(run.tick(Duration::ZERO, &mut host).unwrap().faults, 0);
    assert_eq!(run.observe().state, RunState::Completed);
    assert_eq!(
        run.session().variable(instance, f.variable).unwrap(),
        Value::Float(42.)
    );
    assert_eq!(
        run.frozen_input().assets[&run.root_key()].bytes.as_slice(),
        f.bytes
    );
    assert_eq!(
        run.frozen_input().project_revision,
        ProjectRevision::new(17)
    );
    assert_eq!(
        run.frozen_input().assets[&run.root_key()].author_revision,
        Some(4)
    );
    assert!(run.frozen_input().assets[&run.root_key()].dirty);
    run.stop(&mut host);
    assert_eq!(run.observe().owners, 0);
    assert_eq!(run.observe().instances, 0);
}

#[test]
fn debug_start_captures_short_blueprint_before_first_effect_and_runs_startup_once() {
    let f = fixture(RunEntryKind::Blueprint, false);
    let mut host = TestHost::default();
    let mut run = ApplicationRun::start(f.input.clone(), &mut host).unwrap();
    let instance = run.root_instance().unwrap();
    let mut lease = run.debug_on_start(51, &mut host).unwrap().unwrap();
    assert_eq!(lease.scope.instance, instance);
    assert_eq!(run.observe().state, RunState::Paused);
    assert_eq!(
        run.session().variable(instance, f.variable).unwrap(),
        Value::Float(0.)
    );
    let snapshot = run
        .session()
        .debug_frames(&lease, Default::default())
        .unwrap();
    assert!(!snapshot.frames.is_empty());
    assert_eq!(snapshot.scope, lease.scope);
    let scope = lease.scope;
    for _ in 0..32 {
        let report = run
            .session_mut()
            .debug_control(&lease, blueprint::DebugCommand::StepInto, &mut host)
            .unwrap();
        if matches!(report.state, cell_runtime::DebugTargetState::Completed) {
            break;
        }
        lease = report.lease.unwrap();
        assert_eq!(lease.scope, scope);
    }
    assert_eq!(
        run.session().variable(instance, f.variable).unwrap(),
        Value::Float(42.)
    );
    assert!(run.session().debug_targets(16).unwrap().is_empty());
    run.resume().unwrap();
    run.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(run.observe().state, RunState::Completed);
    assert!(run.debug_on_start(51, &mut host).is_err());
    assert_eq!(
        run.frozen_input().assets[&run.root_key()].bytes.as_slice(),
        f.bytes
    );
}
#[test]
fn static_ui_scene_mount_before_ready_and_stay_alive_when_idle() {
    for kind in [RunEntryKind::Ui, RunEntryKind::Scene] {
        let f = fixture(kind, false);
        let mut host = TestHost::default();
        let mut run = ApplicationRun::start(f.input, &mut host).unwrap();
        let instance = run.root_instance().unwrap();
        assert_ne!(run.root_owner(), run.application_owner());
        assert_eq!(
            run.session().variable(instance, f.variable).unwrap(),
            Value::Float(0.)
        );
        let asset_step = host.log.iter().position(|event| event == "asset").unwrap();
        let bind_step = host.log.iter().position(|event| event == "bind").unwrap();
        let mount_step = host.log.iter().rposition(|event| event == "mount").unwrap();
        let owner_prepare = host
            .log
            .iter()
            .position(|event| {
                event
                    == if kind == RunEntryKind::Ui {
                        "prepare:Ui"
                    } else {
                        "prepare:Scene"
                    }
            })
            .unwrap();
        assert!(asset_step < bind_step && bind_step < mount_step);
        assert!(owner_prepare < mount_step);
        run.tick(Duration::ZERO, &mut host).unwrap();
        assert_eq!(
            run.session().variable(instance, f.variable).unwrap(),
            Value::Float(42.)
        );
        assert_eq!(run.observe().state, RunState::Running);
        run.stop(&mut host);
        assert_eq!(host.retired.len(), 2);
    }
}
#[test]
fn local_mapping_and_runtime_resource_handles_retain_exact_sources() {
    let f = fixture(RunEntryKind::Ui, true);
    let source = f.local.unwrap();
    let mut host = TestHost {
        sources: vec![source],
        ..Default::default()
    };
    let mut run = ApplicationRun::start(f.input.clone(), &mut host).unwrap();
    assert_eq!(host.objects.len(), 1);
    assert_eq!(host.objects[0].0, source);
    assert_eq!(host.objects[0].1.owner, run.root_owner());
    assert_eq!(host.objects[0].1.kind, ObjectKind::UiWidget);
    run.session()
        .validate_handle(RuntimeHandle::Object(host.objects[0].1))
        .unwrap();
    for resource in &f.input.resources {
        run.session().validate_resource(*resource).unwrap();
    }
    let object = host.objects[0].1;
    run.stop(&mut host);
    assert!(
        run.session()
            .validate_handle(RuntimeHandle::Object(object))
            .is_err()
    );
}
#[test]
fn missing_local_or_failed_static_host_steps_retire_all_candidates() {
    for fail in [
        "missing",
        "asset",
        "bind",
        "owner-prepare",
        "mount",
        "foreign",
    ] {
        let f = fixture(RunEntryKind::Ui, true);
        let mut source = f.local.unwrap();
        if fail == "foreign" {
            source.owner.asset = cell_id::SystemIdGenerator
                .generate::<db::AssetId>()
                .into_raw();
        }
        let mut host = TestHost {
            sources: if fail == "missing" {
                vec![]
            } else {
                vec![source]
            },
            fail: Some(fail),
            ..Default::default()
        };
        assert!(ApplicationRun::start(f.input, &mut host).is_err(), "{fail}");
        assert_eq!(host.retired.len(), 2, "{fail}: {:?}", host.log);
        assert_ne!(host.retired[0], host.retired[1]);
        assert!(host.seen.iter().all(|owner| host.retired.contains(owner)));
    }
}
#[test]
fn pause_resume_and_source_changes_preserve_one_run_and_author_baseline() {
    let f = fixture(RunEntryKind::Ui, false);
    let mut host = TestHost::default();
    let mut run = ApplicationRun::start(f.input, &mut host).unwrap();
    let before = run.observe();
    let instance = run.root_instance().unwrap();
    run.source_changed();
    assert!(run.observe().source_stale);
    assert_eq!(run.observe().run, before.run);
    assert_eq!(run.observe().state, RunState::Running);
    run.pause().unwrap();
    run.tick(Duration::from_secs(5), &mut host).unwrap();
    assert_eq!(run.observe().active_time, before.active_time);
    assert_eq!(
        run.session().variable(instance, f.variable).unwrap(),
        Value::Float(0.)
    );
    run.resume().unwrap();
    run.tick(Duration::from_millis(10), &mut host).unwrap();
    assert_eq!(
        run.session().variable(instance, f.variable).unwrap(),
        Value::Float(42.)
    );
    assert_eq!(run.observe().run, before.run);
    assert_eq!(
        run.frozen_input().assets[&run.root_key()].bytes.as_slice(),
        f.bytes
    );
    run.stop(&mut host);
}

#[test]
fn application_prepare_and_mount_failure_retire_the_only_candidate() {
    for fail in ["application-prepare", "application-mount"] {
        let f = fixture(RunEntryKind::Blueprint, false);
        let mut host = TestHost {
            fail: Some(fail),
            ..Default::default()
        };
        assert!(ApplicationRun::start(f.input, &mut host).is_err());
        assert_eq!(host.seen.len(), 1);
        assert_eq!(host.retired, host.seen);
        assert!(
            !host
                .log
                .iter()
                .any(|event| event == "asset" || event == "bind")
        );
    }
}

#[test]
fn two_runs_have_independent_variables_and_reject_each_others_handles() {
    let f = fixture(RunEntryKind::Ui, true);
    let mut first_host = TestHost {
        sources: vec![f.local.unwrap()],
        ..Default::default()
    };
    let mut second_host = TestHost {
        sources: vec![f.local.unwrap()],
        ..Default::default()
    };
    let mut first = ApplicationRun::start(f.input.clone(), &mut first_host).unwrap();
    let mut second = ApplicationRun::start(f.input, &mut second_host).unwrap();
    let first_instance = first.root_instance().unwrap();
    let second_instance = second.root_instance().unwrap();
    assert_ne!(first.observe().run, second.observe().run);
    first.tick(Duration::ZERO, &mut first_host).unwrap();
    assert_eq!(
        first
            .session()
            .variable(first_instance, f.variable)
            .unwrap(),
        Value::Float(42.)
    );
    assert_eq!(
        second
            .session()
            .variable(second_instance, f.variable)
            .unwrap(),
        Value::Float(0.)
    );
    assert!(
        first
            .session()
            .validate_handle(RuntimeHandle::Object(second_host.objects[0].1))
            .is_err()
    );
    assert!(
        second
            .session()
            .variable(first_instance, f.variable)
            .is_err()
    );
    assert_eq!(
        first.frozen_input().assets[&first.root_key()]
            .bytes
            .as_slice(),
        f.bytes
    );
    first.stop(&mut first_host);
    second.stop(&mut second_host);
}

#[test]
fn behavior_programs_require_an_instance_plan_before_host_asset_preparation() {
    for kind in [
        RunEntryKind::Blueprint,
        RunEntryKind::Ui,
        RunEntryKind::Scene,
        RunEntryKind::Prefab,
    ] {
        let mut f = fixture(kind, false);
        let key = f.key;
        assert!(f.input.programs.contains_key(&key));
        assert!(
            Arc::get_mut(&mut f.input)
                .unwrap()
                .binding_plans
                .remove(&key)
                .is_some()
        );
        let mut host = TestHost::default();
        let (error, preparation_start) = if kind == RunEntryKind::Prefab {
            let mut run = ApplicationRun::start(f.input.clone(), &mut host).unwrap();
            let root_owner = run.root_owner();
            let child = run
                .session_mut()
                .create_owner(OwnerKind::Prefab, Some(root_owner))
                .unwrap();
            let preparation_start = host.log.len();
            let error =
                prepare_runtime_instance(&f.input, key, run.session_mut(), &mut host, child)
                    .expect_err("a compiled Prefab without its instance plan must be rejected");
            run.session_mut().destroy_owner(child, &mut host).unwrap();
            run.stop(&mut host);
            (error, preparation_start)
        } else {
            (
                ApplicationRun::start(f.input, &mut host)
                    .err()
                    .expect("a compiled program without its instance plan must be rejected"),
                0,
            )
        };
        assert!(error.contains("行为程序缺少实例绑定计划"), "{error}");
        assert!(
            !host.log[preparation_start..]
                .iter()
                .any(|event| event == "asset" || event == "bind")
        );
        assert!(host.seen.iter().all(|owner| host.retired.contains(owner)));
    }
}

#[test]
fn static_documents_without_behavior_mount_without_an_instance_and_keep_running() {
    for kind in [RunEntryKind::Ui, RunEntryKind::Scene, RunEntryKind::Prefab] {
        let f = fixture(kind, false);
        let mut frozen = (*f.input.frozen).clone();
        let asset = frozen.assets.get_mut(&f.key).unwrap();
        let mut json: serde_json::Value = serde_json::from_slice(&asset.bytes).unwrap();
        if kind == RunEntryKind::Prefab {
            json["scene"]["attachment"] = serde_json::Value::Null;
        } else {
            json["attachment"] = serde_json::Value::Null;
        }
        let bytes = serde_json::to_vec(&json).unwrap();
        asset.fingerprint = BlobId::for_bytes(&bytes);
        asset.bytes = Arc::new(bytes);
        frozen.fingerprint = BlobId::for_bytes(
            &frozen
                .assets
                .values()
                .flat_map(|asset| asset.fingerprint.as_bytes().iter().copied())
                .collect::<Vec<_>>(),
        );
        let input = Arc::new(prepare_run(Arc::new(frozen), &[]).unwrap());
        assert!(input.programs.is_empty());
        assert!(input.binding_plans.is_empty());
        let mut host = TestHost::default();
        let mut run = ApplicationRun::start(input.clone(), &mut host).unwrap();
        assert!(run.root_instance().is_none());
        let owners = if kind == RunEntryKind::Prefab {
            let root_owner = run.root_owner();
            let child = run
                .session_mut()
                .create_owner(OwnerKind::Prefab, Some(root_owner))
                .unwrap();
            let instance =
                prepare_runtime_instance(&input, f.key, run.session_mut(), &mut host, child)
                    .unwrap();
            assert!(instance.is_none());
            run.session_mut().mount_owner(child, &mut host).unwrap();
            3
        } else {
            2
        };
        assert_eq!(run.observe().owners, owners);
        assert_eq!(
            host.log.iter().filter(|event| *event == "asset").count(),
            owners - 1
        );
        assert_eq!(
            host.log.iter().filter(|event| *event == "bind").count(),
            owners - 1
        );
        run.tick(Duration::from_millis(16), &mut host).unwrap();
        assert_eq!(run.observe().state, RunState::Running);
        assert_eq!(run.observe().instances, 0);
        run.stop(&mut host);
        assert_eq!(host.retired.len(), owners);
    }
}

#[test]
fn compiler_fingerprint_tracks_project_version_and_host_abi() {
    let f = fixture(RunEntryKind::Ui, false);
    let mut changed = (*f.input.frozen).clone();
    changed.project_revision = ProjectRevision::new(changed.project_revision.value() + 1);
    let prepared = prepare_run(Arc::new(changed), &blueprint::builtin_operation_specs()).unwrap();
    assert_ne!(f.input.compiler_fingerprint, prepared.compiler_fingerprint);
    let mut specs = blueprint::builtin_operation_specs();
    specs
        .iter_mut()
        .find(|spec| spec.operation == HostOperation::RuntimeLog)
        .unwrap()
        .version += 1;
    let prepared = prepare_run(f.input.frozen.clone(), &specs).unwrap();
    assert_ne!(f.input.compiler_fingerprint, prepared.compiler_fingerprint);
}
