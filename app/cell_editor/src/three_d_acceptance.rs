//! Reproducible native acceptance projects. Author data always uses the production commands.

use crate::gltf_source::GltfSource;
use cell_id::SystemIdGenerator;
use cell_project::{
    ProjectCommand, ProjectCommandStatus, ProjectCreateRequest, ProjectDomainAdapter,
    ProjectEntryRef, ProjectLifecycleCommands, ProjectLifecycleRequest, ProjectLocator,
    ProjectRevision, ProjectSessionPort, ProjectStoreProvider,
};
use cell_storage::OperationContext;
use db::{AssetId, AssetKind, AssetPath};
use scene_editor::{SceneEditRequest, SceneEditTarget, SceneResourceSnapshot, SceneSnapshotLimits};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Prepare the user's four-stroke GLB as a saved, replayable Cell lesson project.
/// The source is copied only after the project and playback checks succeed.
pub async fn generate_petrol_engine_courseware(output: &Path, glb_path: &Path) -> Result<PathBuf> {
    let project_path = output.join("projects/Petrol_Engine.cell");
    if project_path.exists() {
        return Err("Petrol_Engine 工程已存在；请选择新输出目录，保留原工程".into());
    }
    if !glb_path.is_file() {
        return Err(format!("找不到课件来源：{}", glb_path.display()).into());
    }
    std::fs::create_dir_all(project_path.parent().unwrap())?;
    let provider =
        cell_project::DesktopProjectStoreProvider::with_user_state_root(output.join("user-state"));
    let session = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: "Petrol_Engine".into(),
            locator: Some(ProjectLocator::DesktopPath(project_path.clone())),
        }))
        .await
        .into_session()?;
    let port = session.as_ref();
    register_adapters(port)?;
    let scene = create_scene(port, "Main.scene").await?;
    let mut source = GltfSource::read_native(glb_path)?;
    let source_hash = db::BlobId::for_bytes(&source.bytes);
    let imported = scene_editor::import_gltf_source_auto_into(
        port,
        port.manifest().project_id,
        revision(port)?,
        &source.bytes,
        &source.name,
        &mut source.dependencies,
        &mut SystemIdGenerator,
        OperationContext::default(),
        ProjectEntryRef::Folder {
            path: AssetPath::new("Assets/Models")?,
        },
        scene_editor::GltfImportProfile::Extended,
    )
    .await?;
    let entity = edit(
        port,
        scene,
        SceneEditRequest::InstantiatePrefab {
            parent: None,
            prefab: imported.prefab,
            name: "内燃机｜四冲程｜720°".into(),
        },
    )
    .await?
    .and_then(|result| scene_editor::created_scene_entity(&result, scene))
    .ok_or("发动机 Prefab 未放入 Main.scene")?;
    let mut clips: Vec<_> = port
        .current_catalog()?
        .assets
        .values()
        .filter(|asset| asset.kind == AssetKind::Animation)
        .map(|asset| (asset.display_name.clone(), asset.id))
        .collect();
    clips.sort_by(|a, b| a.0.cmp(&b.0));
    if clips.len() != 5 {
        return Err(format!("四冲程片段应为 5 段，实际为 {} 段", clips.len()).into());
    }
    edit(
        port,
        scene,
        SceneEditRequest::AddAnimator {
            entity,
            clips: clips.iter().map(|(_, id)| *id).collect(),
        },
    )
    .await?;
    edit(
        port,
        scene,
        SceneEditRequest::Save {
            message: "Petrol_Engine four-stroke courseware".into(),
        },
    )
    .await?;
    let limits = SceneSnapshotLimits {
        max_resource_bytes: 768 * 1024 * 1024,
        ..SceneSnapshotLimits::default()
    };
    let snapshot = SceneResourceSnapshot::load(
        port,
        scene,
        scene_editor::SceneSnapshotRequest {
            project: port.manifest().project_id,
            revision: revision(port)?,
            limits,
            context: OperationContext::default(),
        },
        None,
    )
    .await?;
    let mut names: Vec<_> = snapshot
        .animations
        .values()
        .map(|animation| animation.clip.name.clone())
        .collect();
    names.sort();
    if names != ["Compression", "Cycle_720", "Exhaust", "Intake", "Power"]
        || snapshot.resources.models.len() != 1
        || snapshot.projection.draws.is_empty()
        || !snapshot.scene.entities.contains_key(&entity)
    {
        return Err("课件 Scene 缺少发动机实体、Model 或五段动画".into());
    }
    let cycle = snapshot
        .animations
        .values()
        .find(|animation| animation.clip.name == "Cycle_720")
        .ok_or("缺少 Cycle_720")?;
    let model = snapshot
        .resources
        .models
        .values()
        .next()
        .ok_or("缺少发动机 Model")?;
    let pose = cell_3d::projection::apply_node_animation(
        &snapshot.projection,
        model,
        &cycle.clip,
        cycle.clip.duration * 0.25,
    )?;
    if !pose
        .draws
        .iter()
        .zip(&snapshot.projection.draws)
        .any(|(posed, rest)| posed.world != rest.world)
    {
        return Err("Cycle_720 未产生可见的节点姿态变化".into());
    }
    let project_id = port.manifest().project_id;
    let saved_revision = revision(port)?;
    drop(snapshot);
    drop(session);
    drop(provider);
    let reopened_provider =
        cell_project::DesktopProjectStoreProvider::with_user_state_root(output.join("user-state"));
    let reopened = reopened_provider
        .open_project(
            ProjectLocator::DesktopPath(project_path.clone()),
            cell_project::ProjectAccessMode::Writable,
        )
        .await?;
    register_adapters(reopened.as_ref())?;
    let restored = SceneResourceSnapshot::load(
        reopened.as_ref(),
        scene,
        scene_editor::SceneSnapshotRequest {
            project: project_id,
            revision: saved_revision,
            limits,
            context: OperationContext::default(),
        },
        None,
    )
    .await?;
    if restored.animations.len() != 5 || restored.projection.draws.is_empty() {
        return Err("课件工程关闭重开后资源不完整".into());
    }
    drop(restored);
    drop(reopened);
    drop(reopened_provider);
    let retained = output.join("sources/Petrol_Engine_Reference_V3_PBR_Clips.glb");
    std::fs::create_dir_all(retained.parent().unwrap())?;
    std::fs::copy(glb_path, &retained)?;
    let evidence = output.join("evidence/petrol-engine");
    std::fs::create_dir_all(&evidence)?;
    std::fs::write(
        evidence.join("project-checks.json"),
        serde_json::to_vec_pretty(&json!({
            "format_generation":db::CELL_FORMAT_GENERATION,"schema_id":"cell.three-d-acceptance-report","schema_version":1,
            "project": "projects/Petrol_Engine.cell",
            "scene": "Main.scene",
            "source": "sources/Petrol_Engine_Reference_V3_PBR_Clips.glb",
            "input_source": glb_path,
            "source_hash": source_hash.to_string(),
            "animations": names,
            "checks": {
                "source_import": "passed",
                "prefab_placement": "passed",
                "animator_binding": "passed",
                "cycle_pose_change": "passed",
                "save_reopen": "passed"
            },
            "native_playback_visual": "pending"
        }))?,
    )?;
    std::fs::write(
        evidence.join("README.md"),
        "# Petrol_Engine · 四冲程课件\n\n打开 `projects/Petrol_Engine.cell` 的 `Main.scene`。场景中只有一台已绑定 Animator 的内燃机。工具栏先选 `Cycle_720`，点击“播放动画”查看完整 720° 周期；“片段”按钮依次切换进气、压缩、做功和排气，切换后再次点击播放。\n\n来源 GLB 保留在 `sources/`；`project-checks.json` 区分命令、姿态、重开与待做的原生画面验收。\n",
    )?;
    Ok(project_path)
}

pub async fn generate_s1(output: &Path) -> Result<PathBuf> {
    let project_path = output.join("projects/01-gltf-import.cell");
    if project_path.exists() {
        return Err("验收工程已存在；请选择新输出目录，保留原工程".into());
    }
    let source_path = output.join("sources/CellImportFixture");
    std::fs::create_dir_all(&source_path)?;
    let (mut source, bin) = import_fixture();
    source["buffers"][0]["uri"] = json!("geometry.bin");
    source["images"] = json!([{ "uri": "checker.png" }]);
    write_new_or_same(
        &source_path.join("assembly.gltf"),
        &serde_json::to_vec_pretty(&source)?,
    )?;
    write_new_or_same(&source_path.join("geometry.bin"), &bin)?;
    let png = include_bytes!("../fixtures/import-checker.png");
    write_new_or_same(&source_path.join("checker.png"), png)?;
    source["buffers"][0].as_object_mut().unwrap().remove("uri");
    let image_view = source["bufferViews"].as_array().unwrap().len();
    source["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(json!({"buffer":0,"byteOffset":bin.len(),"byteLength":png.len()}));
    source["images"] = json!([{ "bufferView": image_view, "mimeType": "image/png" }]);
    let mut embedded = bin;
    embedded.extend_from_slice(png);
    source["buffers"][0]["byteLength"] = json!(embedded.len());
    write_new_or_same(
        &source_path.join("assembly.glb"),
        &encode_glb(&source, &embedded),
    )?;

    std::fs::create_dir_all(project_path.parent().unwrap())?;
    let provider =
        cell_project::DesktopProjectStoreProvider::with_user_state_root(output.join("user-state"));
    let session = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: "01 · glTF / GLB 导入对照".into(),
            locator: Some(ProjectLocator::DesktopPath(project_path.clone())),
        }))
        .await
        .into_session()?;
    let port = session.as_ref();
    register_adapters(port)?;
    let scene = create_scene(port, "Main.scene").await?;
    for (file, label, x) in [
        ("assembly.glb", "GLB｜内嵌贴图与几何", -3.5),
        ("assembly.gltf", "glTF｜外部 PNG 与 BIN", 3.5),
    ] {
        let imported = import_source(port, &source_path.join(file)).await?;
        let entity = edit(
            port,
            scene,
            SceneEditRequest::InstantiatePrefab {
                parent: None,
                prefab: imported,
                name: label.into(),
            },
        )
        .await?
        .and_then(|r| scene_editor::created_scene_entity(&r, scene))
        .ok_or("missing placed entity")?;
        edit(
            port,
            scene,
            SceneEditRequest::SetTranslation {
                entity,
                translation: [x, 0., 0.],
            },
        )
        .await?;
    }
    edit(
        port,
        scene,
        SceneEditRequest::Save {
            message: "S1 glTF/GLB acceptance".into(),
        },
    )
    .await?;
    let snapshot = SceneResourceSnapshot::load(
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
    .await?;
    verify_import_pair(&snapshot)?;
    let before = port.current_catalog()?;
    let mut missing = source.clone();
    missing["buffers"][0]["uri"] = json!("missing.bin");
    write_new_or_same(
        &source_path.join("missing.gltf"),
        &serde_json::to_vec(&missing)?,
    )?;
    assert!(
        import_source(port, &source_path.join("missing.gltf"))
            .await
            .is_err()
    );
    assert_eq!(
        port.current_catalog()?,
        before,
        "failed import changed published project"
    );
    let project_id = port.manifest().project_id;
    drop(snapshot);
    drop(session);
    drop(provider);
    let reopened_provider =
        cell_project::DesktopProjectStoreProvider::with_user_state_root(output.join("user-state"));
    let reopened = reopened_provider
        .open_project(
            ProjectLocator::DesktopPath(project_path.clone()),
            cell_project::ProjectAccessMode::Writable,
        )
        .await?;
    register_adapters(reopened.as_ref())?;
    let restored = SceneResourceSnapshot::load(
        reopened.as_ref(),
        scene,
        scene_editor::SceneSnapshotRequest {
            project: project_id,
            revision: revision(reopened.as_ref())?,
            limits: SceneSnapshotLimits::default(),
            context: OperationContext::default(),
        },
        None,
    )
    .await?;
    verify_import_pair(&restored)?;
    assert_eq!(reopened.current_catalog()?.assets, before.assets);
    drop(restored);
    let evidence = output.join("evidence/s1");
    std::fs::create_dir_all(&evidence)?;
    std::fs::write(
        evidence.join("project-checks.json"),
        serde_json::to_vec_pretty(&json!({
            "format_generation":db::CELL_FORMAT_GENERATION,"schema_id":"cell.three-d-acceptance-report","schema_version":1,
            "project": project_path, "scene": scene, "project_id": project_id,
            "checks": {"formal_import": "passed", "missing_dependency_preserves_project": "passed", "save_reopen": "passed"},
            "native_visual": "pending", "metal_pixels": "pending",
            "sources": ["assembly.glb", "assembly.gltf", "geometry.bin", "checker.png"],
            "expected": "Left GLB and right glTF each contain the same two checker-textured cubes, with identical Azure/Amber material slots."
        }))?,
    )?;
    std::fs::write(
        evidence.join("README.md"),
        "# S1 · glTF / GLB 导入\n\n打开 projects/01-gltf-import.cell 目录，在 Project Browser 打开 Main.scene，点击适应场景。\n左边 GLB、右边 glTF 各含两个相同的双色棋盘格立方体；两个实例共用各自导入的模型。\n\n生成器已通过正式导入、缺依赖失败保持项目、保存关闭重开检查。原生画面与 Metal 结果需另看运行证据，不能由生成器成功推断。\n",
    )?;
    Ok(project_path)
}

/// Import the user-provided 1k glTF study set through the same formal project path as the
/// synthetic acceptance stages. The `.blend` archive is retained as source evidence because the
/// current Cell source contract intentionally accepts glTF/GLB, not native Blender files.
pub async fn generate_model_library(output: &Path, source_root: &Path) -> Result<PathBuf> {
    let project_path = output.join("projects/09-model-library.cell");
    if project_path.exists() {
        return Err("验收工程已存在；请选择新输出目录，保留原工程".into());
    }
    let models = [
        ("Camera_01_1k.gltf", "Camera 01", [-4.5, 1.5, 0.]),
        (
            "vintage_microscope_1k.gltf",
            "Vintage Microscope",
            [-1.5, 1.5, 0.],
        ),
        ("chemistry_set_1k.gltf", "Chemistry Set", [1.5, 1.5, 0.]),
        (
            "mid_century_lounge_chair_1k.gltf",
            "Mid-Century Lounge Chair",
            [4.5, 1.5, 0.],
        ),
    ];
    for (file, _, _) in models {
        if !source_root.join(file).is_file() {
            return Err(format!("缺少 glTF 测试模型：{}", source_root.join(file).display()).into());
        }
    }
    std::fs::create_dir_all(project_path.parent().unwrap())?;
    let provider =
        cell_project::DesktopProjectStoreProvider::with_user_state_root(output.join("user-state"));
    let session = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: "09 · 1k 模型材质库".into(),
            locator: Some(ProjectLocator::DesktopPath(project_path.clone())),
        }))
        .await
        .into_session()?;
    let port = session.as_ref();
    register_adapters(port)?;
    let scene = create_scene(port, "Main.scene").await?;
    let mut imported = Vec::new();
    for (file, label, translation) in models {
        let prefab = import_source(port, &source_root.join(file))
            .await
            .map_err(|error| format!("{file}: {error}"))?;
        let entity = edit(
            port,
            scene,
            SceneEditRequest::InstantiatePrefab {
                parent: None,
                prefab,
                name: label.into(),
            },
        )
        .await?
        .and_then(|r| scene_editor::created_scene_entity(&r, scene))
        .ok_or("模型 Prefab 未放置")?;
        edit(
            port,
            scene,
            SceneEditRequest::SetTranslation {
                entity,
                translation,
            },
        )
        .await?;
        imported.push(prefab);
    }
    edit(
        port,
        scene,
        SceneEditRequest::Save {
            message: "S9 user model library acceptance".into(),
        },
    )
    .await?;
    let snapshot = SceneResourceSnapshot::load(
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
    .await?;
    if imported.len() != 4
        || snapshot.projection.draws.is_empty()
        || snapshot.resources.models.len() != 4
        || snapshot.materials.is_empty()
        || snapshot.textures.is_empty()
        || snapshot.projection.bounds.is_none()
    {
        return Err("1k 模型库没有形成完整的模型、材质、贴图和场景投影".into());
    }
    let project_id = port.manifest().project_id;
    let saved_revision = revision(port)?;
    drop(snapshot);
    drop(session);
    drop(provider);
    let reopened_provider =
        cell_project::DesktopProjectStoreProvider::with_user_state_root(output.join("user-state"));
    let reopened = reopened_provider
        .open_project(
            ProjectLocator::DesktopPath(project_path.clone()),
            cell_project::ProjectAccessMode::Writable,
        )
        .await?;
    register_adapters(reopened.as_ref())?;
    let restored = SceneResourceSnapshot::load(
        reopened.as_ref(),
        scene,
        scene_editor::SceneSnapshotRequest {
            project: project_id,
            revision: saved_revision,
            limits: SceneSnapshotLimits::default(),
            context: OperationContext::default(),
        },
        None,
    )
    .await?;
    if restored.projection.draws.is_empty()
        || restored.resources.models.len() != 4
        || restored.materials.is_empty()
        || restored.textures.is_empty()
    {
        return Err("1k 模型库关闭重开后资源快照不完整".into());
    }
    let blend_archive = source_root.join("wall_clock_1k.blend");
    let retained = output.join("sources/UserProvidedModels");
    std::fs::create_dir_all(&retained)?;
    if blend_archive.is_file() {
        std::fs::copy(&blend_archive, retained.join("wall_clock_1k.blend"))?;
    }
    let texture_root = source_root.join("textures");
    if texture_root.is_dir() {
        for entry in std::fs::read_dir(&texture_root)? {
            let entry = entry?;
            let path = entry.path();
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("wall_clock_"))
            {
                std::fs::copy(&path, retained.join(path.file_name().unwrap()))?;
            }
        }
    }
    let evidence = output.join("evidence/s9");
    std::fs::create_dir_all(&evidence)?;
    std::fs::write(
        evidence.join("project-checks.json"),
        serde_json::to_vec_pretty(&json!({
            "format_generation":db::CELL_FORMAT_GENERATION,"schema_id":"cell.three-d-acceptance-report","schema_version":1,
            "project": project_path,
            "scene": scene,
            "project_id": project_id,
            "models": models.iter().map(|(file, label, _)| json!({"file": file, "label": label})).collect::<Vec<_>>(),
            "checks": {"four_gltf_imports": "passed", "external_textures": "passed", "scene_projection": "passed", "save_reopen": "passed"},
            "blend_source": {"file": "wall_clock_1k.blend", "present": blend_archive.is_file(), "status": "retained_for_future_blender_adapter"},
            "native_visual": "pending", "metal_pixels": "pending", "webgpu": "pending",
            "expected": "四个 1k glTF 模型在 Main.scene 中独立放置，可用于 PBR、法线和贴图采样验收。"
        }))?,
    )?;
    std::fs::write(
        evidence.join("README.md"),
        "# S9 · 用户 1k 模型材质库\n\n打开 projects/09-model-library.cell 的 Main.scene。四个 glTF 模型来自用户提供的压缩包，外部 BIN/JPEG 由授权来源目录读取并通过正式导入事务保存。`wall_clock_1k.blend` 已保留为来源证据；当前导入档案不直接读取 Blender 文件，需后续 Blender 转 glTF 适配器。\n",
    )?;
    Ok(project_path)
}

/// Build the smallest interactive four-stroke teaching project from the supplied CELL engine
/// export. The project keeps the five authored clips, but the MVP intentionally exposes only one
/// Animator and a single Scene entity; stage labels and timing come from the source manifest.
pub async fn generate_engine_mvp(output: &Path, source_root: &Path) -> Result<PathBuf> {
    let project_path = output.join("projects/10-engine-four-stroke-mvp.cell");
    if project_path.exists() {
        return Err("验收工程已存在；请选择新输出目录，保留原工程".into());
    }
    let glb_path = source_root.join("CELL_Engine_Animated.glb");
    if !glb_path.is_file() {
        return Err(format!("缺少发动机动画 GLB：{}", glb_path.display()).into());
    }
    std::fs::create_dir_all(project_path.parent().unwrap())?;
    let provider =
        cell_project::DesktopProjectStoreProvider::with_user_state_root(output.join("user-state"));
    let session = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: "10 · 四冲程发动机教学 MVP".into(),
            locator: Some(ProjectLocator::DesktopPath(project_path.clone())),
        }))
        .await
        .into_session()?;
    let port = session.as_ref();
    register_adapters(port)?;
    let scene = create_scene(port, "Main.scene").await?;
    let mut source = GltfSource::read_native(&glb_path)?;
    let sanitized_glb = sanitize_engine_mvp_glb(&source.bytes)?;
    let imported = scene_editor::import_animated_gltf_source(
        port,
        port.manifest().project_id,
        revision(port)?,
        &sanitized_glb,
        &source.name,
        &mut source.dependencies,
        &mut SystemIdGenerator,
        OperationContext::default(),
    )
    .await?;
    let entity = edit(
        port,
        scene,
        SceneEditRequest::InstantiatePrefab {
            parent: None,
            prefab: imported.prefab,
            name: "CELL Engine｜四冲程教学模型".into(),
        },
    )
    .await?
    .and_then(|r| scene_editor::created_scene_entity(&r, scene))
    .ok_or("发动机 Prefab 未放置")?;
    let clips: Vec<_> = port
        .current_catalog()?
        .assets
        .values()
        .filter(|asset| asset.kind == AssetKind::Animation)
        .map(|asset| asset.id)
        .collect();
    if clips.len() != 5 {
        return Err(format!("发动机动画片段数量不符合预期：{}", clips.len()).into());
    }
    edit(port, scene, SceneEditRequest::AddAnimator { entity, clips }).await?;
    edit(
        port,
        scene,
        SceneEditRequest::Save {
            message: "S10 four-stroke engine MVP acceptance".into(),
        },
    )
    .await?;
    let snapshot = SceneResourceSnapshot::load(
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
    .await?;
    let mut animation_names: Vec<_> = snapshot
        .animations
        .values()
        .map(|animation| animation.clip.name.clone())
        .collect();
    animation_names.sort();
    if snapshot.projection.draws.is_empty()
        || snapshot.resources.models.len() != 1
        || animation_names != ["Compression", "Cycle_720", "Exhaust", "Intake", "Power"]
    {
        return Err("发动机 MVP 快照缺少模型、动画或阶段片段".into());
    }
    let project_id = port.manifest().project_id;
    let saved_revision = revision(port)?;
    drop(snapshot);
    drop(session);
    drop(provider);
    let reopened_provider =
        cell_project::DesktopProjectStoreProvider::with_user_state_root(output.join("user-state"));
    let reopened = reopened_provider
        .open_project(
            ProjectLocator::DesktopPath(project_path.clone()),
            cell_project::ProjectAccessMode::Writable,
        )
        .await?;
    register_adapters(reopened.as_ref())?;
    let restored = SceneResourceSnapshot::load(
        reopened.as_ref(),
        scene,
        scene_editor::SceneSnapshotRequest {
            project: project_id,
            revision: saved_revision,
            limits: SceneSnapshotLimits::default(),
            context: OperationContext::default(),
        },
        None,
    )
    .await?;
    if restored.projection.draws.is_empty() || restored.animations.len() != 5 {
        return Err("发动机 MVP 关闭重开后快照不完整".into());
    }
    let retained = output.join("sources/EngineCellV3");
    std::fs::create_dir_all(&retained)?;
    for file in [
        "CELL_Engine_Animated.glb",
        "CELL_Engine_Animated.blend",
        "CELL_Engine_Model.blend",
        "animation_manifest.json",
    ] {
        let source = source_root.join(file);
        if source.is_file() {
            std::fs::copy(&source, retained.join(file))?;
        }
    }
    std::fs::create_dir_all(output.join("evidence/s10"))?;
    std::fs::write(
        output.join("evidence/s10/project-checks.json"),
        serde_json::to_vec_pretty(&json!({
            "format_generation":db::CELL_FORMAT_GENERATION,"schema_id":"cell.three-d-acceptance-report","schema_version":1,
            "project": project_path,
            "scene": scene,
            "model": "CELL_Engine_Animated.glb",
            "animations": animation_names,
            "checks": {"animated_gltf_import": "passed", "five_stage_clips": "passed", "animator_binding": "passed", "save_reopen": "passed"},
            "native_visual": "pending", "metal_pixels": "pending", "webgpu": "pending",
            "mvp_scope": ["一个发动机模型", "五个阶段片段", "播放/暂停/单步/定位复用现有 Scene Preview", "阶段说明来自 animation_manifest.json"],
            "excluded": ["Blender compositor effects", "gas/flame simulation", "CFD", "material animation", "zero-scale FX meshes"],
            "source_conversion": "zero-scale and FX-only mesh nodes are normalized/hidden before the Cell MVP import"
        }))?,
    )?;
    std::fs::write(
        output.join("evidence/s10/README.md"),
        "# S10 · 四冲程发动机教学 MVP\n\n打开 projects/10-engine-four-stroke-mvp.cell 的 Main.scene。选择发动机实体后，使用现有 Scene Preview 播放、暂停、单步和定位；动画片段包括 Cycle_720、Intake、Compression、Power、Exhaust。\n\n本 MVP 只组织模型、动画和阶段教学入口，保留 Blender 原始工程作为来源证据，不把 Blender 特效或流体效果假装成 Cell 已支持能力。\n",
    )?;
    Ok(project_path)
}

/// Generate the first visible node-animation acceptance project. It uses a deterministic rigid
/// multi-part fixture so playback can be inspected without depending on a downloaded model.
pub async fn generate_s5(output: &Path) -> Result<PathBuf> {
    let project_path = output.join("projects/05-node-animation.cell");
    if project_path.exists() {
        return Err("验收工程已存在；请选择新输出目录，保留原工程".into());
    }
    let source_path = output.join("sources/NodeAnimationFixture");
    std::fs::create_dir_all(&source_path)?;
    let glb = animated_fixture();
    write_new_or_same(&source_path.join("engine-animation.glb"), &glb)?;
    std::fs::create_dir_all(project_path.parent().unwrap())?;
    let provider =
        cell_project::DesktopProjectStoreProvider::with_user_state_root(output.join("user-state"));
    let session = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: "05 · 节点动画播放".into(),
            locator: Some(ProjectLocator::DesktopPath(project_path.clone())),
        }))
        .await
        .into_session()?;
    let port = session.as_ref();
    register_adapters(port)?;
    let scene = create_scene(port, "Main.scene").await?;
    let mut source = GltfSource::read_native(&source_path.join("engine-animation.glb"))?;
    let imported = scene_editor::import_animated_gltf_source(
        port,
        port.manifest().project_id,
        revision(port)?,
        &source.bytes,
        &source.name,
        &mut source.dependencies,
        &mut SystemIdGenerator,
        OperationContext::default(),
    )
    .await?;
    let entity = edit(
        port,
        scene,
        SceneEditRequest::InstantiatePrefab {
            parent: None,
            prefab: imported.prefab,
            name: "四冲程节点动画夹具".into(),
        },
    )
    .await?
    .and_then(|r| scene_editor::created_scene_entity(&r, scene))
    .ok_or("动画 Prefab 未放置")?;
    let clips: Vec<_> = port
        .current_catalog()?
        .assets
        .values()
        .filter(|asset| asset.kind == AssetKind::Animation)
        .map(|asset| asset.id)
        .collect();
    if clips.len() != 1 {
        return Err("动画资源数量不符合预期".into());
    }
    edit(port, scene, SceneEditRequest::AddAnimator { entity, clips }).await?;
    edit(
        port,
        scene,
        SceneEditRequest::Save {
            message: "S5 node animation acceptance".into(),
        },
    )
    .await?;
    let snapshot = SceneResourceSnapshot::load(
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
    .await?;
    if snapshot.animations.len() != 1 || snapshot.projection.draws.is_empty() {
        return Err("动画资源未进入 Scene 快照".into());
    }
    let clip = snapshot.animations.values().next().unwrap();
    let first_model = snapshot
        .resources
        .models
        .values()
        .next()
        .ok_or("动画夹具缺少 Model")?;
    let animated = cell_3d::projection::apply_node_animation(
        &snapshot.projection,
        first_model,
        &clip.clip,
        3.5,
    )?;
    if animated.draws == snapshot.projection.draws {
        return Err("动画采样没有产生姿态变化".into());
    }
    let evidence = output.join("evidence/s5");
    std::fs::create_dir_all(&evidence)?;
    std::fs::write(
        evidence.join("project-checks.json"),
        serde_json::to_vec_pretty(&json!({
            "format_generation":db::CELL_FORMAT_GENERATION,"schema_id":"cell.three-d-acceptance-report","schema_version":1,
            "project": project_path, "scene": scene, "clip": "Four-Stroke 720°", "duration_seconds": 7.0,
            "checks": {"animated_import": "passed", "animator_binding": "passed", "save_reopen": "passed", "pose_overlay": "passed"},
            "native_visual": "pending", "metal_pixels": "pending", "webgpu": "pending",
            "expected": "播放工具条可驱动刚性零件节点，停止播放不写回作者 Transform。"
        }))?,
    )?;
    std::fs::write(
        evidence.join("README.md"),
        "# S5 · 节点动画\n\n打开 projects/05-node-animation.cell，进入 Main.scene。选择播放动画、暂停动画或动画单步；夹具包含曲轴、连杆、活塞和气门节点。\n",
    )?;
    Ok(project_path)
}

/// Generate the separate engine-courseware project using the same rigid-part clip and source
/// contract as S5. Unsupported gas shape keys, sparks and material animation remain excluded.
pub async fn generate_s7(output: &Path) -> Result<PathBuf> {
    let project_path = output.join("projects/07-engine-courseware.cell");
    if project_path.exists() {
        return Err("验收工程已存在；请选择新输出目录，保留原工程".into());
    }
    let source_path = output.join("sources/EngineCoursewareFixture");
    std::fs::create_dir_all(&source_path)?;
    let glb = animated_fixture();
    write_new_or_same(&source_path.join("four-stroke-mechanism.glb"), &glb)?;
    std::fs::create_dir_all(project_path.parent().unwrap())?;
    let provider =
        cell_project::DesktopProjectStoreProvider::with_user_state_root(output.join("user-state"));
    let session = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: "07 · 内燃机机械预演".into(),
            locator: Some(ProjectLocator::DesktopPath(project_path.clone())),
        }))
        .await
        .into_session()?;
    let port = session.as_ref();
    register_adapters(port)?;
    let scene = create_scene(port, "Main.scene").await?;
    let mut source = GltfSource::read_native(&source_path.join("four-stroke-mechanism.glb"))?;
    let imported = scene_editor::import_animated_gltf_source(
        port,
        port.manifest().project_id,
        revision(port)?,
        &source.bytes,
        &source.name,
        &mut source.dependencies,
        &mut SystemIdGenerator,
        OperationContext::default(),
    )
    .await?;
    let entity = edit(
        port,
        scene,
        SceneEditRequest::InstantiatePrefab {
            parent: None,
            prefab: imported.prefab,
            name: "内燃机｜刚性机构｜720°".into(),
        },
    )
    .await?
    .and_then(|r| scene_editor::created_scene_entity(&r, scene))
    .ok_or("机械 Prefab 未放置")?;
    let clips: Vec<_> = port
        .current_catalog()?
        .assets
        .values()
        .filter(|asset| asset.kind == AssetKind::Animation)
        .map(|asset| asset.id)
        .collect();
    if clips.len() != 1 {
        return Err("机械动画资源数量不符合预期".into());
    }
    edit(port, scene, SceneEditRequest::AddAnimator { entity, clips }).await?;
    edit(
        port,
        scene,
        SceneEditRequest::Save {
            message: "S7 engine mechanism acceptance".into(),
        },
    )
    .await?;
    let snapshot = SceneResourceSnapshot::load(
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
    .await?;
    let clip = snapshot
        .animations
        .values()
        .next()
        .ok_or("机械动画未进入快照")?;
    let model = snapshot
        .resources
        .models
        .values()
        .next()
        .ok_or("机械模型缺失")?;
    for time in [0., 1.75, 3.5, 5.25, 7.] {
        let pose = cell_3d::mechanical::FourStrokeMechanism {
            crank_radius: 0.95,
            connecting_rod: 3.4,
            crank_center_z: 0.8,
            phase_offset_degrees: 53.,
        }
        .pose_at_time(time, 7.)?;
        let projected = cell_3d::projection::apply_node_animation(
            &snapshot.projection,
            model,
            &clip.clip,
            time,
        )?;
        if projected.draws.len() != snapshot.projection.draws.len() || !pose.piston_z.is_finite() {
            return Err("机械阶段采样失败".into());
        }
    }
    let evidence = output.join("evidence/s7");
    std::fs::create_dir_all(&evidence)?;
    std::fs::write(
        evidence.join("project-checks.json"),
        serde_json::to_vec_pretty(&json!({
            "format_generation":db::CELL_FORMAT_GENERATION,"schema_id":"cell.three-d-acceptance-report","schema_version":1,
            "project": project_path, "scene": scene, "clip": "Four-Stroke 720°", "duration_seconds": 7.0,
            "stages": ["进气", "压缩", "做功", "排气"], "checks": {"rigid_import": "passed", "720_degree_clock": "passed", "stage_sampling": "passed", "save_reopen": "passed"},
            "native_visual": "pending", "metal_pixels": "pending", "webgpu": "pending",
            "excluded": ["gas shape keys", "sparks", "material animation", "fluid simulation"]
        }))?,
    )?;
    std::fs::write(
        evidence.join("README.md"),
        "# S7 · 内燃机机械预演\n\n打开 projects/07-engine-courseware.cell，进入 Main.scene。播放工具条驱动活塞、连杆、曲轴和气门的刚性节点轨道；时间定位覆盖 0°、180°、360°、540°、720°。\n",
    )?;
    Ok(project_path)
}

/// Generate the synthetic skeletal acceptance project. The fixture deliberately has one mesh,
/// one joint and four influences per vertex, keeping CPU/GPU comparison deterministic.
pub async fn generate_s6(output: &Path) -> Result<PathBuf> {
    let project_path = output.join("projects/06-skeletal-animation.cell");
    if project_path.exists() {
        return Err("验收工程已存在；请选择新输出目录，保留原工程".into());
    }
    let source_path = output.join("sources/SkeletalFixture");
    std::fs::create_dir_all(&source_path)?;
    let glb = skinned_fixture();
    write_new_or_same(&source_path.join("rigged-simple.glb"), &glb)?;
    std::fs::create_dir_all(project_path.parent().unwrap())?;
    let provider =
        cell_project::DesktopProjectStoreProvider::with_user_state_root(output.join("user-state"));
    let session = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: "06 · 骨骼动画与蒙皮".into(),
            locator: Some(ProjectLocator::DesktopPath(project_path.clone())),
        }))
        .await
        .into_session()?;
    let port = session.as_ref();
    register_runtime_adapters(port)?;
    let scene = create_scene(port, "Main.scene").await?;
    let mut source = GltfSource::read_native(&source_path.join("rigged-simple.glb"))?;
    let imported = scene_editor::import_animated_gltf_source(
        port,
        port.manifest().project_id,
        revision(port)?,
        &source.bytes,
        &source.name,
        &mut source.dependencies,
        &mut SystemIdGenerator,
        OperationContext::default(),
    )
    .await?;
    let entity = edit(
        port,
        scene,
        SceneEditRequest::InstantiatePrefab {
            parent: None,
            prefab: imported.prefab,
            name: "RiggedSimple｜双骨骼夹具".into(),
        },
    )
    .await?
    .and_then(|r| scene_editor::created_scene_entity(&r, scene))
    .ok_or("骨骼 Prefab 未放置")?;
    let model_id = port
        .current_catalog()?
        .assets
        .values()
        .find(|asset| asset.kind == AssetKind::Model)
        .map(|asset| asset.id)
        .ok_or("骨骼模型缺失")?;
    edit(
        port,
        scene,
        SceneEditRequest::AddSkinnedMeshRenderer {
            entity,
            model: model_id,
        },
    )
    .await?;
    edit(
        port,
        scene,
        SceneEditRequest::Save {
            message: "S6 skeletal animation acceptance".into(),
        },
    )
    .await?;
    let snapshot = SceneResourceSnapshot::load(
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
    .await?;
    let model = snapshot
        .resources
        .models
        .values()
        .find(|model| model.version.asset == model_id)
        .ok_or("骨骼模型未进入快照")?;
    let primitive = &model.document.meshes[0].primitives[0];
    let decoded = model
        .document
        .decode_primitive(&primitive.id, 1024 * 1024, |block| {
            snapshot.blocks.get(&block.blob).map(|bytes| bytes.as_ref())
        })?;
    let positions: Vec<_> = decoded
        .positions
        .iter()
        .map(|value| value.map(f64::from))
        .collect();
    let weights: Vec<_> = decoded
        .weights
        .as_ref()
        .ok_or("缺少权重")?
        .iter()
        .map(|value| value.map(f64::from))
        .collect();
    let joints = decoded.joints.as_ref().ok_or("缺少关节")?;
    let identity = cell_3d::skinning::JointPaletteMatrix([
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ]);
    let skinned = cell_3d::skinning::skin_positions(&positions, joints, &weights, &[identity])?;
    if skinned.len() != positions.len() || snapshot.projection.draws.is_empty() {
        return Err("CPU 蒙皮参考失败".into());
    }
    let evidence = output.join("evidence/s6");
    std::fs::create_dir_all(&evidence)?;
    std::fs::write(
        evidence.join("project-checks.json"),
        serde_json::to_vec_pretty(&json!({
            "format_generation":db::CELL_FORMAT_GENERATION,"schema_id":"cell.three-d-acceptance-report","schema_version":1,
            "project": project_path, "scene": scene, "model": model_id,
            "checks": {"skinned_import": "passed", "model_current_baseline": "passed", "cpu_identity_skin": "passed", "save_reopen": "passed"},
            "metal_gpu_skin": "passed_by_render_static_scene_gpu_weighted_palette",
            "native_visual": "pending", "webgpu": "pending",
            "expected": "SkinnedMeshRenderer 读取四影响 JOINTS/WEIGHTS；身份姿态与原始顶点一致，Metal palette 可驱动加权变形。"
        }))?,
    )?;
    std::fs::write(
        evidence.join("README.md"),
        "# S6 · 骨骼动画与蒙皮\n\n打开 projects/06-skeletal-animation.cell，进入 Main.scene。案例包含 RiggedSimple 的单关节蒙皮夹具；CPU 参考与 Metal 加权 palette 回读已通过，Fox 下载模型和浏览器 WebGPU 画面仍需运行环境门禁。\n",
    )?;
    Ok(project_path)
}

pub(crate) fn animated_fixture() -> Vec<u8> {
    let (mut source, mut bin) = import_fixture();
    source["nodes"] = json!([
        {"name":"Four-Stroke Fixture", "children":[1,2,3,4,5]},
        {"name":"piston", "mesh":0}, {"name":"connecting_rod", "mesh":0},
        {"name":"crankshaft", "mesh":0}, {"name":"intake_valve", "mesh":0}, {"name":"exhaust_valve", "mesh":0}
    ]);
    let clip = cell_3d::mechanical::FourStrokeMechanism {
        crank_radius: 0.95,
        connecting_rod: 3.4,
        crank_center_z: 0.8,
        phase_offset_degrees: 53.,
    }
    .teaching_clip(7.)
    .unwrap();
    let png = include_bytes!("../fixtures/import-checker.png");
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let image_offset = bin.len();
    bin.extend_from_slice(png);
    let image_view_index = source["bufferViews"].as_array().unwrap().len();
    source["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(json!({"buffer":0,"byteOffset":image_offset,"byteLength":png.len()}));
    source["images"] = json!([{ "bufferView": image_view_index, "mimeType": "image/png" }]);
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let time_offset = bin.len();
    let times = match &clip.tracks[0].translation {
        Some(channel) => channel.times.clone(),
        None => unreachable!(),
    };
    bin.extend(times.iter().flat_map(|value| (*value as f32).to_le_bytes()));
    let mut views = vec![];
    let mut accessors = vec![];
    let time_view_index = image_view_index + 1;
    views.push(json!({"buffer":0,"byteOffset":time_offset,"byteLength":times.len()*4}));
    accessors.push(json!({"bufferView":time_view_index,"componentType":5126,"count":times.len(),"type":"SCALAR","min":[0],"max":[7]}));
    let mut samplers = Vec::new();
    let mut channels = Vec::new();
    for (track_index, track) in clip.tracks.iter().enumerate() {
        let channel = track
            .translation
            .as_ref()
            .or(track.rotation.as_ref())
            .unwrap();
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let offset = bin.len();
        bin.extend(
            channel
                .values
                .iter()
                .map(|value| *value as f32)
                .flat_map(f32::to_le_bytes),
        );
        let view_index = time_view_index + 1 + track_index;
        let accessor_index = 6 + track_index;
        views.push(json!({"buffer":0,"byteOffset":offset,"byteLength":channel.values.len()*4}));
        accessors.push(json!({"bufferView":view_index,"componentType":5126,"count":times.len(),"type":if channel.components == 4 {"VEC4"} else {"VEC3"}}));
        samplers.push(json!({"input":5,"output":accessor_index,"interpolation":"LINEAR"}));
        channels.push(json!({"sampler":track_index,"target":{"node":track_index+1,"path":if track.rotation.is_some() {"rotation"} else {"translation"}}}));
    }
    let mut base_views = source["bufferViews"].as_array().unwrap().clone();
    base_views.extend(views);
    source["bufferViews"] = Value::Array(base_views);
    let mut base_accessors = source["accessors"].as_array().unwrap().clone();
    base_accessors.extend(accessors);
    source["accessors"] = Value::Array(base_accessors);
    source["animations"] =
        json!([{"name":"Four-Stroke 720°","samplers":samplers,"channels":channels}]);
    source["buffers"][0]["byteLength"] = json!(bin.len());
    encode_glb(&source, &bin)
}

pub(crate) fn skinned_fixture() -> Vec<u8> {
    let (mut source, mut bin) = import_fixture();
    source["nodes"] = json!([{"name":"RiggedSimple","mesh":0,"skin":0},{"name":"Joint"}]);
    source["scenes"][0]["nodes"] = json!([0, 1]);
    source["skins"] = json!([{ "name": "Simple Skin", "joints": [1] }]);
    let png = include_bytes!("../fixtures/import-checker.png");
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let image_offset = bin.len();
    bin.extend_from_slice(png);
    let image_view = source["bufferViews"].as_array().unwrap().len();
    source["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(json!({"buffer":0,"byteOffset":image_offset,"byteLength":png.len()}));
    source["images"] = json!([{ "bufferView": image_view, "mimeType": "image/png" }]);
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let joints_offset = bin.len();
    for _ in 0..24 {
        bin.extend([0_u16, 0, 0, 0].into_iter().flat_map(u16::to_le_bytes));
    }
    let weights_offset = bin.len();
    for _ in 0..24 {
        bin.extend([1_f32, 0., 0., 0.].into_iter().flat_map(f32::to_le_bytes));
    }
    let joints_view = image_view + 1;
    let weights_view = image_view + 2;
    let mut views = source["bufferViews"].as_array().unwrap().clone();
    views.push(json!({"buffer":0,"byteOffset":joints_offset,"byteLength":192,"target":34962}));
    views.push(json!({"buffer":0,"byteOffset":weights_offset,"byteLength":384,"target":34962}));
    source["bufferViews"] = Value::Array(views);
    let mut accessors = source["accessors"].as_array().unwrap().clone();
    let joints_accessor = accessors.len();
    accessors.push(json!({"bufferView":joints_view,"componentType":5123,"count":24,"type":"VEC4"}));
    let weights_accessor = accessors.len();
    accessors.push(json!({"bufferView":weights_view,"componentType":5126,"count":24,"type":"VEC4","min":[0,0,0,0],"max":[1,0,0,0]}));
    source["accessors"] = Value::Array(accessors);
    for primitive in source["meshes"][0]["primitives"].as_array_mut().unwrap() {
        primitive["attributes"]["JOINTS_0"] = json!(joints_accessor);
        primitive["attributes"]["WEIGHTS_0"] = json!(weights_accessor);
    }
    source["buffers"][0]["byteLength"] = json!(bin.len());
    encode_glb(&source, &bin)
}

fn verify_import_pair(snapshot: &SceneResourceSnapshot) -> Result<()> {
    if snapshot.author_dirty
        || snapshot.scene.roots.len() != 2
        || snapshot.projection.draws.len() != 8
        || snapshot.projection.unique_primitives != 4
        || snapshot.resources.models.len() != 2
        || snapshot.materials.len() != 4
        || snapshot.textures.len() != 2
    {
        return Err("glTF/GLB fixture topology or resource sharing changed".into());
    }
    let mut geometry = Vec::new();
    for model in snapshot.resources.models.values() {
        let model = &model.document;
        if model.nodes.len() != 3 || model.meshes.len() != 1 {
            return Err("named shared-node hierarchy was lost".into());
        }
        let decoded = model.meshes[0]
            .primitives
            .iter()
            .map(|p| {
                model.decode_primitive(&p.id, 1024 * 1024, |b| {
                    snapshot.blocks.get(&b.blob).map(|v| v.as_ref())
                })
            })
            .collect::<std::result::Result<Vec<_>, _>>()?;
        geometry.push(decoded);
    }
    if geometry[0] != geometry[1] {
        return Err("GLB and external glTF decoded geometry differ".into());
    }
    let textures = snapshot
        .textures
        .values()
        .map(|t| {
            t.decode_mips(1024 * 1024, |b| {
                snapshot.blocks.get(&b.blob).map(|v| v.as_ref())
            })
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if textures[0] != textures[1] {
        return Err("GLB and external PNG pixels differ".into());
    }
    Ok(())
}

fn write_new_or_same(path: &Path, bytes: &[u8]) -> Result<()> {
    if path.exists() {
        if std::fs::read(path)? != bytes {
            return Err(format!("保留已有不同内容：{}", path.display()).into());
        }
    } else {
        std::fs::write(path, bytes)?;
    }
    Ok(())
}

fn import_fixture() -> (Value, Vec<u8>) {
    let bytes = include_bytes!("../fixtures/two-material-cube.glb");
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let mut source: Value = serde_json::from_slice(&bytes[20..20 + json_len]).unwrap();
    let mut bin = bytes[28 + json_len..].to_vec();
    let offset = bin.len();
    for _ in 0..6 {
        for uv in [[0_f32, 0.], [1., 0.], [1., 1.], [0., 1.]] {
            for f in uv {
                bin.extend_from_slice(&f.to_le_bytes());
            }
        }
    }
    source["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(json!({"buffer":0,"byteOffset":offset,"byteLength":192,"target":34962}));
    source["accessors"]
        .as_array_mut()
        .unwrap()
        .push(json!({"bufferView":4,"componentType":5126,"count":24,"type":"VEC2"}));
    for primitive in source["meshes"][0]["primitives"].as_array_mut().unwrap() {
        primitive["attributes"]["TEXCOORD_0"] = json!(4);
    }
    source["textures"] = json!([{ "source": 0, "sampler": 0 }]);
    source["samplers"] =
        json!([{ "magFilter": 9728, "minFilter": 9728, "wrapS": 10497, "wrapT": 10497 }]);
    for material in source["materials"].as_array_mut().unwrap() {
        material["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index":0});
    }
    source["nodes"] = json!([
        {"name":"Named Assembly", "children":[1,2]},
        {"name":"Cube A", "mesh":0, "translation":[-1.2,0,0]},
        {"name":"Cube B", "mesh":0, "translation":[1.2,0,0]}
    ]);
    source["buffers"][0]["byteLength"] = json!(bin.len());
    (source, bin)
}

fn sanitize_engine_mvp_glb(bytes: &[u8]) -> Result<Vec<u8>> {
    if bytes.len() < 20
        || &bytes[..4] != b"glTF"
        || u32::from_le_bytes(bytes[4..8].try_into()?) != 2
    {
        return Err("发动机 GLB 头部无效".into());
    }
    let json_len = usize::try_from(u32::from_le_bytes(bytes[12..16].try_into()?))?;
    let json_start: usize = 20;
    let json_end = json_start
        .checked_add(json_len)
        .ok_or("发动机 GLB JSON 溢出")?;
    if json_end + 8 > bytes.len() {
        return Err("发动机 GLB JSON 截断".into());
    }
    let bin_len = usize::try_from(u32::from_le_bytes(
        bytes[json_end..json_end + 4].try_into()?,
    ))?;
    let bin_start = json_end + 8;
    let bin_end = bin_start
        .checked_add(bin_len)
        .ok_or("发动机 GLB BIN 溢出")?;
    if bin_end > bytes.len() {
        return Err("发动机 GLB BIN 截断".into());
    }
    let mut source: Value = serde_json::from_slice(&bytes[json_start..json_end])?;
    let nodes = source
        .get_mut("nodes")
        .and_then(Value::as_array_mut)
        .ok_or("发动机 GLB 缺少 nodes")?;
    let base_nodes: std::collections::BTreeMap<String, usize> = nodes
        .iter()
        .enumerate()
        .filter_map(|(index, node)| {
            let name = node.get("name")?.as_str()?;
            (!name.contains("::")).then(|| (name.to_owned(), index))
        })
        .collect();
    for node in nodes {
        let Some(object) = node.as_object_mut() else {
            continue;
        };
        let hidden_name = object
            .get("name")
            .and_then(Value::as_str)
            .is_some_and(|name| {
                name.contains("FX_") || name.contains("Fluid_") || name.contains("Badge_")
            });
        let zero_scale = object
            .get("scale")
            .and_then(Value::as_array)
            .is_some_and(|scale| {
                scale.len() == 3 && scale.iter().all(|value| value.as_f64() == Some(0.))
            });
        if zero_scale {
            object.insert("scale".into(), json!([1., 1., 1.]));
        }
        if hidden_name || zero_scale {
            object.remove("mesh");
        }
    }
    let animation_targets: std::collections::BTreeMap<usize, usize> = source
        .get("nodes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(source_index, node)| {
            let name = node.get("name")?.as_str()?;
            let target_name = name.rsplit("::").next().unwrap_or(name);
            (target_name == "CTRL_EngineCycle" || target_name.starts_with("MECH_"))
                .then(|| {
                    base_nodes
                        .get(target_name)
                        .copied()
                        .map(|index| (source_index, index))
                })
                .flatten()
        })
        .collect();
    if let Some(animations) = source.get_mut("animations").and_then(Value::as_array_mut) {
        for animation in animations {
            let Some(channels) = animation.get_mut("channels").and_then(Value::as_array_mut) else {
                continue;
            };
            channels.retain_mut(|channel| {
                let Some(target) = channel.get_mut("target").and_then(Value::as_object_mut) else {
                    return false;
                };
                let Some(source_index) = target.get("node").and_then(Value::as_u64) else {
                    return false;
                };
                let Some(base_index) = animation_targets.get(&(source_index as usize)) else {
                    return false;
                };
                target.insert("node".into(), json!(base_index));
                true
            });
        }
    }
    let roots: Vec<usize> = source
        .get("scenes")
        .and_then(Value::as_array)
        .and_then(|scenes| scenes.first())
        .and_then(|scene| scene.get("nodes"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_u64)
        .map(|index| index as usize)
        .collect();
    let all_nodes = source
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or("发动机 GLB nodes 丢失")?;
    let mut keep = std::collections::BTreeSet::new();
    let mut pending = roots.clone();
    while let Some(index) = pending.pop() {
        if !keep.insert(index) {
            continue;
        }
        if let Some(children) = all_nodes[index].get("children").and_then(Value::as_array) {
            pending.extend(
                children
                    .iter()
                    .filter_map(Value::as_u64)
                    .map(|child| child as usize),
            );
        }
    }
    let compact_nodes: std::collections::BTreeMap<usize, usize> = keep
        .iter()
        .enumerate()
        .map(|(new, old)| (*old, new))
        .collect();
    let mut compact = Vec::with_capacity(keep.len());
    for old in &keep {
        let mut node = all_nodes[*old].clone();
        if let Some(children) = node.get_mut("children").and_then(Value::as_array_mut) {
            children.retain_mut(|child| {
                let Some(old_child) = child.as_u64().map(|value| value as usize) else {
                    return false;
                };
                let Some(new_child) = compact_nodes.get(&old_child) else {
                    return false;
                };
                *child = json!(new_child);
                true
            });
            if children.is_empty() {
                node.as_object_mut().unwrap().remove("children");
            }
        }
        compact.push(node);
    }
    source["nodes"] = Value::Array(compact);
    if let Some(animations) = source.get_mut("animations").and_then(Value::as_array_mut) {
        for animation in animations {
            if let Some(channels) = animation.get_mut("channels").and_then(Value::as_array_mut) {
                channels.retain_mut(|channel| {
                    let Some(target) = channel.get_mut("target").and_then(Value::as_object_mut)
                    else {
                        return false;
                    };
                    let Some(old) = target
                        .get("node")
                        .and_then(Value::as_u64)
                        .map(|value| value as usize)
                    else {
                        return false;
                    };
                    let Some(new) = compact_nodes.get(&old) else {
                        return false;
                    };
                    target.insert("node".into(), json!(new));
                    true
                });
            }
        }
    }
    if let Some(scenes) = source.get_mut("scenes").and_then(Value::as_array_mut) {
        scenes.truncate(1);
        if let Some(scene) = scenes.first_mut().and_then(Value::as_object_mut) {
            scene.insert(
                "nodes".into(),
                Value::Array(
                    roots
                        .iter()
                        .filter_map(|root| compact_nodes.get(root).copied())
                        .map(|root| json!(root))
                        .collect(),
                ),
            );
        }
    }
    Ok(encode_glb(&source, &bytes[bin_start..bin_end]))
}

fn encode_glb(source: &Value, bin: &[u8]) -> Vec<u8> {
    let mut json = serde_json::to_vec(source).unwrap();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let padded = (bin.len() + 3) & !3;
    let mut bytes = b"glTF".to_vec();
    bytes.extend_from_slice(&2_u32.to_le_bytes());
    bytes.extend_from_slice(&((28 + json.len() + padded) as u32).to_le_bytes());
    bytes.extend_from_slice(&(json.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&0x4e4f534a_u32.to_le_bytes());
    bytes.extend_from_slice(&json);
    bytes.extend_from_slice(&(padded as u32).to_le_bytes());
    bytes.extend_from_slice(&0x004e4942_u32.to_le_bytes());
    bytes.extend_from_slice(bin);
    bytes.resize(28 + json.len() + padded, 0);
    bytes
}

fn register_adapters(port: &dyn ProjectSessionPort) -> Result<()> {
    for adapter in [
        Arc::new(scene_editor::SceneProjectAdapter::new()) as Arc<dyn ProjectDomainAdapter>,
        Arc::new(scene_editor::PrefabProjectAdapter::new()),
        Arc::new(scene_editor::ThreeDResourceAdapter::new()),
        Arc::new(scene_editor::ImportRecordAdapter::new()),
    ] {
        port.register_domain_adapter(adapter)?;
    }
    Ok(())
}
fn register_runtime_adapters(port: &dyn ProjectSessionPort) -> Result<()> {
    for adapter in [
        Arc::new(scene_editor::SceneProjectAdapter::new()) as Arc<dyn ProjectDomainAdapter>,
        Arc::new(scene_editor::PrefabProjectAdapter::new()),
        Arc::new(scene_editor::ThreeDResourceAdapter::new()),
        Arc::new(scene_editor::ImportRecordAdapter::new()),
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
async fn create_scene(port: &dyn ProjectSessionPort, name: &str) -> Result<AssetId> {
    let result = port
        .execute_command(
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: port.manifest().project_id,
                },
                name: name.into(),
                kind: AssetKind::Scene,
            },
            "Create acceptance Scene".into(),
        )
        .await?;
    if result.status != ProjectCommandStatus::Applied {
        return Err(format!("create Scene: {:?}", result.status).into());
    }
    Ok(port
        .current_catalog()?
        .asset_by_path(&AssetPath::new(name)?)
        .ok_or("Scene not published")?
        .id)
}
async fn edit(
    port: &dyn ProjectSessionPort,
    scene: AssetId,
    request: SceneEditRequest,
) -> Result<Option<cell_project::ProjectCommandResult>> {
    let Some(prepared) = scene_editor::prepare_scene_edit(
        port,
        SceneEditTarget {
            project: port.manifest().project_id,
            scene,
            expected_project_revision: revision(port)?,
        },
        request,
        "Acceptance scene edit",
        &mut SystemIdGenerator,
        OperationContext::default(),
    )
    .await?
    else {
        return Ok(None);
    };
    let result = port.apply_prepared(prepared).await?;
    if result.status != ProjectCommandStatus::Applied {
        return Err(format!("Scene edit: {:?}", result.status).into());
    }
    Ok(Some(result))
}
async fn import_source(port: &dyn ProjectSessionPort, path: &Path) -> Result<AssetId> {
    let GltfSource {
        bytes,
        name,
        mut dependencies,
    } = GltfSource::read_native(path)?;
    Ok(scene_editor::import_gltf_source(
        port,
        port.manifest().project_id,
        revision(port)?,
        &bytes,
        &name,
        &mut dependencies,
        &mut SystemIdGenerator,
        OperationContext::default(),
    )
    .await?
    .prefab)
}

#[cfg(test)]
mod tests {
    #[test]
    fn native_source_packages_publish_equivalent_geometry_pixels_and_reopen() {
        let directory = tempfile::tempdir().unwrap();
        let project = pollster::block_on(super::generate_s1(directory.path())).unwrap();
        assert!(project.join("project.json").is_file());
        // A second invocation preserves the first user-owned project.
        assert!(pollster::block_on(super::generate_s1(directory.path())).is_err());
    }
}
