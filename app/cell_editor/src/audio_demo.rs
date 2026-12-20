//! A small, opt-in audio authoring/playback project. Every author write uses
//! ProjectLifecycle, ProjectCommand or the normal Scene/Blueprint command planner.
//! Generated WAVs contain only local sine synthesis; no external media is needed.
#![cfg(not(target_arch = "wasm32"))]

use blueprint_editor::author_commands::BlueprintAuthorPlan;
use blueprint_editor::{
    BlueprintDefinition, BlueprintEditKind, BlueprintEditor, BlueprintPinId, GraphId, GraphTarget,
    NodeId, NodeTemplate,
};
use cell_3d::{
    asset::AssetRef,
    audio::{AudioListener, AudioPreset},
    document::{
        SceneCamera, SceneComponentId, SceneComponentKind, SceneDocument, SceneEntityId,
        SceneTransform,
    },
    parametric::{CubeMesh, ParametricMesh, UvSphereMesh},
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    DesktopProjectStoreProvider, ProjectAccessMode, ProjectAuthorDocumentRequest, ProjectCommand,
    ProjectCommandResult, ProjectCommandStatus, ProjectCreateRequest, ProjectDomainAdapter,
    ProjectEntryRef, ProjectEntrypointQuery, ProjectImportFile, ProjectLifecycleCommands,
    ProjectLifecycleRequest, ProjectLocator, ProjectRevision, ProjectSessionPort,
    ProjectStoreProvider,
};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRef, SemanticValue};
use cell_storage::OperationContext;
use db::{AssetId, AssetKind, AssetPath};
use scene_editor::{
    SceneEditRequest, SceneEditTarget, SceneProjectAdapter, SceneResourceSnapshot,
    SceneSnapshotLimits, created_scene_entity, prepare_scene_edit,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const SAMPLE_RATE: u32 = 48_000;

fn wav(channels: u16, seconds: f64, mut sample: impl FnMut(usize, u16) -> f64) -> Vec<u8> {
    let frames = (seconds * SAMPLE_RATE as f64) as usize;
    let data_bytes = (frames * channels as usize * 2) as u32;
    let mut bytes = Vec::with_capacity(44 + data_bytes as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&channels.to_le_bytes());
    bytes.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    bytes.extend_from_slice(&(SAMPLE_RATE * channels as u32 * 2).to_le_bytes());
    bytes.extend_from_slice(&(channels * 2).to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_bytes.to_le_bytes());
    for frame in 0..frames {
        for channel in 0..channels {
            let value = (sample(frame, channel).clamp(-1., 1.) * i16::MAX as f64).round() as i16;
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    bytes
}

/// Generate, save and reopen `projects/Audio_Source_Demo.cell` in a chosen output
/// directory. Existing projects are rejected. A failed new project is left intact
/// for inspection; this function never deletes or retries an unknown author write.
#[cfg(not(target_arch = "wasm32"))]
pub async fn generate_audio_demo(output: &Path) -> Result<PathBuf> {
    let output = if output.is_absolute() {
        output.to_owned()
    } else {
        std::env::current_dir()?.join(output)
    };
    let project_path = output.join("projects/Audio_Source_Demo.cell");
    if project_path.exists() {
        return Err("Audio_Source_Demo.cell 已存在；请选择新输出目录，保留原工程".into());
    }
    std::fs::create_dir_all(project_path.parent().ok_or("音频 Demo 缺少父目录")?)?;
    let provider = DesktopProjectStoreProvider::with_user_state_root(output.join("user-state"));
    let session = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: "Audio Source Demo".into(),
            locator: Some(ProjectLocator::DesktopPath(project_path.clone())),
        }))
        .await
        .into_session()?;
    let port = session.as_ref();
    register_adapters(port)?;
    let project = port.manifest().project_id;
    let destination = ProjectEntryRef::Project { id: project };
    let bell_bytes = bell_wav();
    let music_bytes = music_wav();
    command(
        port,
        ProjectCommand::ImportFiles {
            destination: destination.clone(),
            files: vec![
                ProjectImportFile {
                    name: "Bell.wav".into(),
                    bytes: bell_bytes.clone(),
                },
                ProjectImportFile {
                    name: "LoopMusic.wav".into(),
                    bytes: music_bytes.clone(),
                },
            ],
        },
        "导入 Demo 合成铃声和循环音乐",
    )
    .await?;
    let bell_clip = asset_at(port, "Bell.wav")?;
    let music_clip = asset_at(port, "LoopMusic.wav")?;
    command(
        port,
        ProjectCommand::CreateAsset {
            parent: destination,
            name: "Main.scene".into(),
            kind: AssetKind::Scene,
        },
        "创建声音演示场景",
    )
    .await?;
    let scene = asset_at(port, "Main.scene")?;

    let bell_entity = create_entity(
        port,
        scene,
        SceneEditRequest::CreateParametricMesh {
            parent: None,
            name: "3D 铃声 · 球形标记 · 场景开始播放一次".into(),
            mesh: ParametricMesh::UvSphere(UvSphereMesh {
                radius: 0.8,
                ..Default::default()
            }),
            transform: at([-2., 0., 0.]),
        },
    )
    .await?;
    let mut bell = AudioPreset::SpatialEffect.source();
    bell.clip = Some(AssetRef {
        asset: bell_clip,
        revision: None,
    });
    bell.volume = 0.55;
    bell.inner_radius = 2.;
    bell.outer_radius = 30.;
    edit(
        port,
        scene,
        SceneEditRequest::AddAudioSource {
            entity: bell_entity,
            source: bell,
        },
    )
    .await?;
    let bell_component = component_for(port, scene, bell_entity, |kind| {
        matches!(kind, SceneComponentKind::AudioSource(_))
    })
    .await?;

    let music_entity = create_entity(
        port,
        scene,
        SceneEditRequest::CreateParametricMesh {
            parent: None,
            name: "2D 背景音乐 · 方块标记 · 自动循环".into(),
            mesh: ParametricMesh::Cube(CubeMesh {
                length: 1.3,
                width: 1.3,
                height: 1.3,
                ..Default::default()
            }),
            transform: at([2., 0., 0.]),
        },
    )
    .await?;
    let mut music = AudioPreset::Music.source();
    music.clip = Some(AssetRef {
        asset: music_clip,
        revision: None,
    });
    music.volume = 0.18;
    edit(
        port,
        scene,
        SceneEditRequest::AddAudioSource {
            entity: music_entity,
            source: music,
        },
    )
    .await?;
    let camera_entity = create_entity(
        port,
        scene,
        SceneEditRequest::CreateCamera {
            parent: None,
            name: "主相机与声音监听器".into(),
            camera: SceneCamera::perspective_default(),
            transform: at([0., 1.2, 8.]),
        },
    )
    .await?;
    let camera = component_for(port, scene, camera_entity, |kind| {
        matches!(kind, SceneComponentKind::Camera { .. })
    })
    .await?;
    edit(
        port,
        scene,
        SceneEditRequest::SetMainCamera {
            camera: Some(camera),
        },
    )
    .await?;
    edit(
        port,
        scene,
        SceneEditRequest::AddAudioListener {
            entity: camera_entity,
            listener: AudioListener::default(),
        },
    )
    .await?;
    let listener = component_for(port, scene, camera_entity, |kind| {
        matches!(kind, SceneComponentKind::AudioListener(_))
    })
    .await?;
    edit(
        port,
        scene,
        SceneEditRequest::SetMainAudioListener {
            listener: Some(listener),
        },
    )
    .await?;

    author_demo_graph(port, scene, bell_entity, bell_component).await?;
    command(
        port,
        ProjectCommand::SetEntrypoint {
            role: "main".into(),
            asset: Some(scene),
        },
        "设置声音 Demo 主场景",
    )
    .await?;
    edit(
        port,
        scene,
        SceneEditRequest::Save {
            message: "保存声音源编辑与播放 Demo".into(),
        },
    )
    .await?;
    let saved = load(port, scene).await?;
    verify_demo(
        &saved,
        bell_entity,
        music_entity,
        camera,
        listener,
        &bell_bytes,
        &music_bytes,
    )?;
    let expected_scene = saved.scene.clone();
    drop(saved);
    drop(session);
    drop(provider);

    let reopened_provider =
        DesktopProjectStoreProvider::with_user_state_root(output.join("user-state"));
    let reopened = crate::project_controller::document_project::open_v3_session(
        &reopened_provider,
        ProjectLocator::DesktopPath(project_path.clone()),
        ProjectAccessMode::Writable,
    )
    .await?;
    let reopened_port = reopened.as_ref();
    register_adapters(reopened_port)?;
    let restored = load(reopened_port, scene).await?;
    verify_demo(
        &restored,
        bell_entity,
        music_entity,
        camera,
        listener,
        &bell_bytes,
        &music_bytes,
    )?;
    if restored.project != project || restored.scene != expected_scene {
        return Err("声音 Demo 重开后作者配置、图或稳定身份改变".into());
    }
    let main = reopened_port
        .query_entrypoint(ProjectEntrypointQuery {
            project,
            expected_revision: revision(reopened_port)?,
            role: "main".into(),
        })
        .await?;
    if main.entry.as_ref().map(|entry| entry.asset) != Some(scene) {
        return Err("声音 Demo 重开后 main 入口缺失".into());
    }
    Ok(project_path)
}

fn register_adapters(port: &dyn ProjectSessionPort) -> Result<()> {
    port.register_entrypoint_policy(crate::project_controller::main_entrypoint_policy())?;
    for adapter in [
        Arc::new(SceneProjectAdapter::new()) as Arc<dyn ProjectDomainAdapter>,
        Arc::new(scene_editor::PrefabProjectAdapter::new()),
        Arc::new(scene_editor::ThreeDResourceAdapter::new()),
    ] {
        port.register_domain_adapter(adapter)?;
    }
    Ok(())
}
fn revision(port: &dyn ProjectSessionPort) -> Result<ProjectRevision> {
    Ok(ProjectRevision::new(
        port.current_explorer_snapshot()?.generation,
    ))
}
fn asset_at(port: &dyn ProjectSessionPort, path: &str) -> Result<AssetId> {
    Ok(port
        .current_catalog()?
        .asset_by_path(&AssetPath::new(path)?)
        .ok_or_else(|| format!("Demo 资源未发布：{path}"))?
        .id)
}
fn applied(result: ProjectCommandResult) -> Result<ProjectCommandResult> {
    if result.status != ProjectCommandStatus::Applied {
        return Err(format!(
            "Demo 命令未成功：{:?} {:?}",
            result.status, result.diagnostics
        )
        .into());
    }
    Ok(result)
}
async fn command(
    port: &dyn ProjectSessionPort,
    command: ProjectCommand,
    label: &str,
) -> Result<ProjectCommandResult> {
    let prepared = port
        .prepare_command(command, label.into(), revision(port)?)
        .await?;
    applied(port.apply_prepared(prepared).await?)
}
async fn edit(
    port: &dyn ProjectSessionPort,
    scene: AssetId,
    request: SceneEditRequest,
) -> Result<ProjectCommandResult> {
    let prepared = prepare_scene_edit(
        port,
        SceneEditTarget {
            project: port.manifest().project_id,
            scene,
            expected_project_revision: revision(port)?,
        },
        request,
        "准备声音 Demo 作者操作",
        &mut SystemIdGenerator,
        OperationContext::default(),
    )
    .await?
    .ok_or("Demo 作者操作没有产生变化")?;
    applied(port.apply_prepared(prepared).await?)
}
async fn create_entity(
    port: &dyn ProjectSessionPort,
    scene: AssetId,
    request: SceneEditRequest,
) -> Result<SceneEntityId> {
    let result = edit(port, scene, request).await?;
    Ok(created_scene_entity(&result, scene).ok_or("Demo 未创建唯一实体")?)
}
fn at(translation: [f64; 3]) -> SceneTransform {
    SceneTransform {
        translation,
        ..Default::default()
    }
}
struct AuthorScene {
    document: SceneDocument,
    revision: u64,
    project_revision: ProjectRevision,
}
async fn author(port: &dyn ProjectSessionPort, scene: AssetId) -> Result<AuthorScene> {
    let source = port
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: port.manifest().project_id,
                asset: scene,
                expected_project_revision: revision(port)?,
                max_bytes: 16 * 1024 * 1024,
            },
            OperationContext::default(),
        )
        .await?;
    Ok(AuthorScene {
        document: SceneProjectAdapter::new().decode(&source.document.bytes)?,
        revision: source.document.revision,
        project_revision: source.project_revision,
    })
}
async fn component_for(
    port: &dyn ProjectSessionPort,
    scene: AssetId,
    entity: SceneEntityId,
    predicate: impl Fn(&SceneComponentKind) -> bool,
) -> Result<SceneComponentId> {
    let current = author(port, scene).await?;
    let mut components = current
        .document
        .components
        .values()
        .filter(|component| component.entity == entity && predicate(&component.kind));
    let component = components.next().ok_or("Demo 组件缺失")?.id;
    if components.next().is_some() {
        return Err("Demo 组件目标不唯一".into());
    }
    Ok(component)
}
fn definition(author: &AuthorScene) -> Result<&BlueprintDefinition> {
    Ok(author
        .document
        .attachment
        .as_ref()
        .and_then(|attachment| attachment.inline_definition())
        .ok_or("Demo 内联行为缺失")?)
}
fn name(key: &str) -> SemanticName {
    key.parse().expect("static Demo semantic key")
}
fn arguments(values: &[(&str, SemanticValue)]) -> BTreeMap<SemanticName, SemanticValue> {
    values
        .iter()
        .map(|(key, value)| (name(key), value.clone()))
        .collect()
}
async fn action(
    port: &dyn ProjectSessionPort,
    scene: AssetId,
    source: &AuthorScene,
    target: SemanticRef,
    operation: &str,
    arguments: BTreeMap<SemanticName, SemanticValue>,
) -> Result<()> {
    let prepared = port
        .prepare_command(
            ProjectCommand::ApplySemanticAction {
                asset: scene,
                request: SemanticActionRequest {
                    request_id: SystemIdGenerator.generate(),
                    target,
                    operation: name(operation),
                    arguments,
                    expected_revision: Some(source.revision),
                    dry_run: false,
                },
            },
            "编辑声音 Demo 蓝图".into(),
            source.project_revision,
        )
        .await?;
    applied(port.apply_prepared(prepared).await?)?;
    Ok(())
}
async fn graph_action(
    port: &dyn ProjectSessionPort,
    scene: AssetId,
    graph: GraphId,
    operation: &str,
    arguments: BTreeMap<SemanticName, SemanticValue>,
) -> Result<NodeId> {
    let source = author(port, scene).await?;
    let definition = definition(&source)?;
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph,
    };
    let before = definition
        .graph(graph)
        .ok_or("Demo 图缺失")?
        .nodes
        .iter()
        .map(|node| node.id)
        .collect::<BTreeSet<_>>();
    action(
        port,
        scene,
        &source,
        blueprint_editor::graph_semantic_ref(scene.into_raw(), target),
        operation,
        arguments,
    )
    .await?;
    new_node(port, scene, graph, &before).await
}
async fn new_node(
    port: &dyn ProjectSessionPort,
    scene: AssetId,
    graph: GraphId,
    before: &BTreeSet<NodeId>,
) -> Result<NodeId> {
    let source = author(port, scene).await?;
    let added = definition(&source)?
        .graph(graph)
        .ok_or("Demo 图缺失")?
        .nodes
        .iter()
        .filter(|node| !before.contains(&node.id))
        .map(|node| node.id)
        .collect::<Vec<_>>();
    if added.len() != 1 {
        return Err("Demo 蓝图操作未创建唯一节点".into());
    }
    Ok(added[0])
}
async fn planned_edit(
    port: &dyn ProjectSessionPort,
    scene: AssetId,
    graph: GraphId,
    edit: BlueprintEditKind,
) -> Result<()> {
    let source = author(port, scene).await?;
    let definition = definition(&source)?;
    let data = definition.graph(graph).ok_or("Demo 图缺失")?;
    let editor = BlueprintEditor::from_graph_data(data)?;
    let plan = BlueprintAuthorPlan::from_kind_for_graph(
        scene,
        GraphTarget::Definition {
            definition: definition.id,
            graph,
        },
        &editor,
        edit,
    )
    .map_err(|error| format!("Demo 图规划失败：{error:?}"))?
    .ok_or("Demo 图操作没有产生计划")?;
    action(
        port,
        scene,
        &source,
        plan.target,
        plan.operation,
        plan.arguments,
    )
    .await
}
async fn create_node(
    port: &dyn ProjectSessionPort,
    scene: AssetId,
    graph: GraphId,
    template: NodeTemplate,
    position: [f32; 2],
) -> Result<NodeId> {
    let source = author(port, scene).await?;
    let before = definition(&source)?
        .graph(graph)
        .ok_or("Demo 图缺失")?
        .nodes
        .iter()
        .map(|node| node.id)
        .collect::<BTreeSet<_>>();
    planned_edit(
        port,
        scene,
        graph,
        BlueprintEditKind::Create {
            template,
            position: math::Vec2::new(position[0], position[1]),
        },
    )
    .await?;
    new_node(port, scene, graph, &before).await
}
async fn property(
    port: &dyn ProjectSessionPort,
    scene: AssetId,
    graph: GraphId,
    node: NodeId,
    key: &str,
    value: SemanticValue,
) -> Result<()> {
    planned_edit(
        port,
        scene,
        graph,
        BlueprintEditKind::SetProperty {
            node,
            name: key.into(),
            value,
        },
    )
    .await
}
fn pin(
    definition: &BlueprintDefinition,
    graph: GraphId,
    node: NodeId,
    key: &str,
) -> Result<BlueprintPinId> {
    let node = definition
        .graph(graph)
        .and_then(|graph| graph.nodes.iter().find(|value| value.id == node))
        .ok_or("Demo 节点缺失")?;
    for index in 0..node.pin_count() {
        let Some(pin) = node.pin(index) else { continue };
        if pin.id == key
            || pin.label == key
            || (key == "out" && node.pin_count() == 1 && pin.id == "value")
        {
            return Ok(node.pins[index]);
        }
    }
    Err(format!("Demo 节点 {:?} 缺少引脚 {key}", node.template).into())
}
async fn connect(
    port: &dyn ProjectSessionPort,
    scene: AssetId,
    graph: GraphId,
    from: NodeId,
    output: &str,
    to: NodeId,
    input: &str,
) -> Result<()> {
    let source = author(port, scene).await?;
    let definition = definition(&source)?;
    let from_pin = pin(definition, graph, from, output)?;
    let to_pin = pin(definition, graph, to, input)?;
    planned_edit(
        port,
        scene,
        graph,
        BlueprintEditKind::Connect {
            from_node: from,
            from_pin,
            to_node: to,
            to_pin,
        },
    )
    .await
}
async fn author_demo_graph(
    port: &dyn ProjectSessionPort,
    scene: AssetId,
    entity: SceneEntityId,
    component: SceneComponentId,
) -> Result<()> {
    let source = author(port, scene).await?;
    action(
        port,
        scene,
        &source,
        blueprint_editor::behavior::behavior_owner_ref(scene.into_raw()),
        "behavior.event_handler_ensure",
        arguments(&[(
            "behavior.host_event",
            SemanticValue::Text("scene.ready".into()),
        )]),
    )
    .await?;
    let source = author(port, scene).await?;
    let ready = definition(&source)?
        .handlers
        .iter()
        .find(|handler| handler.host_event == "scene.ready" && handler.target.is_none())
        .ok_or("Demo Scene ready 入口缺失")?;
    let graph = ready.graph;
    let ready_entry = ready.entry;
    let target = scene_editor::component_ref(scene, entity, component);
    let get_source = graph_action(
        port,
        scene,
        graph,
        "behavior.local_reference_create",
        arguments(&[
            ("behavior.name", SemanticValue::Text("3D Bell".into())),
            (
                "behavior.target",
                SemanticValue::Reference(Box::new(target.clone())),
            ),
            ("blueprint.position_x", SemanticValue::Number(40.)),
            ("blueprint.position_y", SemanticValue::Number(230.)),
        ]),
    )
    .await?;
    let play = graph_action(
        port,
        scene,
        graph,
        "behavior.host_node_create",
        arguments(&[
            (
                "behavior.operation",
                SemanticValue::Text("audio.play_one_shot".into()),
            ),
            ("blueprint.position_x", SemanticValue::Number(330.)),
            ("blueprint.position_y", SemanticValue::Number(40.)),
        ]),
    )
    .await?;
    connect(port, scene, graph, ready_entry, "then", play, "exec").await?;
    connect(port, scene, graph, get_source, "out", play, "target").await?;
    let source = author(port, scene).await?;
    action(
        port,
        scene,
        &source,
        blueprint_editor::behavior::behavior_owner_ref(scene.into_raw()),
        "behavior.event_handler_ensure",
        arguments(&[
            (
                "behavior.host_event",
                SemanticValue::Text("audio.ended".into()),
            ),
            (
                "behavior.target",
                SemanticValue::Reference(Box::new(target)),
            ),
        ]),
    )
    .await?;
    let source = author(port, scene).await?;
    let ended = definition(&source)?
        .handlers
        .iter()
        .find(|handler| handler.host_event == "audio.ended")
        .ok_or("Demo audio.ended 入口缺失")?;
    let ended_entry = ended.entry;
    if ended.graph != graph {
        return Err("Demo 事件未共享主事件画布".into());
    }
    let formatter = create_node(port, scene, graph, NodeTemplate::FormatText, [330., 460.]).await?;
    property(
        port,
        scene,
        graph,
        formatter,
        "blueprint.arguments",
        SemanticValue::Number(2.),
    )
    .await?;
    property(
        port,
        scene,
        graph,
        formatter,
        "blueprint.value",
        SemanticValue::Text("audio.ended · serial={0} · reason={1}".into()),
    )
    .await?;
    let print = create_node(port, scene, graph, NodeTemplate::PrintString, [650., 460.]).await?;
    property(
        port,
        scene,
        graph,
        print,
        "blueprint.print_to_screen",
        SemanticValue::Bool(false),
    )
    .await?;
    connect(port, scene, graph, ended_entry, "serial", formatter, "arg0").await?;
    connect(port, scene, graph, ended_entry, "reason", formatter, "arg1").await?;
    connect(port, scene, graph, formatter, "out", print, "value").await?;
    connect(port, scene, graph, ended_entry, "then", print, "exec").await?;
    Ok(())
}
async fn load(port: &dyn ProjectSessionPort, scene: AssetId) -> Result<SceneResourceSnapshot> {
    Ok(SceneResourceSnapshot::load(
        port,
        scene,
        scene_editor::SceneSnapshotRequest {
            project: port.manifest().project_id,
            revision: revision(port)?,
            limits: SceneSnapshotLimits::default(),
            context: OperationContext::default(),
        },
        None,
    )
    .await?)
}
fn verify_demo(
    snapshot: &SceneResourceSnapshot,
    bell: SceneEntityId,
    music: SceneEntityId,
    camera: SceneComponentId,
    listener: SceneComponentId,
    bell_bytes: &[u8],
    music_bytes: &[u8],
) -> Result<()> {
    let scene = &snapshot.scene;
    if snapshot.author_dirty
        || snapshot.projection.draws.len() != 2
        || snapshot.audios.len() != 2
        || scene.main_camera != Some(camera)
        || scene.main_audio_listener != Some(listener)
        || !scene.entities.contains_key(&bell)
        || !scene.entities.contains_key(&music)
        || scene.components.get(&camera).map(|value| value.entity)
            != scene.components.get(&listener).map(|value| value.entity)
        || !snapshot
            .audios
            .values()
            .any(|bytes| bytes.as_ref() == bell_bytes)
        || !snapshot
            .audios
            .values()
            .any(|bytes| bytes.as_ref() == music_bytes)
    {
        return Err("声音 Demo 保存／重开读取不完整".into());
    }
    let definition = scene
        .attachment
        .as_ref()
        .and_then(|attachment| attachment.inline_definition())
        .ok_or("Demo 内联行为缺失")?;
    if !definition.handlers.iter().any(|handler| handler.host_event == "scene.ready")
        || !definition.handlers.iter().any(|handler| handler.host_event == "audio.ended")
        || !definition.graphs.iter().flat_map(|graph| &graph.data.nodes).any(|node| matches!(&node.property, blueprint_editor::NodeProperty::HostCall(call) if call.operation == Some(blueprint::HostOperation::AudioPlayOneShot)))
    { return Err("Demo 播放或结束输出图缺失".into()); }
    Ok(())
}

fn bell_wav() -> Vec<u8> {
    wav(1, 0.65, |frame, _| {
        let t = frame as f64 / SAMPLE_RATE as f64;
        let attack = (t / 0.004).min(1.);
        let tail = ((0.65 - t) / 0.03).clamp(0., 1.);
        let tone = (std::f64::consts::TAU * 880. * t).sin()
            + 0.35 * (std::f64::consts::TAU * 1760. * t).sin();
        0.32 * attack * tail * (-7. * t).exp() * tone
    })
}
fn music_wav() -> Vec<u8> {
    let melody = [
        261.6256, 329.6276, 391.9954, 523.2511, 391.9954, 329.6276, 293.6648, 329.6276,
    ];
    wav(2, 4., |frame, channel| {
        let t = frame as f64 / SAMPLE_RATE as f64;
        let step = ((t / 0.5) as usize).min(7);
        let local = t % 0.5;
        let envelope = (local / 0.02).min(1.) * ((0.5 - local) / 0.05).clamp(0., 1.);
        let edge = (t / 0.03).min(1.) * ((4. - t) / 0.03).clamp(0., 1.);
        let melody = (std::f64::consts::TAU * melody[step] * t).sin();
        let harmony =
            (std::f64::consts::TAU * if channel == 0 { 130.8128 } else { 195.9977 } * t).sin();
        edge * (0.20 * envelope * melody + 0.05 * harmony)
    })
}
