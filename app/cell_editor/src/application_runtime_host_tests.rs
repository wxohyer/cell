//! Formal frozen Composite/VM integration. Author values live only in ProjectSession.
use crate::{
    application_run::ApplicationRun,
    application_runtime_host::ApplicationRuntimeHost,
    frozen_scene_input::prepare_scene,
    run_compile::{PreparedRunInput, prepare_run},
    run_input::*,
    runtime_ui_host::RuntimeUiHost,
};
use blueprint::HostOperation as H;
use blueprint_editor::*;
use cell_3d::{animation::*, asset::*, document::*};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_storage::{MemoryStorage, OperationContext, Storage, StorageScheme, VirtualPath};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;
struct Port<'a> {
    session: &'a Session,
    principal: &'a PrincipalContext,
    manifest: db::ProjectManifest,
}
impl ProjectSessionQueryPort for Port<'_> {
    fn manifest(&self) -> &db::ProjectManifest {
        &self.manifest
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        Ok(self.session.state().catalog.clone())
    }
    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        Ok(self.session.history_state())
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        Ok(project_explorer_snapshot_from_resource_state(
            &self.manifest,
            self.session.state(),
            self.session.revision(),
            false,
        ))
    }
    fn authorize_asset_views(
        &self,
        project: db::ProjectId,
        assets: &[db::AssetId],
        revision: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        self.session
            .authorize_asset_views(self.principal, project, assets, revision)
    }
    fn read_resource_blob(
        &self,
        request: ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        Box::pin(async move {
            self.session
                .read_resource_blob(self.principal, &request, &context)
                .await
        })
    }
}
pub(super) fn graph(
    def: &mut BlueprintDefinition,
    ids: &mut SequenceIdGenerator,
    name: &str,
) -> GraphId {
    let id = ids.generate();
    def.graphs.push(GraphDefinition {
        id,
        name: name.into(),
        data: Default::default(),
    });
    id
}
pub(super) fn node(
    def: &mut BlueprintDefinition,
    ids: &mut SequenceIdGenerator,
    g: GraphId,
    kind: NodeTemplate,
    property: NodeProperty,
) -> NodeId {
    let id = ids.generate();
    def.graphs
        .iter_mut()
        .find(|x| x.id == g)
        .unwrap()
        .data
        .nodes
        .push(NodeData::new(id, kind, [0., 0.]));
    if kind.has_dynamic_signature() {
        author_signature::configure_node(
            def,
            g,
            id,
            property,
            &blueprint::builtin_operation_specs(),
        )
        .unwrap_or_else(|error| panic!("configure {kind:?}: {error:?}"));
    } else {
        def.graphs
            .iter_mut()
            .find(|graph| graph.id == g)
            .unwrap()
            .data
            .nodes
            .iter_mut()
            .find(|node| node.id == id)
            .unwrap()
            .property = property;
    }
    id
}
pub(super) fn edge(
    def: &mut BlueprintDefinition,
    g: GraphId,
    from: NodeId,
    out: &str,
    to: NodeId,
    input: &str,
) {
    let data = def.graphs.iter_mut().find(|x| x.id == g).unwrap();
    let pin = |id, key: &str| {
        let n = data.data.nodes.iter().find(|n| n.id == id).unwrap();
        let key = if key == "out" && n.pin_count() == 1 && n.pin(0).unwrap().id.as_ref() == "value"
        {
            "value"
        } else {
            key
        };
        (0..n.pin_count())
            .find(|i| n.pin(*i).unwrap().id.as_ref() == key)
            .map(|i| n.pins[i])
            .unwrap_or_else(|| panic!("missing pin {key} in {:?}", n.template))
    };
    data.data.connections.push(ConnectionData {
        from_node: from,
        from_pin: pin(from, out),
        to_node: to,
        to_pin: pin(to, input),
    });
}
pub(super) fn bind(
    def: &mut BlueprintDefinition,
    ids: &mut SequenceIdGenerator,
    name: &str,
    kind: BindingKind,
) -> BindingId {
    let id = ids.generate();
    def.bindings.push(BindingDeclaration {
        id,
        name: name.into(),
        kind,
    });
    id
}
pub(super) fn handler(
    def: &mut BlueprintDefinition,
    ids: &mut SequenceIdGenerator,
    event_name: &str,
    target: Option<BindingId>,
) -> (GraphId, NodeId) {
    let g = graph(def, ids, event_name);
    let event = ids.generate();
    def.events.push(EventDeclaration {
        id: event,
        name: event_name.into(),
        parameters: vec![],
    });
    let entry = node(def, ids, g, NodeTemplate::BeginPlay, NodeProperty::None);
    def.handlers.push(EventHandlerDeclaration {
        id: ids.generate(),
        event,
        graph: g,
        entry,
        target,
        host_event: event_name.into(),
    });
    (g, entry)
}
pub(super) fn host_node(
    def: &mut BlueprintDefinition,
    ids: &mut SequenceIdGenerator,
    g: GraphId,
    operation: H,
) -> NodeId {
    let kind = match operation.kind() {
        blueprint::HostOperationKind::Query => NodeTemplate::HostQuery,
        blueprint::HostOperationKind::Command => NodeTemplate::HostCommand,
        blueprint::HostOperationKind::Task => NodeTemplate::HostTask,
    };
    node(
        def,
        ids,
        g,
        kind,
        NodeProperty::HostCall(HostCallProperty {
            operation: Some(operation),
            version: 1,
        }),
    )
}
fn log_handler(
    def: &mut BlueprintDefinition,
    ids: &mut SequenceIdGenerator,
    name: &str,
    text: &str,
) {
    let (g, entry) = handler(def, ids, name, None);
    let log = host_node(def, ids, g, H::RuntimeLog);
    let text = node(
        def,
        ids,
        g,
        NodeTemplate::String,
        NodeProperty::Text(text.into()),
    );
    edge(def, g, entry, "then", log, "exec");
    edge(def, g, text, "out", log, "value");
}
struct Engine {
    doc: PrefabDocument,
    exports: BTreeMap<String, ExportId>,
}
fn engine(
    ids: &mut SequenceIdGenerator,
    asset: db::AssetId,
    model: db::AssetId,
    clip: db::AssetId,
) -> Engine {
    let mut doc = PrefabDocument::new(asset, "Engine")
        .migrate_behavior()
        .unwrap()
        .unwrap();
    let root = doc.root;
    doc.scene
        .add_component(
            ids,
            root,
            SceneComponentKind::MeshRenderer {
                model,
                materials: vec![],
                material_bindings: vec![],
                cast_shadows: true,
                receive_shadows: true,
            },
        )
        .unwrap();
    let animator = doc
        .scene
        .add_component(
            ids,
            root,
            SceneComponentKind::Animator {
                controller: None,
                clips: vec![clip],
                autoplay: false,
                speed: 1.,
            },
        )
        .unwrap();
    let mut def = BlueprintDefinition::new(ids.generate());
    let binding = bind(&mut def, ids, "Animator", BindingKind::LocalTarget);
    let mut exports = BTreeMap::new();
    for (name, op, arg) in [
        ("Play", H::AnimatorPlay, None),
        ("Pause", H::AnimatorPause, None),
        ("Seek", H::AnimatorSeek, Some("time")),
        ("Speed", H::AnimatorSetSpeed, Some("value")),
        ("Phase", H::AnimatorGetPhase, None),
    ] {
        let g = graph(&mut def, ids, name);
        let export = ids.generate();
        let output = if name == "Phase" {
            vec![PortDeclaration {
                id: ids.generate(),
                name: "phase".into(),
                data_type: PinType::Number,
            }]
        } else {
            vec![]
        };
        let input = arg
            .map(|_| PortDeclaration {
                id: ids.generate(),
                name: "value".into(),
                data_type: PinType::Number,
            })
            .into_iter()
            .collect::<Vec<_>>();
        def.interfaces.push(InterfaceDeclaration {
            id: export,
            name: name.into(),
            kind: if name == "Phase" {
                InterfaceKind::Function
            } else {
                InterfaceKind::Command
            },
            inputs: input.clone(),
            outputs: output.clone(),
            graph: Some(g),
            variable: None,
            event: None,
        });
        let entry = node(
            &mut def,
            ids,
            g,
            NodeTemplate::BeginPlay,
            NodeProperty::None,
        );
        let host = host_node(&mut def, ids, g, op);
        let target = node(
            &mut def,
            ids,
            g,
            NodeTemplate::GetBinding,
            NodeProperty::Binding(Some(binding)),
        );
        edge(&mut def, g, target, "out", host, "target");
        let ret = node(
            &mut def,
            ids,
            g,
            NodeTemplate::Return,
            NodeProperty::Export(Some(export)),
        );
        if op.kind() == blueprint::HostOperationKind::Query {
            edge(&mut def, g, entry, "then", ret, "exec");
            edge(&mut def, g, host, "phase", ret, &output[0].id.to_string());
        } else {
            edge(&mut def, g, entry, "then", host, "exec");
            edge(&mut def, g, host, "then", ret, "exec");
        }
        if let Some(key) = arg {
            let value = node(
                &mut def,
                ids,
                g,
                NodeTemplate::EventParameter,
                NodeProperty::Parameter(Some(input[0].id)),
            );
            edge(&mut def, g, value, "out", host, key);
        }
        if name == "Play" {
            let value = node(
                &mut def,
                ids,
                g,
                NodeTemplate::Name,
                NodeProperty::Text("Cycle".into()),
            );
            edge(&mut def, g, value, "out", host, "clip");
        }
        exports.insert(name.into(), export);
    }
    log_handler(&mut def, ids, "prefab.ready", "ENGINE_READY");
    log_handler(&mut def, ids, "prefab.closed", "ENGINE_CLOSED");
    doc.scene.behavior = Some(SceneEmbeddedBehavior {
        definition: def,
        slot: BehaviorSlot {
            targets: BTreeMap::from([(
                binding,
                SceneBehaviorTarget::Component {
                    entity: root,
                    component: animator,
                },
            )]),
            ..Default::default()
        },
    });
    Engine { doc, exports }
}
fn import(
    def: &mut BlueprintDefinition,
    ids: &mut SequenceIdGenerator,
    binding: BindingId,
    project: db::ProjectId,
    asset: db::AssetId,
    target: &BlueprintDefinition,
    export: ExportId,
) -> InterfaceImportId {
    let signature = public_interface_signature(
        target,
        QualifiedInterface {
            project: project.into_raw(),
            owner_asset: asset.into_raw(),
            definition: target.id,
            export,
        },
    )
    .unwrap();
    let id = ids.generate();
    def.imports.push(InterfaceImport {
        id,
        name: format!("{}_{}", asset, export),
        binding,
        signature,
    });
    id
}
struct Panel {
    doc: ui_editor::layout_document::LayoutDocument,
    target_export: ExportId,
    target_var: VariableId,
    phase_var: VariableId,
    buttons: BTreeMap<String, ui_editor::UiNodeId>,
}
fn panel(
    ids: &mut SequenceIdGenerator,
    project: db::ProjectId,
    engine_asset: db::AssetId,
    engine: &Engine,
) -> Panel {
    use ui_editor::layout_document::*;
    let mut doc = LayoutDocument::new_behavior_document("EnginePanel", UiLayoutNode::new("VBox"));
    let registry = eui::WidgetFactoryRegistry::default();
    let mut def = BlueprintDefinition::new(ids.generate());
    let engine_binding = bind(&mut def, ids, "EngineResource", BindingKind::Resource);
    let target_var = ids.generate();
    let phase_var = ids.generate();
    def.variables.extend([
        VariableDeclaration {
            id: target_var,
            name: "TargetEngine".into(),
            data_type: PinType::Handle,
            default: AuthorValue::None,
        },
        VariableDeclaration {
            id: phase_var,
            name: "LastPhase".into(),
            data_type: PinType::Number,
            default: AuthorValue::Number(-1.),
        },
    ]);
    let target_export = ids.generate();
    def.interfaces.push(InterfaceDeclaration {
        id: target_export,
        name: "TargetEngine".into(),
        kind: InterfaceKind::Property,
        inputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "value".into(),
            data_type: PinType::Handle,
        }],
        outputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "value".into(),
            data_type: PinType::Handle,
        }],
        graph: None,
        variable: Some(target_var),
        event: None,
    });
    let mut buttons = BTreeMap::new();
    let mut targets = BTreeMap::new();
    for name in ["Play", "Pause", "Seek", "Speed", "Phase"] {
        let mut button = UiLayoutNode::new("Button");
        button.text = name.into();
        let id = doc
            .add_node(
                doc.root,
                doc.nodes[&doc.root].children.len(),
                button,
                doc.default_slot(doc.root, &registry).unwrap(),
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        buttons.insert(name.into(), id);
        let binding = bind(&mut def, ids, name, BindingKind::LocalTarget);
        targets.insert(
            binding,
            ui_editor::behavior::UiBehaviorTarget::Widget { node: id },
        );
        let signature = public_interface_signature(
            &engine.doc.scene.behavior.as_ref().unwrap().definition,
            QualifiedInterface {
                project: project.into_raw(),
                owner_asset: engine_asset.into_raw(),
                definition: engine.doc.scene.behavior.as_ref().unwrap().definition.id,
                export: engine.exports[name],
            },
        )
        .unwrap();
        let imported = import(
            &mut def,
            ids,
            engine_binding,
            project,
            engine_asset,
            &engine.doc.scene.behavior.as_ref().unwrap().definition,
            engine.exports[name],
        );
        let (g, entry) = handler(&mut def, ids, "ui.activate", Some(binding));
        let receiver = node(
            &mut def,
            ids,
            g,
            NodeTemplate::GetVariable,
            NodeProperty::Variable(Some(target_var)),
        );
        let call = node(
            &mut def,
            ids,
            g,
            NodeTemplate::PublicCall,
            NodeProperty::PublicInterface(PublicInterfaceProperty {
                import: Some(imported),
                event: None,
            }),
        );
        edge(&mut def, g, entry, "then", call, "exec");
        edge(&mut def, g, receiver, "out", call, "target");
        if let Some(input) = signature.inputs.first() {
            let value = node(
                &mut def,
                ids,
                g,
                NodeTemplate::Float,
                NodeProperty::Float(if name == "Seek" { 0.25 } else { 2. }),
            );
            edge(&mut def, g, value, "out", call, &input.id.to_string());
        }
        if name == "Phase" {
            let set = node(
                &mut def,
                ids,
                g,
                NodeTemplate::SetVariable,
                NodeProperty::Variable(Some(phase_var)),
            );
            edge(&mut def, g, call, "completed", set, "exec");
            edge(
                &mut def,
                g,
                call,
                &signature.outputs[0].id.to_string(),
                set,
                "value",
            );
        }
    }
    doc.behavior = Some(ui_editor::behavior::UiEmbeddedBehavior {
        definition: def,
        slot: BehaviorSlot {
            targets,
            resources: BTreeMap::from([(
                engine_binding,
                ProjectDomainAssetReference {
                    asset: engine_asset,
                    expected_kind: Some(db::AssetKind::Prefab),
                    pinned_revision: None,
                },
            )]),
            ..Default::default()
        },
    });
    Panel {
        doc,
        target_export,
        target_var,
        phase_var,
        buttons,
    }
}
fn lesson(
    ids: &mut SequenceIdGenerator,
    project: db::ProjectId,
    asset: db::AssetId,
    engine_asset: db::AssetId,
    engine: &Engine,
    panel_asset: db::AssetId,
    panel: &Panel,
) -> SceneDocument {
    let mut doc = SceneDocument::new("Lesson")
        .migrate_behavior()
        .unwrap()
        .unwrap();
    let mut components = Vec::new();
    for name in ["A", "B"] {
        let entity = doc
            .instantiate_prefab(ids, None, engine_asset, name)
            .unwrap();
        components.push(
            *doc.entities[&entity]
                .components
                .iter()
                .find(|id| {
                    matches!(
                        doc.components[id].kind,
                        SceneComponentKind::PrefabInstance { .. }
                    )
                })
                .unwrap(),
        );
    }
    let mut def = BlueprintDefinition::new(ids.generate());
    let ui_resource = bind(&mut def, ids, "PanelResource", BindingKind::Resource);
    let imported = import(
        &mut def,
        ids,
        ui_resource,
        project,
        panel_asset,
        &panel.doc.behavior.as_ref().unwrap().definition,
        panel.target_export,
    );
    let setter_input = def
        .imports
        .iter()
        .find(|i| i.id == imported)
        .unwrap()
        .signature
        .inputs[0]
        .id
        .to_string();
    let (g, entry) = handler(&mut def, ids, "scene.ready", None);
    let mut previous = (entry, "then");
    let mut targets = BTreeMap::new();
    for (component, region) in components.into_iter().zip(["left", "right"]) {
        let binding = bind(&mut def, ids, region, BindingKind::LocalTarget);
        targets.insert(
            binding,
            SceneBehaviorTarget::Component {
                entity: doc.components[&component].entity,
                component,
            },
        );
        let component_node = node(
            &mut def,
            ids,
            g,
            NodeTemplate::GetBinding,
            NodeProperty::Binding(Some(binding)),
        );
        let query = host_node(&mut def, ids, g, H::SceneGetPrefabInstance);
        edge(&mut def, g, component_node, "out", query, "target");
        let resource = node(
            &mut def,
            ids,
            g,
            NodeTemplate::GetBinding,
            NodeProperty::Binding(Some(ui_resource)),
        );
        let create = host_node(&mut def, ids, g, H::UiCreate);
        edge(&mut def, g, previous.0, previous.1, create, "exec");
        edge(&mut def, g, resource, "out", create, "resource");
        let setter = node(
            &mut def,
            ids,
            g,
            NodeTemplate::SetPublicProperty,
            NodeProperty::PublicInterface(PublicInterfaceProperty {
                import: Some(imported),
                event: None,
            }),
        );
        edge(&mut def, g, create, "completed", setter, "exec");
        edge(&mut def, g, create, "instance", setter, "target");
        edge(&mut def, g, query, "instance", setter, &setter_input);
        let mount = host_node(&mut def, ids, g, H::UiMount);
        let region_node = node(
            &mut def,
            ids,
            g,
            NodeTemplate::Name,
            NodeProperty::Text(region.into()),
        );
        edge(&mut def, g, setter, "completed", mount, "exec");
        edge(&mut def, g, create, "instance", mount, "instance");
        edge(&mut def, g, region_node, "out", mount, "region");
        previous = (mount, "then");
    }
    let log = host_node(&mut def, ids, g, H::RuntimeLog);
    let text = node(
        &mut def,
        ids,
        g,
        NodeTemplate::String,
        NodeProperty::Text("SCENE_READY".into()),
    );
    edge(&mut def, g, previous.0, previous.1, log, "exec");
    edge(&mut def, g, text, "out", log, "value");
    log_handler(&mut def, ids, "scene.closed", "SCENE_CLOSED");
    doc.behavior = Some(SceneEmbeddedBehavior {
        definition: def,
        slot: BehaviorSlot {
            targets,
            resources: BTreeMap::from([(
                ui_resource,
                SceneBehaviorResource {
                    asset: panel_asset,
                    kind: db::AssetKind::Custom("ui".into()),
                    revision: None,
                },
            )]),
            ..Default::default()
        },
    });
    let _ = (asset, engine);
    doc
}
fn tiny_model() -> (ModelAsset, Vec<u8>) {
    let mut bytes = [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    bytes.extend([0_u32, 1, 2].into_iter().flat_map(u32::to_le_bytes));
    let id = |text: &str| LocalId::new(text).unwrap();
    let model = ModelAsset {
        coordinates: CoordinateSystem::RightHandedYUpMeters,
        blocks: vec![DataBlock {
            role: "geometry".into(),
            blob: db::BlobId::for_bytes(&bytes),
            len: bytes.len() as u64,
        }],
        nodes: vec![ModelNode {
            id: id("root"),
            name: "Rotor".into(),
            parent: None,
            transform: Transform::default(),
            mesh: Some(id("mesh")),
        }],
        meshes: vec![ModelMesh {
            id: id("mesh"),
            primitives: vec![MeshPrimitive {
                id: id("triangle"),
                positions: TypedStream {
                    format: ElementFormat::F32x3,
                    count: 3,
                    stride: 12,
                    chunks: vec![BlobSpan {
                        role: "geometry".into(),
                        offset: 0,
                        len: 36,
                    }],
                },
                indices: TypedStream {
                    format: ElementFormat::U32,
                    count: 3,
                    stride: 4,
                    chunks: vec![BlobSpan {
                        role: "geometry".into(),
                        offset: 36,
                        len: 12,
                    }],
                },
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
    };
    (model, bytes)
}
pub(super) struct Fixture {
    pub(super) session: Session,
    pub(super) prepared: Arc<PreparedRunInput>,
    panel: Panel,
}
async fn fixture() -> Fixture {
    fixture_with_mutator(None).await
}
pub(super) async fn fixture_with_mutator(
    mutate: Option<
        fn(
            &mut SceneDocument,
            &mut ui_editor::layout_document::LayoutDocument,
            &mut SequenceIdGenerator,
            db::AssetId,
        ),
    >,
) -> Fixture {
    let mut ids = SequenceIdGenerator::new(77_800_000);
    let project = ids.generate();
    let principal = PrincipalContext::new(ids.generate());
    let (scene_id, prefab_id, panel_id, model_id, clip_id) = (
        ids.generate(),
        ids.generate(),
        ids.generate(),
        ids.generate(),
        ids.generate(),
    );
    let engine = engine(&mut ids, prefab_id, model_id, clip_id);
    let mut panel = panel(&mut ids, project, prefab_id, &engine);
    let scene = lesson(
        &mut ids, project, scene_id, prefab_id, &engine, panel_id, &panel,
    );
    let (model, geometry) = tiny_model();
    let model_doc = AssetDocument::new(AssetData::Model(model));
    let clip_doc = AssetDocument::new(AssetData::Animation(AnimationAsset {
        clip: AnimationClip {
            name: "Cycle".into(),
            duration: 1.,
            tracks: vec![NodeAnimationTrack {
                node: LocalId::new("root").unwrap(),
                translation: Some(AnimationChannel {
                    interpolation: Interpolation::Linear,
                    components: 3,
                    times: vec![0., 1.],
                    values: vec![0., 0., 0., 2., 0., 0.],
                    in_tangents: None,
                    out_tangents: None,
                }),
                rotation: None,
                scale: None,
            }],
        },
    }));
    let authored = [
        (
            scene_id,
            db::AssetKind::Scene,
            "Lesson.scene",
            "cell.scene",
            scene_editor::SceneProjectAdapter::new_behavior()
                .encode(&scene)
                .unwrap(),
        ),
        (
            prefab_id,
            db::AssetKind::Prefab,
            "Engine.prefab",
            "cell.prefab",
            scene_editor::PrefabProjectAdapter::new_behavior()
                .encode(&engine.doc)
                .unwrap(),
        ),
        (
            panel_id,
            db::AssetKind::Custom("ui".into()),
            "EnginePanel.eui",
            "cell.ui",
            ui_editor::UiProjectAdapter::behavior_authoring()
                .encode_layout(&panel.doc)
                .unwrap(),
        ),
    ];
    let published = [
        (model_id, model_doc, db::AssetKind::Model, "Engine.model"),
        (
            clip_id,
            clip_doc,
            db::AssetKind::Animation,
            "Cycle.animation",
        ),
    ];
    let mut catalog = db::ResourceCatalog::new(project, "EngineControl integration");
    let storage = MemoryStorage::default();
    let mut assets = BTreeMap::new();
    let mut floating = BTreeMap::new();
    for capability in [
        "asset.view",
        "project.migrate",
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
    for (asset, kind, path, domain, bytes) in &authored {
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
        let key = FrozenAssetKey {
            asset: *asset,
            pinned: None,
        };
        floating.insert(*asset, key);
        assets.insert(
            key,
            FrozenRunAsset {
                key,
                path: db::AssetPath::new(path.to_string()).unwrap(),
                kind: kind.clone(),
                domain: domain.to_string(),
                saved_revision: None,
                author_revision: Some(4),
                dirty: true,
                fingerprint: db::BlobId::for_bytes(bytes),
                bytes: Arc::new(bytes.clone()),
                references: vec![],
                blobs: Default::default(),
            },
        );
    }
    for (asset, doc, kind, path) in published {
        let bytes = doc.encode().unwrap();
        let revision = ids.generate();
        let hash = db::BlobId::for_bytes(&bytes);
        let mut roles = vec![db::BlobReference {
            role: "content".into(),
            blob: hash,
            len: bytes.len() as u64,
        }];
        if asset == model_id {
            roles.push(db::BlobReference {
                role: "geometry".into(),
                blob: db::BlobId::for_bytes(&geometry),
                len: geometry.len() as u64,
            });
        }
        for role in &roles {
            let data = if role.role == "content" {
                &bytes
            } else {
                &geometry
            };
            let hex = role.blob.hex();
            storage
                .write_atomic(
                    &VirtualPath::new(
                        StorageScheme::Project,
                        format!(".cell/objects/{}/{}", &hex[..2], hex),
                    )
                    .unwrap(),
                    data,
                    &OperationContext::default(),
                )
                .unwrap();
        }
        catalog.assets.insert(
            asset,
            db::AssetRecord {
                id: asset,
                kind: kind.clone(),
                path: db::AssetPath::new(path).unwrap(),
                display_name: path.into(),
                tags: Default::default(),
                current_revision: Some(revision),
                created_at: catalog.created_at,
                updated_at: catalog.updated_at,
            },
        );
        catalog.revisions.insert(
            revision,
            db::AssetRevision {
                id: revision,
                asset_id: asset,
                parent: None,
                author: principal.principal(),
                created_at: catalog.created_at,
                message: "Published fixture".into(),
                blobs: roles.clone(),
            },
        );
        let key = FrozenAssetKey {
            asset,
            pinned: Some(revision),
        };
        floating.insert(asset, key);
        assets.insert(
            key,
            FrozenRunAsset {
                key,
                path: db::AssetPath::new(path).unwrap(),
                kind,
                domain: "cell.3d".into(),
                saved_revision: Some(revision),
                author_revision: None,
                dirty: false,
                bytes: Arc::new(bytes),
                fingerprint: hash,
                references: vec![],
                blobs: roles
                    .into_iter()
                    .map(|role| {
                        (
                            role.role,
                            FrozenBlob {
                                hash: role.blob,
                                bytes: role.len,
                            },
                        )
                    })
                    .collect(),
            },
        );
    }
    let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
    for (asset, _, _, domain, bytes) in authored {
        state.working_copies.insert(
            asset,
            ProjectWorkingCopy {
                domain: domain.into(),
                revision: 4,
                bytes: Arc::new(bytes),
                dirty: true,
            },
        );
    }
    let mut session = Session::create(
        storage,
        state,
        ProjectAccessMode::Writable,
        SequenceIdGenerator::new(78_900_000),
        Default::default(),
    )
    .await
    .unwrap();
    session
        .register_domain_adapter(Arc::new(scene_editor::SceneProjectAdapter::new_behavior()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(scene_editor::PrefabProjectAdapter::new_behavior()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(scene_editor::ThreeDResourceAdapter::new()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::behavior_authoring()))
        .unwrap();
    let request = ProjectCommandRequest {
        command_id: ids.generate(),
        expected_revision: session.revision(),
        principal: principal.clone(),
        label: "Set real published epoch nine baseline".into(),
        merge_key: None,
        dry_run: false,
        command: ProjectCommand::MigrateDomains { assets: vec![] },
    };
    let result = session.execute(&request).await;
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    if let Some(mutate) = mutate {
        // The original formal fixture is valid before introducing a navigation
        // cycle. Save the target Scene normally, then author the UI relation.
        let save = session
            .execute(&ProjectCommandRequest {
                command_id: ids.generate(),
                expected_revision: session.revision(),
                principal: principal.clone(),
                label: "Save navigation target Scene".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::CommitWorkingCopy {
                    asset: scene_id,
                    message: "Navigation Scene saved baseline".into(),
                },
            })
            .await;
        assert_eq!(
            save.status,
            ProjectCommandStatus::Applied,
            "save Scene: {save:?}"
        );
        let mut requested_scene = scene.clone();
        let mut requested_ui = panel.doc.clone();
        mutate(&mut requested_scene, &mut requested_ui, &mut ids, scene_id);
        assert_eq!(
            requested_scene, scene,
            "navigation fixture does not replace Scene author body"
        );
        assert!(
            requested_ui
                .behavior
                .as_ref()
                .unwrap()
                .slot
                .resources
                .values()
                .any(|resource| resource.asset == scene_id)
        );
        author_navigation(&mut session, &principal, panel_id, scene_id).await;
        panel.doc = read_ui(&session, panel_id);
    }
    for (asset, copy) in &session.state().working_copies {
        let key = FrozenAssetKey {
            asset: *asset,
            pinned: None,
        };
        if let Some(frozen) = assets.get_mut(&key) {
            frozen.bytes = copy.bytes.clone();
            frozen.fingerprint = db::BlobId::for_bytes(&copy.bytes);
            frozen.author_revision = Some(copy.revision);
            frozen.dirty = copy.dirty;
            frozen.saved_revision = session.state().catalog.assets[asset].current_revision;
        }
    }
    let frozen = Arc::new(FrozenRunInput {
        project,
        project_revision: session.revision(),
        root: FrozenAssetKey {
            asset: scene_id,
            pinned: None,
        },
        policy: RunReadPolicy::ConfirmedAuthor,
        assets,
        floating,
        fingerprint: db::BlobId::for_bytes(b"two engines immutable closure"),
        payload_bytes_limit: 128 * 1024 * 1024,
        author_cursor: None,
    });
    let mut prepared = prepare_run(frozen, &blueprint::builtin_operation_specs()).unwrap();
    let port = Port {
        session: &session,
        principal: &principal,
        manifest: db::ProjectManifest::new(project, "EngineControl integration"),
    };
    for key in prepared.frozen.assets.keys().filter(|key| {
        matches!(
            prepared.frozen.assets[key].kind,
            db::AssetKind::Scene | db::AssetKind::Prefab
        )
    }) {
        prepared.scenes.insert(
            *key,
            Arc::new(
                prepare_scene(&prepared.frozen, &port, *key, OperationContext::default())
                    .await
                    .unwrap(),
            ),
        );
    }
    Fixture {
        session,
        prepared: Arc::new(prepared),
        panel,
    }
}
fn read_ui(session: &Session, asset: db::AssetId) -> ui_editor::layout_document::LayoutDocument {
    ui_editor::UiProjectAdapter::behavior_authoring()
        .decode_layout(&session.state().working_copies[&asset].bytes)
        .unwrap()
}
async fn semantic(
    session: &mut Session,
    principal: &PrincipalContext,
    asset: db::AssetId,
    target: cell_semantics::SemanticRef,
    operation: &str,
    arguments: BTreeMap<cell_semantics::SemanticName, cell_semantics::SemanticValue>,
) {
    let result = session
        .execute(&ProjectCommandRequest {
            command_id: cell_id::SystemIdGenerator.generate(),
            expected_revision: session.revision(),
            principal: principal.clone(),
            label: format!("Author navigation: {operation}"),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::ApplySemanticAction {
                asset,
                request: cell_semantics::SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target,
                    operation: operation.parse().unwrap(),
                    arguments,
                    expected_revision: Some(session.state().working_copies[&asset].revision),
                    dry_run: false,
                },
            },
        })
        .await;
    assert_eq!(
        result.status,
        ProjectCommandStatus::Applied,
        "{operation}: {result:?}"
    );
}
async fn graph_edit(
    session: &mut Session,
    principal: &PrincipalContext,
    asset: db::AssetId,
    graph: GraphId,
    kind: BlueprintEditKind,
) {
    let ui = read_ui(session, asset);
    let def = &ui.behavior.as_ref().unwrap().definition;
    let editor =
        BlueprintEditor::from_graph_data(&def.graphs.iter().find(|g| g.id == graph).unwrap().data)
            .unwrap();
    let plan = author_commands::BlueprintAuthorPlan::from_kind_for_graph(
        asset,
        GraphTarget::Definition {
            definition: def.id,
            graph,
        },
        &editor,
        kind,
    )
    .unwrap()
    .unwrap();
    semantic(
        session,
        principal,
        asset,
        plan.target,
        plan.operation,
        plan.arguments,
    )
    .await;
}
async fn author_navigation(
    session: &mut Session,
    principal: &PrincipalContext,
    asset: db::AssetId,
    scene: db::AssetId,
) {
    use cell_semantics::SemanticValue as V;
    let name = |s: &str| s.parse().unwrap();
    let ui = read_ui(session, asset);
    let def = &ui.behavior.as_ref().unwrap().definition;
    let play = def
        .bindings
        .iter()
        .find(|binding| binding.name == "Play")
        .unwrap()
        .id;
    let handler = def
        .handlers
        .iter()
        .find(|handler| handler.target == Some(play))
        .unwrap();
    let graph = handler.graph;
    let entry = handler.entry;
    let definition = def.id;
    let calls: Vec<_> = def
        .graphs
        .iter()
        .find(|g| g.id == graph)
        .unwrap()
        .data
        .nodes
        .iter()
        .filter(|node| node.template == NodeTemplate::PublicCall)
        .map(|node| node.id)
        .collect();
    for node in calls {
        graph_edit(
            session,
            principal,
            asset,
            graph,
            BlueprintEditKind::Delete { node },
        )
        .await;
    }
    semantic(
        session,
        principal,
        asset,
        behavior::definition_ref(asset.into_raw(), definition),
        "behavior.binding_create",
        BTreeMap::from([
            (name("behavior.kind"), V::Text("resource".into())),
            (name("behavior.name"), V::Text("NavigationScene".into())),
        ]),
    )
    .await;
    let ui = read_ui(session, asset);
    let binding = ui
        .behavior
        .as_ref()
        .unwrap()
        .definition
        .bindings
        .iter()
        .find(|b| b.name == "NavigationScene")
        .unwrap()
        .id;
    semantic(
        session,
        principal,
        asset,
        behavior::member_ref(asset.into_raw(), definition, "bindings", binding),
        "behavior.resource_bind",
        BTreeMap::from([(
            name("behavior.resource"),
            V::Object(BTreeMap::from([
                (name("behavior.asset"), V::Text(scene.to_string())),
                (name("behavior.expected_kind"), V::Text("scene".into())),
            ])),
        )]),
    )
    .await;
    let mut created = Vec::new();
    for template in [NodeTemplate::GetBinding, NodeTemplate::HostTask] {
        let previous: Vec<_> = read_ui(session, asset)
            .behavior
            .unwrap()
            .definition
            .graphs
            .iter()
            .find(|g| g.id == graph)
            .unwrap()
            .data
            .nodes
            .iter()
            .map(|n| n.id)
            .collect();
        graph_edit(
            session,
            principal,
            asset,
            graph,
            BlueprintEditKind::Create {
                template,
                position: math::Vec2::ZERO,
            },
        )
        .await;
        let ui = read_ui(session, asset);
        let g = ui
            .behavior
            .as_ref()
            .unwrap()
            .definition
            .graphs
            .iter()
            .find(|g| g.id == graph)
            .unwrap();
        let node = g
            .data
            .nodes
            .iter()
            .find(|n| !previous.contains(&n.id))
            .unwrap()
            .id;
        let (property, value) = if template == NodeTemplate::GetBinding {
            (
                "blueprint.symbol",
                V::Reference(Box::new(behavior::member_ref(
                    asset.into_raw(),
                    definition,
                    "bindings",
                    binding,
                ))),
            )
        } else {
            (
                "blueprint.host_signature",
                V::Object(BTreeMap::from([
                    (
                        name("blueprint.host_operation"),
                        V::Text("scene.replace".into()),
                    ),
                    (name("blueprint.host_version"), V::Integer(1)),
                ])),
            )
        };
        graph_edit(
            session,
            principal,
            asset,
            graph,
            BlueprintEditKind::SetProperty {
                node,
                name: property.into(),
                value,
            },
        )
        .await;
        created.push(node);
    }
    for (from, out, to, input) in [
        (entry, "then", created[1], "exec"),
        (created[0], "out", created[1], "resource"),
    ] {
        let ui = read_ui(session, asset);
        let g = &ui
            .behavior
            .as_ref()
            .unwrap()
            .definition
            .graphs
            .iter()
            .find(|g| g.id == graph)
            .unwrap()
            .data;
        let pin = |id, key: &str| {
            let node = g.nodes.iter().find(|n| n.id == id).unwrap();
            (0..node.pin_count())
                .find(|i| node.pin(*i).unwrap().id.as_ref() == key)
                .map(|i| node.pins[i])
                .unwrap_or_else(|| panic!("missing {key} in {:?}", node.template))
        };
        let from_pin = pin(from, out);
        let to_pin = pin(to, input);
        graph_edit(
            session,
            principal,
            asset,
            graph,
            BlueprintEditKind::Connect {
                from_node: from,
                from_pin,
                to_node: to,
                to_pin,
            },
        )
        .await;
    }
}
pub(super) fn settle(run: &mut ApplicationRun, host: &mut ApplicationRuntimeHost) {
    for _ in 0..32 {
        run.tick(Duration::ZERO, host).unwrap();
        host.pump(run.session_mut()).unwrap();
        if run.observe().ready_items == 0
            && host.pending_len() == 0
            && run.observe().queued_events == 0
            && run.observe().tasks == 0
        {
            return;
        }
    }
    panic!("runtime did not settle: {:?}", run.observe());
}
fn click(
    run: &mut ApplicationRun,
    host: &mut ApplicationRuntimeHost,
    owner: blueprint::OwnerHandle,
    node: ui_editor::UiNodeId,
) {
    let driver = host.driver(owner).unwrap();
    let widget = driver.widget_for(node).unwrap();
    let point = driver
        .scene()
        .with_widget(widget, |widget| {
            let b = widget.bounds();
            (b.min + b.max) * 0.5
        })
        .unwrap();
    for pressed in [true, false] {
        let lease = host.input_lease(owner).unwrap();
        host.update_with_lease(
            run.session_mut(),
            math::Vec2::new(400., 400.),
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: point,
                    pressed,
                    released: !pressed,
                }),
                pointer_pressed: pressed,
                window_focused: Some(true),
                ..Default::default()
            },
            None,
            lease,
        )
        .unwrap();
    }
    settle(run, host);
}
#[test]
fn formal_scene_ready_ui_public_calls_control_two_engine_instances_and_preserve_author_head() {
    pollster::block_on(async {
        let f = fixture().await;
        let before = serde_json::to_vec(f.session.state()).unwrap();
        let history = f.session.history_state();
        let revision = f.session.revision();
        let ui = RuntimeUiHost::new(
            f.prepared.clone(),
            Arc::new(eui::WidgetFactoryRegistry::default()),
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            eui::Theme::dark(),
        );
        let mut host = ApplicationRuntimeHost::new(f.prepared.clone(), ui).unwrap();
        host.set_region_size("left", math::Vec2::new(400., 400.))
            .unwrap();
        host.set_region_size("right", math::Vec2::new(400., 400.))
            .unwrap();
        let mut run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
        settle(&mut run, &mut host);
        let regions = host.renderables();
        assert_eq!(
            regions.len(),
            2,
            "{:?}",
            (host.logs().collect::<Vec<_>>(), run.observe())
        );
        let a = regions.iter().find(|r| r.region == "left").unwrap().owner;
        let b = regions.iter().find(|r| r.region == "right").unwrap().owner;
        let (ai, bi) = (
            host.behavior_instance(a).unwrap().unwrap(),
            host.behavior_instance(b).unwrap().unwrap(),
        );
        let target_a = run
            .session()
            .variable(ai, f.panel.target_var)
            .unwrap()
            .clone();
        let target_b = run
            .session()
            .variable(bi, f.panel.target_var)
            .unwrap()
            .clone();
        assert_ne!(target_a, target_b);
        assert_eq!(
            host.logs()
                .filter(|line| line.contains("ENGINE_READY"))
                .count(),
            2
        );
        assert_eq!(
            host.logs()
                .filter(|line| line.contains("SCENE_READY"))
                .count(),
            1
        );
        click(&mut run, &mut host, a, f.panel.buttons["Play"]);
        host.scene_host.advance(run.session(), 0.1).unwrap();
        click(&mut run, &mut host, a, f.panel.buttons["Phase"]);
        click(&mut run, &mut host, b, f.panel.buttons["Phase"]);
        let phase = |run: &ApplicationRun, instance| {
            run.session()
                .variable(instance, f.panel.phase_var)
                .unwrap()
                .as_f64()
                .unwrap()
        };
        assert!((phase(&run, ai) - 0.1).abs() < 1e-6);
        assert_eq!(phase(&run, bi), 0.);
        click(&mut run, &mut host, a, f.panel.buttons["Pause"]);
        host.scene_host.advance(run.session(), 0.4).unwrap();
        click(&mut run, &mut host, a, f.panel.buttons["Phase"]);
        assert!((phase(&run, ai) - 0.1).abs() < 1e-6);
        click(&mut run, &mut host, a, f.panel.buttons["Seek"]);
        click(&mut run, &mut host, a, f.panel.buttons["Phase"]);
        assert!((phase(&run, ai) - 0.25).abs() < 1e-6);
        click(&mut run, &mut host, a, f.panel.buttons["Speed"]);
        click(&mut run, &mut host, a, f.panel.buttons["Play"]);
        host.scene_host.advance(run.session(), 0.1).unwrap();
        click(&mut run, &mut host, a, f.panel.buttons["Phase"]);
        assert!((phase(&run, ai) - 0.2).abs() < 1e-6);
        click(&mut run, &mut host, b, f.panel.buttons["Phase"]);
        assert_eq!(phase(&run, bi), 0.);
        run.stop(&mut host);
        assert_eq!(
            host.logs()
                .filter(|line| line.contains("ENGINE_CLOSED"))
                .count(),
            2
        );
        assert_eq!(
            host.logs()
                .filter(|line| line.contains("SCENE_CLOSED"))
                .count(),
            1
        );
        assert_eq!(serde_json::to_vec(f.session.state()).unwrap(), before);
        assert_eq!(f.session.revision(), revision);
        assert_eq!(f.session.history_state(), history);
    });
}
