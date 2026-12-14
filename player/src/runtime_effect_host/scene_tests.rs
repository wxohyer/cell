//! Compiled Timeline → Owner-local binding → live Scene render snapshot, no GPU.
use super::*;
use crate::{
    ApplicationRun,
    application_runtime_host::ApplicationRuntimeHost,
    driver::AdvanceOptions,
    functions::diagnostics::LibraryAdvanceDriver,
    prepared::{PlayerResourceDirectory, PreparedSceneRuntimeInput, RuntimeEntryPolicy},
    scene::{execution::SceneRenderSource, test_support::fixture},
};
use blueprint::{
    CompiledBindingRequirement, CompiledEntry, CompiledProgram, DefinitionSourceKey, EntryKey,
    FrozenResourceRef, Graph, InstanceBindingPlan, Node, NodeKind, ResolvedBinding, ResourceKind,
    ResourceVersion, ValueType,
};
use blueprint_definition::{
    TimelineDefinition, TimelineFloatKey, TimelineTrack, TimelineTrackKind,
};
use cell_3d::{document::SceneComponentKind, projection::project_static_scene};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_resources::scene::SceneSourceIdentity;
use std::time::Duration;

fn double_mount() -> Arc<PreparedPlayerInput> {
    let mut source = fixture(false, false).snapshot;
    let mut ids = SystemIdGenerator;
    let (version, effect) = source.effects.first_key_value().unwrap();
    let (version, effect) = (*version, effect.clone());
    let other = source
        .scene
        .create_entity(&mut ids, None, "Second FX instance")
        .unwrap();
    let binding = source
        .scene
        .components
        .values()
        .find(|c| matches!(c.kind, SceneComponentKind::Effect(_)))
        .unwrap()
        .kind
        .clone();
    source
        .scene
        .add_component(&mut ids, other, binding)
        .unwrap();
    source.scene.validate().unwrap();
    source.projection = project_static_scene(
        &source.scene,
        &source.resources,
        Default::default(),
        &|| false,
    )
    .unwrap();

    let fingerprint = db::BlobId::for_bytes(&serde_json::to_vec(&source.scene).unwrap());
    source.source_identity = Some(SceneSourceIdentity {
        root: None,
        content_hash: fingerprint,
        source_stamp: fingerprint,
    });
    let root = RuntimeAssetKey {
        asset: source.scene_asset,
        pinned: None,
    };
    let fx = RuntimeAssetKey {
        asset: version.asset,
        pinned: Some(version.revision),
    };
    let project = source.project;
    let scene_ref = FrozenResourceRef {
        project: project.into_raw(),
        resource: root.asset.into_raw(),
        kind: ResourceKind::Scene,
        version: ResourceVersion::Published {
            revision: ids.generate::<db::AssetRevisionId>().into_raw(),
        },
    };
    let fx_ref = FrozenResourceRef {
        project: project.into_raw(),
        resource: fx.asset.into_raw(),
        kind: ResourceKind::Effect,
        version: ResourceVersion::Published {
            revision: version.revision.into_raw(),
        },
    };
    let definition_source = DefinitionSourceKey {
        resource: fx_ref,
        definition: ids.generate(),
    };
    let binding_owner = BindingOwner {
        project: project.into_raw(),
        asset: fx.asset.into_raw(),
        slot: ids.generate(),
    };
    let binding = ids.generate();
    let mut program = CompiledProgram::new(SourceOwner {
        project: project.into_raw(),
        resource: fx.asset.into_raw(),
        definition: definition_source.definition,
    });
    program.definition_source = Some(definition_source);
    program.required_bindings.insert(
        binding,
        CompiledBindingRequirement::Local {
            object_kind: ObjectKind::EffectEmitter,
        },
    );
    program
        .required_specs
        .extend(builtin_operation_specs().into_iter().filter(|spec| {
            matches!(
                spec.operation,
                HostOperation::EffectSetEmitterSize | HostOperation::EffectSetEmitterTint
            )
        }));
    let mut graph = Graph::new();
    graph.add_node(Node::new("start", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "emitter",
        NodeKind::GetBinding {
            binding,
            ty: ValueType::Handle,
        },
    ));
    graph.add_node(Node::new(
        "fade",
        NodeKind::Timeline(Arc::new(TimelineDefinition {
            length: 0.2,
            use_last_keyframe: false,
            tracks: vec![TimelineTrack {
                id: "scale".into(),
                name: "Scale".into(),
                kind: TimelineTrackKind::Float {
                    keys: vec![
                        TimelineFloatKey::linear(0., 1.),
                        TimelineFloatKey::linear(0.2, 3.),
                    ],
                },
            }],
            ..Default::default()
        })),
    ));
    graph.add_node(Node::new(
        "color",
        NodeKind::Const {
            value: Value::Color([1., 0.5, 0., 1.]),
        },
    ));
    for (name, op, port, ty) in [
        (
            "size",
            HostOperation::EffectSetEmitterSize,
            "size_multiplier",
            ValueType::Float,
        ),
        (
            "tint",
            HostOperation::EffectSetEmitterTint,
            "tint",
            ValueType::Color,
        ),
    ] {
        graph.add_node(Node::new(
            name,
            NodeKind::HostCommand {
                operation: op,
                inputs: BTreeMap::from([("target".into(), ValueType::Handle), (port.into(), ty)]),
                outputs: BTreeMap::new(),
            },
        ));
        graph.connect("emitter", "out", name, "target").unwrap();
    }
    graph
        .connect_execution_pin("start", "then", "fade", "play_from_start")
        .unwrap();
    graph.connect_execution("fade", "update", "size").unwrap();
    graph.connect_execution("size", "then", "tint").unwrap();
    graph
        .connect("fade", "scale", "size", "size_multiplier")
        .unwrap();
    graph.connect("color", "out", "tint", "tint").unwrap();
    let id = ids.generate();
    let entry = EntryKey::Handler(ids.generate());
    program.graphs.insert(id, Arc::new(graph));
    program.entries.insert(
        entry,
        CompiledEntry {
            graph: id,
            node: "start".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );
    program.startup.push(entry);
    let plan = InstanceBindingPlan {
        binding_owner,
        endpoint_source: fx_ref,
        definition_source,
        bindings: BTreeMap::from([(
            binding,
            ResolvedBinding::Local(OwnerLocalSource {
                owner: binding_owner,
                kind: ObjectKind::EffectEmitter,
                object: effect_emitter_object_id(
                    fx.asset.into_raw(),
                    &effect.emitter(0).unwrap().id,
                ),
            }),
        )]),
        initial_values: Default::default(),
        variable_bindings: Default::default(),
        imports: Default::default(),
    };
    Arc::new(PreparedPlayerInput {
        published_content_id: None,
        installation: None,
        library_catalog: Arc::new(crate::functions::builtin::catalog().to_vec()),
        function_libraries: Arc::default(),
        sync_functions: Arc::default(),
        frozen: Arc::new(PlayerResourceDirectory {
            project,
            root,
            assets: BTreeMap::from([
                (
                    root,
                    PlayerRunAsset {
                        key: root,
                        path: db::AssetPath::new("Main.scene").unwrap(),
                        kind: db::AssetKind::Scene,
                        fingerprint,
                        source: Some(scene_ref),
                        logical_bytes: 0,
                    },
                ),
                (
                    fx,
                    PlayerRunAsset {
                        key: fx,
                        path: db::AssetPath::new("Spark.fx").unwrap(),
                        kind: db::AssetKind::Custom("cell.effect".into()),
                        fingerprint: db::BlobId::for_bytes(&serde_json::to_vec(&*effect).unwrap()),
                        source: Some(fx_ref),
                        logical_bytes: 0,
                    },
                ),
            ]),
            floating: BTreeMap::from([(root.asset, root)]),
        }),
        entry: cell_resources::RuntimeEntryKind::Scene,
        entry_policy: RuntimeEntryPolicy::ProjectMain,
        programs: BTreeMap::from([(fx, Arc::new(program))]),
        binding_plans: BTreeMap::from([(fx, plan)]),
        resources: vec![scene_ref, fx_ref],
        library_types: vec![],
        scenes: BTreeMap::from([(
            root,
            Arc::new(PreparedSceneRuntimeInput {
                key: root,
                source: Arc::new(source),
                versions: BTreeMap::from([(version, fx)]),
            }),
        )]),
        effects: BTreeMap::from([(fx, effect)]),
        ui_documents: Default::default(),
        constructor_overrides: Default::default(),
        resource_retention: vec![],
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        native_helper: None,
    })
}

fn frames(host: &ApplicationRuntimeHost, owner: OwnerHandle) -> Vec<EffectFrame> {
    host.scene_host
        .render_source(owner)
        .unwrap()
        .render_snapshot()
        .unwrap()
        .effect_inputs
        .iter()
        .map(|input| input.frame.clone())
        .collect()
}

#[test]
fn timeline_changes_real_render_inputs_and_stop_cannot_cross_owner_boundary() {
    for steps in [&[100_u64][..], &[25; 4][..]] {
        let input = double_mount();
        let ui = crate::ui::host::RuntimeUiHost::new(
            input.clone(),
            eui::WidgetFactoryRegistry::default(),
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            eui::Theme::default(),
        );
        let mut host = ApplicationRuntimeHost::new(input.clone(), ui).unwrap();
        let mut run = ApplicationRun::start(input, &mut host).unwrap();
        let owner = run.root_owner();
        let before = frames(&host, owner);
        assert_eq!(before.len(), 2);
        let epoch = |host: &ApplicationRuntimeHost| {
            host.scene_host
                .render_source(owner)
                .unwrap()
                .render_snapshot()
                .unwrap()
                .sample_epoch
        };
        let mut driver = LibraryAdvanceDriver::default();
        for ms in std::iter::once(0).chain(steps.iter().copied()) {
            let last = epoch(&host);
            driver.begin_frame();
            run.drive_frame(
                &mut host,
                Duration::from_millis(ms),
                AdvanceOptions::default(),
                driver.work_epoch(),
            )
            .unwrap();
            driver.end_frame();
            // One sample for scene time and at most one more for the entire
            // FX batch, even when both Timelines catch up over six substeps.
            assert!(epoch(&host) <= last + 2);
        }
        assert!(
            run.session().observe().diagnostics.is_empty(),
            "{:?}",
            run.session().observe().diagnostics
        );
        let middle = frames(&host, owner);
        for (frame, initial) in middle.iter().zip(&before) {
            assert_eq!(frame.particles.len(), 1);
            let particle = &frame.particles[0];
            assert!(
                (particle.size - 2. * initial.particles[0].size).abs() < 1e-6,
                "{particle:?}"
            );
            assert_eq!(particle.color, [1., 0.5, 0., 1.]);
            assert_eq!(particle.id, initial.particles[0].id);
        }
        let children = host.effect_host.owners.values().collect::<Vec<_>>();
        assert_eq!(children.len(), 2);
        assert!(Arc::ptr_eq(
            children[0].program.as_ref().unwrap(),
            children[1].program.as_ref().unwrap()
        ));
        let a = children[0].instance.unwrap();
        let aa = children[0].self_object.unwrap();
        let bb = children[1].self_object.unwrap();
        let scope = InvocationScope {
            run: a.owner.run,
            owner: a.owner,
            instance: a,
            invocation: SystemIdGenerator.generate(),
            task: SystemIdGenerator.generate(),
        };
        let call = EffectCallId {
            invocation: scope.invocation,
            frame: SystemIdGenerator.generate(),
            node: "test".into(),
            ordinal: 1,
        };
        let mut send = |op, target| {
            host.effect_host.command(
                &scope,
                &call,
                op,
                HostValues::from([(
                    "target".into(),
                    Value::Handle(RuntimeHandle::Object(target)),
                )]),
            )
        };
        assert!(send(HostOperation::EffectStop, bb).is_err());
        send(HostOperation::EffectStop, aa).unwrap();
        host.pump(run.session_mut()).unwrap();
        let stopped = frames(&host, owner);
        assert_eq!(stopped.len(), 2);
        assert_eq!(stopped.iter().filter(|f| f.particles.is_empty()).count(), 1);
        let other = stopped.iter().find(|f| !f.particles.is_empty()).unwrap();
        assert!(middle.contains(other));
        host.effect_host
            .command(
                &scope,
                &call,
                HostOperation::EffectRestart,
                HostValues::from([("target".into(), Value::Handle(RuntimeHandle::Object(aa)))]),
            )
            .unwrap();
        host.pump(run.session_mut()).unwrap();
        let restarted = frames(&host, owner);
        assert!(restarted.iter().all(|f| f.particles.len() == 1));
        assert_eq!(
            restarted
                .iter()
                .filter(|f| f.particles[0].color == [1.; 4])
                .count(),
            1
        );
        let control = |op| {
            (
                op,
                HostValues::from([("target".into(), Value::Handle(RuntimeHandle::Object(aa)))]),
            )
        };
        let (op, args) = control(HostOperation::EffectPause);
        host.effect_host.command(&scope, &call, op, args).unwrap();
        host.pump(run.session_mut()).unwrap();
        let frozen = host.effect_host.sample_frame(a.owner).unwrap();
        host.scene_host.advance(run.session(), 0.05).unwrap();
        host.effect_host.advance(run.session_mut(), 0.05).unwrap();
        assert_eq!(host.effect_host.sample_frame(a.owner).unwrap(), frozen);
        let held = frames(&host, owner);
        assert!(
            held.iter()
                .any(|frame| frame.particles[0].output.time_seconds == 0.)
        );
        let (op, args) = control(HostOperation::EffectPlay);
        host.effect_host.command(&scope, &call, op, args).unwrap();
        host.pump(run.session_mut()).unwrap();
        host.scene_host.advance(run.session(), 0.05).unwrap();
        host.effect_host.advance(run.session_mut(), 0.05).unwrap();
        assert!(
            (host.effect_host.sample_frame(a.owner).unwrap().particles[0]
                .output
                .time_seconds
                - 0.05)
                .abs()
                < 1e-7
        );
        run.session_mut().close_owner(owner, &mut host).unwrap();
        assert!(host.effect_host.owners.is_empty());
    }
}
