//! Real Scene model, object registry, immutable plan and VM proof; no scalar Host substitute.
//! The small offline snapshot bypasses Project IO/provenance loading, which Root's
//! integration gates cover. All phase writes/sampling use the production driver.
use super::*;
use cell_3d::projection::ResourceVersion;
use cell_player::runtime_scene_host::test_support::SceneHostFault;
use cell_player::scene::runtime_overrides::RuntimeAnimatorSeekError;
use cell_runtime::LibraryObjectContext;

use blueprint_editor::function_library::*;
use blueprint_editor::{BindingId, PortId};
use cell_3d::{
    animation::{
        AnimationAsset, AnimationChannel, AnimationClip, Interpolation, NodeAnimationTrack,
    },
    projection::{PrimitiveKey, SceneProjectionResources, Versioned, project_static_scene},
};
use cell_id::IdGenerator;
use std::time::Duration;
fn id(s: &str) -> LocalId {
    LocalId::new(s).unwrap()
}
fn tiny_model() -> (ModelAsset, Vec<u8>) {
    let mut bytes: Vec<_> = [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    bytes.extend([0_u32, 1, 2].into_iter().flat_map(u32::to_le_bytes));
    let positions = TypedStream {
        format: ElementFormat::F32x3,
        count: 3,
        stride: 12,
        chunks: vec![BlobSpan {
            role: "geometry".into(),
            offset: 0,
            len: 36,
        }],
    };
    let indices = TypedStream {
        format: ElementFormat::U32,
        count: 3,
        stride: 4,
        chunks: vec![BlobSpan {
            role: "geometry".into(),
            offset: 36,
            len: 12,
        }],
    };
    let model = ModelAsset {
        coordinates: CoordinateSystem::RightHandedYUpMeters,
        blocks: vec![DataBlock {
            role: "geometry".into(),
            blob: db::BlobId::for_bytes(&bytes),
            len: bytes.len() as u64,
        }],
        nodes: vec![
            ModelNode {
                id: id("basis"),
                name: "Import root scale".into(),
                parent: None,
                transform: Transform {
                    scale: [0.03; 3],
                    ..Default::default()
                },
                mesh: None,
            },
            ModelNode {
                id: id("plug"),
                name: "Animated attachment".into(),
                parent: Some(id("basis")),
                transform: Transform {
                    translation: [2., 0., 0.],
                    ..Default::default()
                },
                mesh: Some(id("mesh")),
            },
        ],
        meshes: vec![ModelMesh {
            id: id("mesh"),
            primitives: vec![MeshPrimitive {
                id: id("triangle"),
                positions,
                indices,
                normals: None,
                tangents: None,
                texcoords: vec![],
                colors: None,
                joints: None,
                weights: None,
                material_slot: None,
                bounds: Bounds {
                    min: [0.; 3],
                    max: [1., 1., 0.],
                },
            }],
        }],
        material_slots: vec![],
        lighting: None,
        skinning: None,
        thumbnail_view: Default::default(),
    };
    model.validate().unwrap();
    AssetDocument::new(AssetData::Model(model.clone()))
        .validate_blob("geometry", &bytes)
        .unwrap();
    (model, bytes)
}

fn animator_source_fixture(
    project: db::ProjectId,
    asset: db::AssetId,
    definition: blueprint_editor::DefinitionId,
    slot: blueprint_editor::BehaviorSlotId,
) -> (
    scene_editor::SceneResourceSnapshot,
    SceneComponentId,
    SceneComponentId,
) {
    let mut ids = SystemIdGenerator;
    let mut scene = SceneDocument::new("Animator binding proof");
    scene.attachment = Some(blueprint_editor::BehaviorAttachment {
        slot_id: slot,
        source: blueprint_editor::BehaviorSource::Inline {
            definition: Box::new(blueprint_editor::BlueprintDefinition::new(definition)),
        },
        slot: Default::default(),
    });
    let model_version = ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    };
    let clip_version = ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    };
    let (model, geometry) = tiny_model();
    let mut resources = SceneProjectionResources::default();
    let blocks = BTreeMap::from([(model.blocks[0].blob, Arc::from(geometry))]);
    resources.models.insert(
        model_version.asset,
        Arc::new(Versioned {
            version: model_version,
            document: model,
        }),
    );
    let mut animators = Vec::new();
    for name in ["First", "Second"] {
        let entity = scene.create_entity(&mut ids, None, name).unwrap();
        scene
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::MeshRenderer {
                    model: model_version.asset,
                    material_bindings: vec![],
                    cast_shadows: false,
                    receive_shadows: false,
                },
            )
            .unwrap();
        animators.push(
            scene
                .add_component(
                    &mut ids,
                    entity,
                    SceneComponentKind::Animator {
                        controller: None,
                        clips: vec![clip_version.asset],
                        autoplay: true,
                        speed: 1.,
                    },
                )
                .unwrap(),
        );
    }
    let clip = AnimationClip {
        name: "Move".into(),
        duration: 2.,
        tracks: vec![NodeAnimationTrack {
            node: id("plug"),
            translation: Some(AnimationChannel {
                interpolation: Interpolation::Linear,
                components: 3,
                times: vec![0., 2.],
                values: vec![2., 0., 0., 4., 0., 0.],
                in_tangents: None,
                out_tangents: None,
            }),
            rotation: None,
            scale: None,
        }],
    };
    clip.validate().unwrap();
    scene.validate().unwrap();
    let projection =
        project_static_scene(&scene, &resources, Default::default(), &|| false).unwrap();
    let mut result = scene_editor::SceneResourceSnapshot {
        project_revision: cell_project::ProjectRevision::new(1),
        author_revision: 0,
        author_dirty: true,
        provenance: None,
        stats: Default::default(),
        runtime: std::sync::Arc::new(editor_resources::scene::SceneRuntimeSnapshot {
            project,
            scene_asset: asset,
            scene,
            resources,
            effects: Default::default(),
            effect_models: Default::default(),
            materials: Default::default(),
            textures: Default::default(),
            animations: BTreeMap::from([(clip_version, Arc::new(AnimationAsset { clip }))]),
            gaussians: Default::default(),
            audios: Default::default(),
            blocks,
            current_versions: BTreeMap::from([
                (model_version.asset, model_version),
                (clip_version.asset, clip_version),
            ]),
            projection,
            demand: cell_3d::display::ResourceDemand::FULL,
            prepared: Default::default(),
            residency_generation: 0,
            readiness: Default::default(),
            root_kind: editor_resources::scene::SceneRootKind::Scene,
            source_identity: None,
            effect_version_aliases: Default::default(),
        }),
    };
    let mut primitives = BTreeMap::new();
    for model in result.resources.models.values() {
        for primitive in model
            .document
            .meshes
            .iter()
            .flat_map(|mesh| &mesh.primitives)
        {
            let decoded = model
                .document
                .decode_verified_primitive(&primitive.id, 1024 * 1024, |block| {
                    result.blocks.get(&block.blob).map(AsRef::as_ref)
                })
                .unwrap();
            primitives.insert(
                PrimitiveKey {
                    model: model.version,
                    primitive: primitive.id.clone(),
                },
                Arc::new(decoded),
            );
        }
    }
    result.prepared =
        editor_resources::PreparedResources::from_verified(primitives, Default::default());
    (result, animators[1], animators[0])
}
struct ProbeHost {
    scene: cell_player::runtime_scene_host::RuntimeSceneHost,
    allowed: Vec<Arc<CompiledLibraryCall>>,
    value: Option<f64>,
    errors: Vec<LibraryCallError>,
    calls: usize,
}
impl HostDispatcher for ProbeHost {
    fn prepare_owner(
        &mut self,
        owner: OwnerHandle,
        kind: OwnerKind,
        parent: Option<OwnerHandle>,
    ) -> std::result::Result<(), String> {
        HostDispatcher::prepare_owner(&mut self.scene, owner, kind, parent)
    }
    fn mount_owner(&mut self, owner: OwnerHandle) -> std::result::Result<(), String> {
        HostDispatcher::mount_owner(&mut self.scene, owner)
    }
    fn debug_step_enter(&mut self, scope: &InvocationScope) -> std::result::Result<(), String> {
        HostDispatcher::debug_step_enter(&mut self.scene, scope)
    }
    fn debug_step_leave(&mut self, scope: &InvocationScope) {
        HostDispatcher::debug_step_leave(&mut self.scene, scope)
    }
    fn authorize_library_call(
        &self,
        _: &InvocationScope,
        binding: &CompiledLibraryCall,
    ) -> std::result::Result<(), LibraryCallError> {
        if self.allowed.iter().any(|call| call.as_ref() == binding) {
            Ok(())
        } else {
            Err(LibraryCallError::new(
                LibraryCallErrorKind::Permission,
                "test.exact",
                "unknown test call",
            ))
        }
    }
    fn library_bound_function(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        args: NamedValues,
        context: &LibraryObjectContext<'_>,
        _: cell_runtime::LibraryHostPolicy,
    ) -> std::result::Result<NamedValues, LibraryCallError> {
        self.calls += 1;
        assert_eq!(context.scope(), *scope);
        assert_eq!(context.call(), call);
        assert_eq!(context.binding(), binding);
        let result = if binding.is_write() {
            let Value::Float(value) = args.values().next().unwrap() else {
                panic!()
            };
            self.scene
                .library_animator_set_seconds(context, self.value.unwrap_or(*value))
                .map(|()| NamedValues::new())
        } else {
            self.scene
                .library_animator_get_seconds(context)
                .map(|seconds| {
                    BTreeMap::from([(
                        *binding.outputs().keys().next().unwrap(),
                        Value::Float(seconds),
                    )])
                })
        };
        if let Err(error) = &result {
            self.errors.push(error.clone());
        }
        result
    }
}
struct Fixture {
    session: RunSession,
    host: ProbeHost,
    instance: InstanceHandle,
    target: ProjectedComponentId,
    other: ProjectedComponentId,
    read: EntryKey,
    write: EntryKey,
    result: PortId,
}
fn fixture() -> Fixture {
    fixture_with_clip(true)
}
fn fixture_with_clip(with_clip: bool) -> Fixture {
    let mut ids = SystemIdGenerator;
    let project: db::ProjectId = ids.generate();
    let asset: db::AssetId = ids.generate();
    let definition = ids.generate();
    let slot = ids.generate();
    let (mut source, target, other) = animator_source_fixture(project, asset, definition, slot);
    if !with_clip {
        let SceneComponentKind::Animator { clips, .. } =
            &mut source.scene.components.get_mut(&target).unwrap().kind
        else {
            panic!()
        };
        clips.clear();
        source.projection = project_static_scene(
            &source.scene,
            &source.resources,
            Default::default(),
            &|| false,
        )
        .unwrap();
    }
    let bytes = scene_editor::SceneProjectAdapter::new()
        .encode(&source.scene)
        .unwrap();
    let fingerprint = db::BlobId::for_bytes(&bytes);
    let key = FrozenAssetKey {
        asset,
        pinned: None,
    };
    let frozen_asset = FrozenRunAsset {
        key,
        path: db::AssetPath::new("Bound.scene").unwrap(),
        kind: db::AssetKind::Scene,
        domain: "cell.scene".into(),
        saved_revision: None,
        author_revision: Some(0),
        dirty: true,
        bytes: Arc::new(bytes),
        fingerprint,
        references: vec![],
        blobs: Default::default(),
    };
    let frozen = Arc::new(crate::run_input::FrozenRunInput {
        project,
        project_revision: cell_project::ProjectRevision::new(1),
        root: key,
        policy: crate::run_input::RunReadPolicy::ConfirmedAuthor,
        assets: BTreeMap::from([(key, frozen_asset.clone())]),
        fingerprint,
        floating: BTreeMap::from([(asset, key)]),
        payload_bytes_limit: 128 * 1024 * 1024,
        author_cursor: None,
    });
    let endpoint = frozen_reference(&frozen, asset, None).unwrap();
    let definition_source = DefinitionSourceKey {
        resource: endpoint,
        definition,
    };
    let owner_source = SourceOwner {
        project: project.into_raw(),
        resource: asset.into_raw(),
        definition,
    };
    let binding: BindingId = ids.generate();
    let field = |key: &str| CallablePortSpec {
        key: key.into(),
        name: key.into(),
        value_type: ScalarType::Number,
        default: None,
        constraints: ScalarConstraints::None,
    };
    let spec = |id: &str, effect: CallableEffect| CallableSpec {
        id: id.into(),
        version: "1.0.0".into(),
        name: "same name".into(),
        category: "test".into(),
        description: String::new(),
        effect,
        call_kind: CallableKind::Function,
        determinism: CallableDeterminism::Unspecified,
        query_epoch: if effect == CallableEffect::Query {
            QueryEpoch::HostEpoch
        } else {
            QueryEpoch::None
        },
        state_model: CallableStateModel::Invocation,
        host_context: Some(HostContextSpec::BoundObject {
            object_kind: HostContextObjectKind::Animator,
        }),
        inputs: if effect == CallableEffect::Write {
            vec![field("value")]
        } else {
            vec![]
        },
        outputs: if effect == CallableEffect::Query {
            vec![field("value")]
        } else {
            vec![]
        },
        parameters: vec![],
        capabilities: vec![
            if effect == CallableEffect::Query {
                "animator.get_phase"
            } else {
                "animator.seek"
            }
            .into(),
        ],
        errors: vec![],
    };
    let library = LibrarySpec {
        schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
        schema_version: 1,
        id: "test.bound_animator".into(),
        namespace: ids.next_raw(),
        version: "1.0.0".into(),
        name: "Bound UI".into(),
        description: String::new(),
        types: vec![],
        functions: vec![
            spec("read", CallableEffect::Query),
            spec("write", CallableEffect::Write),
        ],
    };
    let call = |id: &str| {
        let digest = cell_blueprint_function::contract_digest(&library, id).unwrap();
        let reference = ExactCallableRef {
            identity: CallableIdentity {
                library: library.identity(),
                function_id: id.into(),
                contract_version: "1.0.0".into(),
                contract_digest: digest.clone(),
            },
            implementation: ImplementationRef::Builtin {
                implementation_release: "bound-runtime-test-1".into(),
                targets: vec![LibraryTarget::Native, LibraryTarget::Web],
            },
        };
        Arc::new(
            CompiledLibraryCall::new_bound(
                reference,
                &library,
                &digest,
                Default::default(),
                binding,
            )
            .unwrap(),
        )
    };
    let read = call("read");
    let write = call("write");
    let mut program = CompiledProgram::new_with_source(owner_source, definition_source).unwrap();
    program.required_bindings.insert(
        binding,
        CompiledBindingRequirement::Local {
            object_kind: ObjectKind::Animator,
        },
    );
    program.required_library_calls = vec![read.clone(), write.clone()];
    let graph_id = ids.generate();
    let result: PortId = ids.generate();
    let query = EntryKey::Task(ids.generate());
    let effect = EntryKey::Task(ids.generate());
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin_read", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "read",
        NodeKind::LibraryFunction { call: read.clone() },
    ));
    graph.add_node(Node::new(
        "return_read",
        NodeKind::Return {
            outputs: BTreeMap::from([(result.to_string(), ValueType::Float)]),
        },
    ));
    graph
        .connect_execution("begin_read", "then", "return_read")
        .unwrap();
    graph
        .connect(
            "read",
            &read.outputs().keys().next().unwrap().to_string(),
            "return_read",
            &result.to_string(),
        )
        .unwrap();
    graph.add_node(Node::new("begin_write", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "write",
        NodeKind::LibraryFunction {
            call: write.clone(),
        },
    ));
    graph.add_node(Node::new(
        "input",
        NodeKind::Const {
            value: Value::Float(0.5),
        },
    ));
    graph.add_node(Node::new(
        "return_write",
        NodeKind::Return {
            outputs: Default::default(),
        },
    ));
    graph
        .connect_execution("begin_write", "then", "write")
        .unwrap();
    graph
        .connect_execution("write", "then", "return_write")
        .unwrap();
    graph
        .connect(
            "input",
            "out",
            "write",
            &write.inputs().keys().next().unwrap().to_string(),
        )
        .unwrap();
    for node in ["read", "write"] {
        program.sources.nodes.insert(
            (graph_id, node.into()),
            SourceLocation {
                owner: owner_source,
                graph: graph_id,
                node: Some(ids.generate()),
                pin: None,
                port: None,
            },
        );
    }
    program.graphs.insert(graph_id, Arc::new(graph));
    program.entries.insert(
        query,
        CompiledEntry {
            graph: graph_id,
            node: "begin_read".into(),
            inputs: vec![],
            outputs: vec![EntryPort {
                id: result,
                name: "result".into(),
                ty: ValueType::Float,
            }],
        },
    );
    program.entries.insert(
        effect,
        CompiledEntry {
            graph: graph_id,
            node: "begin_write".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );

    let program = Arc::new(program);
    let site = BindingOwner {
        project: project.into_raw(),
        asset: asset.into_raw(),
        slot,
    };
    let source_target = OwnerLocalSource {
        owner: site,
        kind: ObjectKind::Animator,
        object: target.into_raw(),
    };
    let plan = InstanceBindingPlan {
        binding_owner: site,
        endpoint_source: endpoint,
        definition_source,
        bindings: BTreeMap::from([(binding, ResolvedBinding::Local(source_target))]),
        initial_values: Default::default(),
        variable_bindings: Default::default(),
        imports: Default::default(),
    };
    let prepared = Arc::new(crate::frozen_scene_input::PreparedSceneRuntimeInput {
        key,
        source: Arc::new(source),
        versions: Default::default(),
    });
    let input = Arc::new(PreparedRunInput {
        compiled: cell_publish::compile::CompiledRunInput {
            frozen,
            entry: crate::run_compile::RunEntryKind::Scene,
            programs: BTreeMap::from([(key, program.clone())]),
            binding_plans: BTreeMap::from([(key, plan.clone())]),
            library_catalog: Arc::new(vec![]),
            resources: vec![endpoint],
            compiler_fingerprint: fingerprint,
        },
        function_libraries: Arc::default(),
        sync_functions: Default::default(),
        scenes: BTreeMap::from([(key, prepared.clone())]),
        trial_graph: None,
    });
    // This offline fixture exercises the shared Host and real VM directly;
    // formal author provenance rejection remains covered by Root integration tests.
    let mut shared_input = crate::player_input::prepare_metadata(&input).unwrap();
    let mut runtime = prepared.source.runtime.as_ref().clone();
    runtime.source_identity = Some(editor_resources::scene::SceneSourceIdentity {
        root: None,
        content_hash: fingerprint,
        source_stamp: fingerprint,
    });
    let prepared = Arc::new(cell_player::prepared::PreparedSceneRuntimeInput {
        key,
        source: Arc::new(runtime),
        versions: prepared.versions.clone(),
    });
    shared_input.scenes.insert(key, prepared.clone());
    let frozen_asset = shared_input.frozen.assets[&key].clone();
    let mut host = ProbeHost {
        scene: cell_player::runtime_scene_host::RuntimeSceneHost::new(Arc::new(shared_input)),
        allowed: vec![read, write],
        value: None,
        errors: vec![],
        calls: 0,
    };
    // This layer exercises the actual sampled driver and Host installation. The
    // authorized Project/frozen-reader source loader is tested by Root separately.
    host.scene
        .supply_snapshot(prepared.as_ref().clone())
        .unwrap();
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session.freeze_resources(vec![endpoint]).unwrap();
    let owner = session.create_owner(OwnerKind::Scene, None).unwrap();
    session.prepare_owner(owner, &mut host).unwrap();
    let sources =
        ApplicationHost::prepare_binding_asset(&mut host.scene, owner, &frozen_asset, site)
            .unwrap();
    let objects = sources
        .into_iter()
        .map(|source| {
            (
                source,
                session.register_binding_object(owner, source).unwrap(),
            )
        })
        .collect::<Vec<_>>();
    ApplicationHost::bind_binding_objects(&mut host.scene, owner, &objects).unwrap();
    let instance = session
        .register_instance_plan(owner, program, plan, &host)
        .unwrap();
    ApplicationHost::bind_instance(&mut host.scene, owner, Some(instance)).unwrap();
    session.mount_owner(owner, &mut host).unwrap();
    Fixture {
        session,
        host,
        instance,
        target: ProjectedComponentId::Author(target),
        other: ProjectedComponentId::Author(other),
        read: query,
        write: effect,
        result,
    }
}
impl Fixture {
    fn run(&mut self, key: EntryKey) {
        self.session
            .start(self.instance, key, Default::default())
            .unwrap();
        self.drain();
    }
    fn drain(&mut self) {
        for _ in 0..64 {
            self.session.tick(Duration::ZERO, &mut self.host).unwrap();
            if self.session.observe().tasks == 0 {
                return;
            }
        }
        panic!("real Scene library VM did not terminate");
    }
    fn seconds(&self, id: ProjectedComponentId) -> f64 {
        self.host
            .scene
            .test_state(self.instance.owner)
            .unwrap()
            .animator(id)
            .unwrap()
            .sample()
            .seconds
    }
}
#[test]
fn real_vm_bound_animator_reads_advances_and_seeks_only_exact_second_target() {
    let mut f = fixture();
    f.run(f.read);
    assert_eq!(
        f.session.take_completed()[0].values[&f.result],
        Value::Float(0.)
    );
    assert!(f.host.scene.advance(&f.session, 0.25).unwrap());
    assert_eq!(f.seconds(f.target), 0.25);
    assert_eq!(f.seconds(f.other), 0.25);
    f.run(f.write);
    assert_eq!(f.seconds(f.target), 0.5);
    assert_eq!(f.seconds(f.other), 0.25);
    f.run(f.read);
    assert_eq!(
        f.session.take_completed().last().unwrap().values[&f.result],
        Value::Float(0.5)
    );
    assert_eq!(f.host.calls, 3);
    assert!(f.host.errors.is_empty());
    assert!(f.session.observe().diagnostics.is_empty());
}
#[test]
fn real_vm_bound_animator_rejects_bad_seconds_without_phase_or_epoch_changes() {
    for value in [-1., 2.01, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut f = fixture();
        f.host.scene.advance(&f.session, 0.25).unwrap();
        let before = f
            .host
            .scene
            .test_state(f.instance.owner)
            .unwrap()
            .sample_epoch();
        f.host.value = Some(value);
        f.run(f.write);
        assert_eq!(
            f.host.errors.last().unwrap().kind,
            LibraryCallErrorKind::Input
        );
        assert_eq!(
            f.host.errors.last().unwrap().field.as_deref(),
            Some("seconds")
        );
        assert_eq!(f.seconds(f.target), 0.25);
        assert_eq!(f.seconds(f.other), 0.25);
        assert_eq!(
            f.host
                .scene
                .test_state(f.instance.owner)
                .unwrap()
                .sample_epoch(),
            before
        );
    }
    for value in [0., 2.] {
        let mut f = fixture();
        f.host.value = Some(value);
        f.run(f.write);
        assert!(f.host.errors.is_empty());
        assert_eq!(f.seconds(f.target), value);
    }
}
#[test]
fn real_vm_bound_animator_rechecks_record_kind_source_model_owner_and_object_generation() {
    for mode in 0..9 {
        let mut f = fixture();
        let owner = f.instance.owner;
        let fault = match mode {
            0 => Some(SceneHostFault::InstanceGeneration),
            1 => Some(SceneHostFault::SourceResource(SystemIdGenerator.next_raw())),
            2 => Some(SceneHostFault::ModelOwnerGeneration),
            3 => Some(SceneHostFault::OwnerKind(OwnerKind::Prefab)),
            4 => Some(SceneHostFault::ObjectGenerations),
            5 => Some(SceneHostFault::Unmounted),
            6 => {
                HostDispatcher::retire_owner(&mut f.host.scene, owner);
                None
            }
            7 => Some(SceneHostFault::ObjectTarget {
                from: Target::Animator(f.target),
                to: Target::Animator(f.other),
            }),
            _ => Some(SceneHostFault::StateSourceStamp),
        };
        if let Some(fault) = fault {
            f.host.scene.test_inject(owner, fault).unwrap();
        }
        f.run(f.write);
        assert_eq!(f.host.errors.len(), 1, "mode {mode}");
        assert_eq!(
            f.host.errors[0].kind,
            if mode == 5 {
                LibraryCallErrorKind::Unavailable
            } else {
                LibraryCallErrorKind::Permission
            },
            "mode {mode}"
        );
        if mode != 6 {
            assert_eq!(f.seconds(f.target), 0.);
            assert_eq!(f.seconds(f.other), 0.);
        }
    }
}
#[test]
fn real_vm_bound_animator_paused_closing_and_actual_debug_scope_are_distinct() {
    let mut paused = fixture();
    paused.host.scene.synchronize_gate(RunState::Paused);
    paused.run(paused.write);
    assert_eq!(
        paused.host.errors.last().unwrap().code,
        "cell.library.animator.paused"
    );
    assert_eq!(paused.seconds(paused.target), 0.);
    let mut closed = fixture();
    closed.host.scene.synchronize_gate(RunState::Stopped);
    closed.run(closed.write);
    assert_eq!(
        closed.host.errors.last().unwrap().code,
        "cell.library.animator.closing"
    );
    let mut f = fixture();
    let task = f
        .session
        .start(f.instance, f.write, Default::default())
        .unwrap();
    let target = f
        .session
        .debug_targets(16)
        .unwrap()
        .into_iter()
        .find(|target| target.scope.task == task)
        .unwrap();
    let mut lease = f.session.debug_pause(target.task, 0).unwrap();
    f.host.scene.synchronize_gate(RunState::Paused);
    assert!(!f.host.scene.advance(&f.session, 0.5).unwrap());
    assert_eq!(f.seconds(f.target), 0.);
    let mut completed = false;
    for _ in 0..64 {
        let report = if lease.core_pause_generation.is_some() {
            f.session
                .debug_control(&lease, DebugCommand::StepInto, &mut f.host)
        } else {
            f.session.debug_advance(&lease, &mut f.host)
        }
        .unwrap();
        if matches!(report.state, cell_runtime::DebugTargetState::Completed) {
            completed = true;
            break;
        }
        lease = report.lease.expect("real nonterminal debug lease");
    }
    assert!(completed);
    assert_eq!(f.host.calls, 1);
    assert!(f.host.errors.is_empty());
    assert_eq!(f.seconds(f.target), 0.5);
    assert_eq!(f.seconds(f.other), 0.);
    assert!(f.host.scene.test_debug_scope().is_none());
}
#[test]
fn typed_scene_errors_classify_budget_without_parsing_display_or_echoing_values() {
    assert_eq!(
        cell_player::runtime_scene_host::test_support::seek_error_for_test(
            RuntimeAnimatorSeekError::Asset(cell_3d::asset::AssetError::Budget)
        )
        .kind,
        LibraryCallErrorKind::Budget
    );
    assert_eq!(
        cell_player::runtime_scene_host::test_support::seek_error_for_test(
            RuntimeAnimatorSeekError::SampleEpoch
        )
        .kind,
        LibraryCallErrorKind::Budget
    );
    let error = cell_player::runtime_scene_host::test_support::seek_error_for_test(
        RuntimeAnimatorSeekError::Sampling("PRIVATE cell.library.animator.budget".into()),
    );
    assert_eq!(error.kind, LibraryCallErrorKind::Protocol);
    assert!(!error.message.contains("PRIVATE"));
}

#[test]
fn real_vm_bound_animator_without_selected_clip_is_unavailable() {
    let mut f = fixture_with_clip(false);
    f.run(f.read);
    assert_eq!(f.host.errors.len(), 1);
    assert_eq!(f.host.errors[0].kind, LibraryCallErrorKind::Unavailable);
    assert_eq!(f.seconds(f.other), 0.);
}
#[test]
fn typed_candidate_budget_rejection_keeps_real_animator_model_and_projection() {
    let mut f = fixture();
    let owner = f.instance.owner;
    let before = f
        .host
        .scene
        .test_state(owner)
        .unwrap()
        .animator(f.target)
        .unwrap()
        .sample();
    let epoch = f.host.scene.test_state(owner).unwrap().sample_epoch();
    let projection = f.host.scene.test_state(owner).unwrap().projection().clone();
    let result = f
        .host
        .scene
        .test_animator_seek_then_reject(owner, f.target, 0.5);
    assert_eq!(result.unwrap_err().kind, LibraryCallErrorKind::Budget);
    assert_eq!(
        f.host
            .scene
            .test_state(owner)
            .unwrap()
            .animator(f.target)
            .unwrap()
            .sample(),
        before
    );
    assert_eq!(
        f.host.scene.test_state(owner).unwrap().sample_epoch(),
        epoch
    );
    assert_eq!(
        f.host.scene.test_state(owner).unwrap().projection(),
        &projection
    );
}
