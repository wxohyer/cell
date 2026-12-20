//! Opt-in native FX acceptance projects, published only through the production Project ports.
//! Source preparation and evidence live beside the new project, never inside its author storage.

use crate::gltf_source::GltfSource;
use cell_3d::{
    asset::{
        AssetData, AssetDocument, AssetRef, BlobSpan, DataBlock, LocalId,
        MAX_ANIMATION_DESCRIPTOR_BYTES, PixelFormat, PixelOrigin, TextureAsset, TextureMip,
    },
    document::{
        EffectAnchorBinding, EffectClipPhaseMap, EffectClockBinding, EffectComponent, EffectTarget,
        SceneComponentKind, SceneDocument, SceneEntityId, SceneTransform,
    },
    effects::EffectInstance,
    projection::ResourceVersion,
    runtime::TimeSample,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    CandidateAssetKey, ImportAssetTarget, ImportBudget, ImportCandidateAsset, ImportCandidateBlob,
    ImportCandidateGraph, ProjectAccessMode, ProjectAuthorDocumentRequest, ProjectCommand,
    ProjectCommandResult, ProjectCommandStatus, ProjectCreateRequest, ProjectDomainAdapter,
    ProjectEntryRef, ProjectLifecycleCommands, ProjectLifecycleRequest, ProjectLocator,
    ProjectResourceBlobRequest, ProjectRevision, ProjectSessionPort,
};
use cell_semantics::{SemanticActionRequest, SemanticValue};
use cell_storage::OperationContext;
use db::{AssetId, AssetKind, AssetPath, BlobId};
use image::{Rgba, RgbaImage};
use scene_editor::{
    AssetResourceSnapshot, SceneEditRequest, SceneEditTarget, SceneResourceSnapshot,
    SceneSnapshotLimits,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

#[path = "effect_reference.rs"]
mod reference;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const PERIOD: u32 = 960;
const PLUG: [f64; 3] = [0.0003, 0.221, 0.0003];

struct TextureFixture {
    key: String,
    image: RgbaImage,
    source: Value,
}
struct EffectFixture {
    key: String,
    document: Value,
}
struct SceneFixture {
    asset: AssetId,
    name: String,
    effect: String,
    engines: usize,
}
struct ClipFixture {
    name: String,
    version: ResourceVersion,
    duration: f64,
}

/// Generate a new `projects/Petrol_Engine_Effects.cell`, retain a mechanical-only source copy,
/// and verify all Effect assets and Scenes again after closing/reopening the project read-only.
/// Existing destinations are never replaced. Missing optional third-party samples are reported,
/// not substituted with native sprites. Pass a new output directory to rerun with later samples.
pub async fn generate_effects_acceptance(
    output: &Path,
    source_glb: &Path,
    interop_dir: Option<&Path>,
) -> Result<PathBuf> {
    generate(output, source_glb, interop_dir, false).await
}

pub async fn generate_reference_effects(output: &Path, source_glb: &Path) -> Result<PathBuf> {
    generate(output, source_glb, None, true).await
}

async fn generate(
    output: &Path,
    source_glb: &Path,
    interop_dir: Option<&Path>,
    reference_style: bool,
) -> Result<PathBuf> {
    if output
        .ancestors()
        .any(|p| p.extension().is_some_and(|e| e == "cell"))
    {
        return Err("验收输出必须放在 .cell 项目之外".into());
    }
    let project_path = output.join("projects/Petrol_Engine_Effects.cell");
    if project_path.exists() {
        return Err("特效验收工程已存在；请选择新的输出目录，保留已有工程".into());
    }
    let source = GltfSource::read_native(source_glb)?;
    let source_hash = BlobId::for_bytes(&source.bytes);
    let (mechanical, preparation) = mechanical_only_glb(&source.bytes)?;
    let mechanical_path = output.join("sources/Petrol_Engine_Mechanical.glb");
    write_new(&mechanical_path, &mechanical)?;
    let mut textures = native_textures();
    let mut effects = native_effects()?;
    let models = if reference_style {
        textures = reference::textures();
        reference::restyle(&mut effects)?
    } else {
        vec![]
    };
    let interop = append_interop(interop_dir, &mut textures, &mut effects)?;
    for fixture in &effects {
        let bytes = serde_json::to_vec_pretty(&fixture.document)?;
        let AssetData::Effect(effect) = AssetDocument::decode(&bytes)?.data else {
            return Err("验收候选不是 Effect".into());
        };
        effect.compile()?;
        write_new(
            &output.join(format!("sources/effects/{}.fx", fixture.key)),
            &bytes,
        )?;
    }
    for fixture in &textures {
        let mut png = std::io::Cursor::new(Vec::new());
        fixture.image.write_to(&mut png, image::ImageFormat::Png)?;
        write_new(
            &output.join(format!("sources/textures/{}.png", fixture.key)),
            &png.into_inner(),
        )?;
    }
    drop(source);
    drop(mechanical);

    std::fs::create_dir_all(project_path.parent().ok_or("工程缺少父目录")?)?;
    let user_state = output.join("host-user-state");
    let provider =
        cell_project::DesktopProjectStoreProvider::with_user_state_root(user_state.clone());
    let session = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: "Petrol Engine · Particle Effects".into(),
            locator: Some(ProjectLocator::DesktopPath(project_path.clone())),
        }))
        .await
        .into_session()?;
    let port = session.as_ref();
    register(port)?;
    let mut scenes = Vec::new();
    for (name, effect, engines) in [
        ("Main.scene", "EngineCycle", 1),
        ("01-Intake.scene", "Intake", 1),
        ("02-Exhaust.scene", "Exhaust", 1),
        ("03-Ignition.scene", "Ignition", 1),
        ("04-CylinderUV.scene", "CylinderUV", 1),
        ("05-Flipbook.scene", "NativeFlipbook", 0),
        ("DualEngine.scene", "EngineCycle", 2),
    ] {
        scenes.push(SceneFixture {
            asset: create_scene(port, name).await?,
            name: name.into(),
            effect: effect.into(),
            engines,
        });
    }
    for fixture in effects.iter().filter(|f| f.key.starts_with("Interop-")) {
        let name = format!("{}.scene", fixture.key);
        scenes.push(SceneFixture {
            asset: create_scene(port, &name).await?,
            name,
            effect: fixture.key.clone(),
            engines: 0,
        });
    }
    let mut source = GltfSource::read_native(&mechanical_path)?;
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
    drop(source);
    let effect_assets = import_fixtures(port, &textures, &effects, &models).await?;

    let clips = read_animation_clips(port).await?;
    for fixture in &scenes {
        let effect = &effects
            .iter()
            .find(|f| f.key == fixture.effect)
            .ok_or("缺少效果候选")?
            .document;
        let effect_id = effect_assets[&fixture.effect];
        if fixture.engines == 0 {
            let host = create_entity(port, fixture.asset, "Effect preview").await?;
            attach_effect(port, fixture.asset, host, effect_id, effect, &[]).await?;
        } else {
            for index in 0..fixture.engines {
                let result = edit(
                    port,
                    fixture.asset,
                    SceneEditRequest::InstantiatePrefab {
                        parent: None,
                        prefab: imported.prefab,
                        name: if fixture.engines == 1 {
                            "内燃机 · 机械与特效".into()
                        } else {
                            format!(
                                "内燃机 {} · {}x",
                                index + 1,
                                if index == 0 { "1" } else { "0.5" }
                            )
                        },
                    },
                )
                .await?
                .ok_or("没有创建发动机实例")?;
                let entity = scene_editor::created_scene_entity(&result, fixture.asset)
                    .ok_or("发动机实例身份缺失")?;
                if fixture.engines == 2 {
                    edit(
                        port,
                        fixture.asset,
                        SceneEditRequest::SetTranslation {
                            entity,
                            translation: [if index == 0 { -0.125 } else { 0.125 }, 0., 0.],
                        },
                    )
                    .await?;
                }
                edit(
                    port,
                    fixture.asset,
                    SceneEditRequest::AddAnimator {
                        entity,
                        clips: clips.iter().map(|clip| clip.version.asset).collect(),
                    },
                )
                .await?;
                if index == 1 {
                    set_animator_speed(port, fixture.asset, entity, 0.5).await?;
                }
                attach_effect(port, fixture.asset, entity, effect_id, effect, &clips).await?;
            }
        }
        edit(
            port,
            fixture.asset,
            SceneEditRequest::Save {
                message: "Save FX acceptance Scene".into(),
            },
        )
        .await?;
    }
    applied(
        port.execute_command(
            ProjectCommand::CreateCheckpoint {
                message: "Save reproducible engine effects acceptance".into(),
            },
            "Save FX acceptance checkpoint".into(),
        )
        .await?,
    )?;
    let project = port.manifest().project_id;
    let saved_revision = revision(port)?;
    let saved_catalog = port.current_catalog()?;
    drop(session);
    drop(provider);

    let provider = cell_project::DesktopProjectStoreProvider::with_user_state_root(user_state);
    let session = crate::project_controller::document_project::open_v3_session(
        &provider,
        ProjectLocator::DesktopPath(project_path.clone()),
        ProjectAccessMode::ReadOnly,
    )
    .await?;
    let port = session.as_ref();
    register(port)?;
    if port.manifest().project_id != project
        || revision(port)? != saved_revision
        || port.current_catalog()?.assets != saved_catalog.assets
    {
        return Err("特效工程关闭重开后身份或资源目录变化".into());
    }
    let limits = SceneSnapshotLimits {
        max_resource_bytes: 768 * 1024 * 1024,
        ..Default::default()
    };
    let mut effect_checks = Vec::new();
    for fixture in &effects {
        let id = effect_assets[&fixture.key];
        let version = ResourceVersion {
            asset: id,
            revision: saved_catalog.assets[&id]
                .current_revision
                .ok_or("Effect 缺少保存版本")?,
        };
        let snapshot = AssetResourceSnapshot::load(
            port,
            version,
            scene_editor::effect_asset_kind(),
            scene_editor::SceneSnapshotRequest {
                project,
                revision: saved_revision,
                limits,
                context: OperationContext::default(),
            },
            None,
        )
        .await?;
        let effect = snapshot.effects.get(&version).ok_or("重开后缺少 Effect")?;
        let program = effect.compile()?;
        let instance = EffectInstance::default();
        let mut samples = Vec::new();
        for ticks in [
            0., 120., 239., 240., 360., 480., 481., 600., 720., 840., 959., 960.,
        ] {
            let frame = program.evaluate(TimeSample::from_ticks(ticks, 0)?, &instance)?;
            let replay = program.evaluate(TimeSample::from_ticks(ticks, 99)?, &instance)?;
            if frame != replay {
                return Err("Effect 定位代次改变了视觉求值结果".into());
            }
            samples.push(json!({"tick":ticks,"particles":frame.particles.len(),"surfaces":frame.surfaces.len()}));
        }
        effect_checks.push(
            json!({"key":fixture.key,"asset":id,"revision":version.revision,
            "saved_reopened":"passed","direct_seek_repeatability":"passed","samples":samples}),
        );
    }
    let mut previous = None;
    let mut scene_checks = Vec::new();
    for fixture in &scenes {
        let snapshot = SceneResourceSnapshot::load(
            port,
            fixture.asset,
            scene_editor::SceneSnapshotRequest {
                project,
                revision: saved_revision,
                limits,
                context: OperationContext::default(),
            },
            previous.as_ref(),
        )
        .await?;
        let instances = snapshot.effect_instances()?;
        let expected = fixture.engines.max(1);
        if snapshot.author_dirty
            || snapshot.scene.schema_version != cell_3d::document::SCENE_DOCUMENT_SCHEMA_VERSION
            || instances.len() != expected
            || (fixture.engines != 0
                && (snapshot.projection.draws.is_empty() || snapshot.animations.len() != 5))
        {
            return Err(format!("{} 保存重开后的机械/效果绑定不完整", fixture.name).into());
        }
        if fixture.engines == 2 {
            let mut speeds: Vec<_> = snapshot
                .scene
                .components
                .values()
                .filter_map(|c| match &c.kind {
                    SceneComponentKind::Animator { speed, .. } => Some(*speed),
                    _ => None,
                })
                .collect();
            speeds.sort_by(f64::total_cmp);
            if speeds != [0.5, 1.0] || instances[0].animator == instances[1].animator {
                return Err("DualEngine 未保留两个独立 Animator 及其播放速度".into());
            }
        }
        let mut preserved_plug_meshes = 0;
        if fixture.engines != 0 {
            for model in snapshot.resources.models.values().filter(|m| {
                m.document
                    .nodes
                    .iter()
                    .any(|n| n.name.starts_with("CHARGE_"))
            }) {
                let old_fx: Vec<_> = model
                    .document
                    .nodes
                    .iter()
                    .filter(|node| {
                        node.name.starts_with("CHARGE_")
                            || node.name.starts_with("FLOW_")
                            || node.name == "IGNITION • spark"
                    })
                    .collect();
                if old_fx.len() != 65
                    || old_fx.iter().any(|node| node.mesh.is_some())
                    || snapshot.projection.draws.iter().any(|draw| {
                        draw.geometry.model().expect("Model draw").model == model.version
                            && old_fx.iter().any(|node| node.id == draw.id.node)
                    })
                {
                    return Err("来源旧气体/火花 mesh 仍进入机械绘制，或过滤身份发生变化".into());
                }
                preserved_plug_meshes += model
                    .document
                    .nodes
                    .iter()
                    .filter(|node| node.name.starts_with("Plug • ") && node.mesh.is_some())
                    .count();
            }
            if preserved_plug_meshes < 17 {
                return Err("机械过滤后真实火花塞部件不完整".into());
            }
        }
        scene_checks.push(
            json!({"scene":fixture.name,"asset":fixture.asset,"effects":instances.len(),
            "model_draws":snapshot.projection.draws.len(),"animations":snapshot.animations.len(),
            "schema":snapshot.scene.schema_version,"saved_reopened":"passed",
            "old_source_fx_draws":0,"preserved_plug_meshes":preserved_plug_meshes,
            "native_visual":"pending"}),
        );
        previous = Some(snapshot);
    }
    if revision(port)? != saved_revision || port.current_catalog()?.assets != saved_catalog.assets {
        return Err("只读验收改变了项目作者状态".into());
    }
    drop(previous);
    drop(session);
    drop(provider);
    let original_now = GltfSource::read_native(source_glb)?;
    if BlobId::for_bytes(&original_now.bytes) != source_hash {
        return Err("输入 GLB 在验收生成期间发生外部变化".into());
    }
    let manifest = json!({
        "schema_id":"cell.fx-acceptance-report","schema_version":1,
        "project":project_path,"project_id":project,"project_revision":saved_revision.value(),
        "input_source":source_glb,"input_source_sha256":source_hash.hex(),
        "mechanical_source":mechanical_path,"mechanical_preparation":preparation,
        "effects":effect_checks,"scenes":scene_checks,"interop":interop,
        "animation_sources":clips.iter().map(|clip|json!({"name":clip.name,"asset":clip.version.asset,
            "revision":clip.version.revision,"duration_seconds":clip.duration})).collect::<Vec<_>>(),
        "textures":textures.iter().map(|t|json!({"key":t.key,"width":t.image.width(),
            "height":t.image.height(),"source":t.source})).collect::<Vec<_>>(),
        "checks":{"formal_project_lifecycle":"passed","effects_atomic_import":"passed",
            "current_baseline_scene_prefab":"passed","save_close_reopen":"passed",
            "input_source_unchanged":"passed","native_visual":"pending","gpu":"pending","web":"pending"}
    });
    write_new(
        &output.join("evidence/effects-manifest.json"),
        &serde_json::to_vec_pretty(&manifest)?,
    )?;
    write_new(&output.join("evidence/README.md"),
        b"# Engine effects acceptance\n\nOpen projects/Petrol_Engine_Effects.cell. Main.scene combines the mechanical engine with native path particles, ignition and UV surfaces. DualEngine.scene uses separate Animator identities at 1x / 0.5x. Effects/ contains independently previewable assets; numbered scenes isolate each feature.\n\nThe manifest distinguishes formal import/reopen checks from pending native/GPU/Web visual acceptance. Native procedural sprites are not third-party bakes. Only optional interop manifests that were present and verified are included. Original GLB/project files were not changed.\n")?;
    Ok(project_path)
}

fn register(port: &dyn ProjectSessionPort) -> Result<()> {
    for adapter in [
        Arc::new(scene_editor::SceneProjectAdapter::new()) as Arc<dyn ProjectDomainAdapter>,
        Arc::new(scene_editor::PrefabProjectAdapter::new()),
        Arc::new(scene_editor::ThreeDResourceAdapter::new()),
        Arc::new(scene_editor::ImportRecordAdapter::new()),
        Arc::new(scene_editor::EffectAdapter::new()),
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
fn applied(result: ProjectCommandResult) -> Result<ProjectCommandResult> {
    if result.status != ProjectCommandStatus::Applied {
        return Err(format!("验收 Project Command 未成功：{result:?}").into());
    }
    Ok(result)
}
/// Read the canonical Clip name from an authorized exact-revision content block. Explorer labels
/// (for example "Animation 0") are presentation data and cannot define phase mappings.
async fn read_animation_clips(port: &dyn ProjectSessionPort) -> Result<Vec<ClipFixture>> {
    let baseline = revision(port)?;
    let project = port.manifest().project_id;
    let catalog = port.current_catalog()?;
    if catalog.project_id != project {
        return Err("动画 Catalog 不属于当前项目".into());
    }
    let records: Vec<_> = catalog
        .assets
        .values()
        .filter(|a| a.kind == AssetKind::Animation)
        .collect();
    if records.len() != 5 {
        return Err("机械 GLB 应保留全部五段四冲程动画".into());
    }
    let mut clips = Vec::new();
    let mut names = std::collections::BTreeSet::new();
    for asset in records {
        let asset_revision = asset.current_revision.ok_or("Animation 尚无保存版本")?;
        let version = catalog
            .revisions
            .get(&asset_revision)
            .filter(|r| r.asset_id == asset.id)
            .ok_or("Animation revision 不属于目标资产")?;
        let mut contents = version.blobs.iter().filter(|b| b.role == "content");
        let content = contents.next().ok_or("Animation 缺少 content")?;
        if contents.next().is_some() || content.len > MAX_ANIMATION_DESCRIPTOR_BYTES as u64 {
            return Err("Animation content 角色重复或超预算".into());
        }
        let response = port
            .read_resource_blob(
                ProjectResourceBlobRequest {
                    project,
                    asset: asset.id,
                    revision: asset_revision,
                    role: "content".into(),
                    max_bytes: MAX_ANIMATION_DESCRIPTOR_BYTES as u64,
                    expected_project_revision: Some(baseline),
                },
                OperationContext::default().with_budget(MAX_ANIMATION_DESCRIPTOR_BYTES as u64),
            )
            .await?;
        if response.project != project
            || response.project_revision != baseline
            || response.asset != asset.id
            || response.revision != asset_revision
            || response.role != "content"
            || response.bytes.len() as u64 != content.len
            || response.blob != content.blob
            || BlobId::for_bytes(&response.bytes) != content.blob
        {
            return Err("Animation 授权读取身份或内容摘要不匹配".into());
        }
        let AssetData::Animation(animation) = AssetDocument::decode(&response.bytes)?.data else {
            return Err("Animation Catalog 类型与规范文档不一致".into());
        };
        if animation.clip.duration <= 0.
            || !animation.clip.duration.is_finite()
            || !["Cycle_720", "Intake", "Compression", "Power", "Exhaust"]
                .contains(&animation.clip.name.as_str())
            || !names.insert(animation.clip.name.clone())
        {
            return Err(format!(
                "四冲程 Animation 名称/时长不合法或重复：{}",
                animation.clip.name
            )
            .into());
        }
        clips.push(ClipFixture {
            name: animation.clip.name,
            version: ResourceVersion {
                asset: asset.id,
                revision: asset_revision,
            },
            duration: animation.clip.duration,
        });
    }
    if revision(port)? != baseline {
        return Err("Animation 读取期间项目版本变化".into());
    }
    clips.sort_by_key(|clip| {
        (
            if clip.name == "Cycle_720" { 0 } else { 1 },
            clip.name.clone(),
        )
    });
    Ok(clips)
}
async fn create_scene(port: &dyn ProjectSessionPort, name: &str) -> Result<AssetId> {
    applied(
        port.execute_command(
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: port.manifest().project_id,
                },
                name: name.into(),
                kind: AssetKind::Scene,
            },
            "Create FX acceptance Scene".into(),
        )
        .await?,
    )?;
    Ok(port
        .current_catalog()?
        .asset_by_path(&AssetPath::new(name)?)
        .ok_or("Scene 未创建")?
        .id)
}
async fn edit(
    port: &dyn ProjectSessionPort,
    scene: AssetId,
    request: SceneEditRequest,
) -> Result<Option<ProjectCommandResult>> {
    let prepared = scene_editor::prepare_scene_edit(
        port,
        SceneEditTarget {
            project: port.manifest().project_id,
            scene,
            expected_project_revision: revision(port)?,
        },
        request,
        "FX acceptance author command",
        &mut SystemIdGenerator,
        OperationContext::default(),
    )
    .await?;
    match prepared {
        Some(p) => Ok(Some(applied(port.apply_prepared(p).await?)?)),
        None => Ok(None),
    }
}
async fn create_entity(
    port: &dyn ProjectSessionPort,
    scene: AssetId,
    name: &str,
) -> Result<SceneEntityId> {
    let result = edit(
        port,
        scene,
        SceneEditRequest::CreateEntity {
            parent: None,
            name: name.into(),
        },
    )
    .await?
    .ok_or("未创建特效宿主实体")?;
    scene_editor::created_scene_entity(&result, scene).ok_or_else(|| "特效宿主实体身份缺失".into())
}
async fn author(port: &dyn ProjectSessionPort, asset: AssetId) -> Result<(SceneDocument, u64)> {
    let document = port
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: port.manifest().project_id,
                asset,
                expected_project_revision: revision(port)?,
                max_bytes: 16 * 1024 * 1024,
            },
            OperationContext::default(),
        )
        .await?;
    Ok((
        scene_editor::SceneProjectAdapter::new().decode(&document.document.bytes)?,
        document.document.revision,
    ))
}
async fn set_animator_speed(
    port: &dyn ProjectSessionPort,
    scene: AssetId,
    entity: SceneEntityId,
    speed: f64,
) -> Result<()> {
    let baseline = revision(port)?;
    let (document, author_revision) = author(port, scene).await?;
    let component = document
        .components
        .values()
        .find(|c| c.entity == entity && matches!(c.kind, SceneComponentKind::Animator { .. }))
        .ok_or("Animator 缺失")?;
    let request = SemanticActionRequest {
        request_id: SystemIdGenerator.generate(),
        target: scene_editor::component_ref(scene, entity, component.id),
        operation: "scene.component_property_set".parse()?,
        expected_revision: Some(author_revision),
        dry_run: false,
        arguments: BTreeMap::from([
            (
                "scene.property_name".parse()?,
                SemanticValue::Text("speed".into()),
            ),
            (
                "scene.property_value".parse()?,
                SemanticValue::Number(speed),
            ),
        ]),
    };
    let prepared = port
        .prepare_command(
            ProjectCommand::ApplySemanticAction {
                asset: scene,
                request,
            },
            "Set independent engine Animator speed".into(),
            baseline,
        )
        .await?;
    applied(port.apply_prepared(prepared).await?)?;
    Ok(())
}
async fn attach_effect(
    port: &dyn ProjectSessionPort,
    scene: AssetId,
    entity: SceneEntityId,
    effect: AssetId,
    value: &Value,
    clips: &[ClipFixture],
) -> Result<()> {
    let (document, _) = author(port, scene).await?;
    let transform = document
        .components
        .values()
        .find(|c| c.entity == entity && matches!(c.kind, SceneComponentKind::Transform(_)))
        .ok_or("锚点 Transform 缺失")?;
    let target = |component| EffectTarget::Scene {
        scene,
        entity,
        component,
        instance_path: vec![],
        model_node: None,
    };
    let anchors = value["data"]["value"]["anchors"]
        .as_array()
        .ok_or("候选锚点缺失")?
        .iter()
        .map(|anchor| -> Result<_> {
            let id = LocalId::new(anchor["id"].as_str().ok_or("锚点 ID 缺失")?)?;
            let offset: SceneTransform =
                serde_json::from_value(anchor["preview_transform"].clone())?;
            Ok((
                id,
                EffectAnchorBinding {
                    target: target(transform.id),
                    offset,
                },
            ))
        })
        .collect::<Result<BTreeMap<_, _>>>()?;
    let (clock, clip_phase_maps) = if clips.is_empty() {
        (
            EffectClockBinding::Scene {
                group: LocalId::new("preview")?,
            },
            vec![],
        )
    } else {
        let animator = document
            .components
            .values()
            .find(|c| c.entity == entity && matches!(c.kind, SceneComponentKind::Animator { .. }))
            .ok_or("机械时钟 Animator 缺失")?;
        let target = target(animator.id);
        let mappings = clips
            .iter()
            .map(|clip| -> Result<_> {
                let name = clip.name.as_str();
                let [start, end] = if name == "Cycle_720" {
                    [0, 960]
                } else if name == "Intake" {
                    [0, 240]
                } else if name == "Compression" {
                    [240, 480]
                } else if name == "Power" {
                    [480, 720]
                } else if name == "Exhaust" {
                    [720, 960]
                } else {
                    return Err(format!("未知四冲程片段标签：{name}").into());
                };
                Ok(EffectClipPhaseMap {
                    clip: AssetRef {
                        asset: clip.version.asset,
                        revision: Some(clip.version.revision),
                    },
                    target: target.clone(),
                    phase_start_tick: start,
                    phase_end_tick: end,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        (EffectClockBinding::Animator { target }, mappings)
    };
    edit(
        port,
        scene,
        SceneEditRequest::AddEffect {
            entity,
            effect: EffectComponent {
                effect: AssetRef {
                    asset: effect,
                    revision: None,
                },
                enabled: true,
                seed_override: None,
                tint: [1.; 4],
                intensity: 1.,
                anchors,
                clock,
                clip_phase_maps,
                phase_offset_ticks: 0,
            },
        },
    )
    .await?;
    Ok(())
}

async fn import_fixtures(
    port: &dyn ProjectSessionPort,
    textures: &[TextureFixture],
    effects: &[EffectFixture],
    models: &[reference::ModelFixture],
) -> Result<BTreeMap<String, AssetId>> {
    let baseline = revision(port)?;
    let sizes: Vec<u64> = textures
        .iter()
        .map(|t| t.image.as_raw().len() as u64)
        .chain(models.iter().map(|m| m.bytes.len() as u64))
        .collect();
    let total = sizes.iter().sum();
    let run = port
        .begin_import(
            ImportBudget {
                chunk_bytes: *sizes.iter().max().ok_or("资源清单为空")?,
                total_bytes: total,
                chunks: sizes.len() as u32,
            },
            baseline,
            OperationContext::default(),
        )
        .await?;
    let result: Result<_> = async {
        let mut graph = ImportCandidateGraph::default();
        let mut aliases = BTreeMap::new();
        for fixture in textures {
            let blob = port
                .stage_import_blob(&run, fixture.image.as_raw(), OperationContext::default())
                .await?;
            let key = CandidateAssetKey::new(format!("texture-{}", fixture.key))?;
            let texture = TextureAsset {
                encoding: cell_3d::asset::TextureEncoding::Raw,
                format: PixelFormat::Rgba8Unorm,
                origin: PixelOrigin::TopLeft,
                blocks: vec![DataBlock {
                    role: "pixels/0".into(),
                    blob: blob.blob_id(),
                    len: blob.len(),
                }],
                mips: vec![TextureMip {
                    width: fixture.image.width(),
                    height: fixture.image.height(),
                    chunks: vec![BlobSpan {
                        role: "pixels/0".into(),
                        offset: 0,
                        len: blob.len(),
                    }],
                }],
            };
            graph.assets.push(ImportCandidateAsset {
                key: key.clone(),
                kind: AssetKind::Texture,
                path: AssetPath::new(format!("Effects/Textures/{}.celltexture", fixture.key))?,
                display_name: fixture.key.clone(),
                tags: Default::default(),
                document: AssetDocument::new(AssetData::Texture(texture)).encode()?,
                blobs: vec![ImportCandidateBlob {
                    role: "pixels/0".into(),
                    blob,
                }],
                bindings: BTreeMap::new(),
            });
            aliases.insert(
                format!("fx.{}", fixture.key),
                ImportAssetTarget::candidate(key),
            );
        }
        for fixture in models {
            reference::stage_model(port, &run, fixture, &mut graph, &mut aliases).await?;
        }
        for fixture in effects {
            graph.assets.push(scene_editor::effect_import_candidate(
                &serde_json::to_vec(&fixture.document)?,
                CandidateAssetKey::new(fixture.key.clone())?,
                AssetPath::new(format!("Effects/{}.fx", fixture.key))?,
                &aliases,
            )?);
        }
        let seal = port.seal_import(&run, OperationContext::default()).await?;
        let prepared = port
            .prepare_import_graph(
                seal,
                graph,
                ProjectEntryRef::Project {
                    id: port.manifest().project_id,
                },
                "Atomically import native FX textures and Effect assets".into(),
                baseline,
                OperationContext::default(),
            )
            .await?;
        let ids = effects
            .iter()
            .map(|f| -> Result<_> {
                let id = prepared
                    .preview()
                    .imported_assets
                    .get(&CandidateAssetKey::new(f.key.clone())?)
                    .ok_or("Effect 候选身份未分配")?
                    .asset;
                Ok((f.key.clone(), id))
            })
            .collect::<Result<BTreeMap<_, _>>>()?;
        applied(port.apply_prepared(prepared).await?)?;
        Ok(ids)
    }
    .await;
    if let Err(original_error) = &result
        && let Err(error) = port.cancel_import(&run, OperationContext::default()).await
    {
        return Err(
            format!("Effect 导入失败且暂存清理失败：{error}; 原始错误：{original_error}").into(),
        );
    }
    result
}

fn transform(translation: [f64; 3]) -> Value {
    json!({"translation":translation,"rotation":[0,0,0,1],"scale":[1,1,1]})
}
struct EffectContent {
    resources: Value,
    anchors: Value,
    paths: Value,
    emitters: Value,
    surfaces: Value,
}
fn envelope(name: &str, duration: u32, periodic: bool, content: EffectContent) -> Value {
    let EffectContent {
        resources,
        anchors,
        paths,
        emitters,
        surfaces,
    } = content;
    json!({"schema_id":"cell.effect","schema_version":1,"data":{"kind":"effect","value":{
        "name":name,"profile":"teaching_v1","tick_rate":120,"duration_ticks":duration,
        "play_mode":if periodic {"periodic"} else {"once"},"seed":42,
        "resources":resources,"anchors":anchors,"paths":paths,"systems":[{"id":"particles","name":"ParticleSystem","enabled":true,"kind":{"type":"particle_system","definition":{"emitters":emitters}}}],"surfaces":surfaces,
        "metadata":{"description":"Cell native teaching effects; calibrated to the reference engine; not a fluid simulation.",
            "source_tool":"Cell procedural acceptance generator","baked":false}
    }}})
}
fn resource(key: &str) -> Value {
    json!({"id":key,"kind":"texture","source":{"alias":format!("fx.{key}")}})
}
fn anchor(id: &str, position: [f64; 3]) -> Value {
    json!({"id":id,"preview_transform":transform(position)})
}
fn path(id: &str, xy: &[[f64; 2]]) -> Value {
    let points: Vec<[f64; 3]> = xy.iter().map(|p| [p[0], p[1], 0.0009]).collect();
    let segments: Vec<_> = (0..points.len() - 1)
        .map(|i| {
            let a = points[i];
            let b = points[i + 1];
            let prev = points[i.saturating_sub(1)];
            let next = points[(i + 2).min(points.len() - 1)];
            [
                a,
                std::array::from_fn(|c| a[c] + (b[c] - prev[c]) / 6.),
                std::array::from_fn(|c| b[c] - (next[c] - a[c]) / 6.),
                b,
            ]
        })
        .collect();
    json!({"id":id,"segments":segments})
}
fn native_effects() -> Result<Vec<EffectFixture>> {
    let inlet = path(
        "inlet",
        &[
            [-0.08, 0.186],
            [-0.07083067, 0.18628214],
            [-0.06204082, 0.18838368],
            [-0.05429595, 0.19308673],
            [-0.05004412, 0.20086765],
            [-0.05071115, 0.20996593],
            [-0.05282621, 0.21824678],
            [-0.05696811, 0.22591072],
            [-0.04807664, 0.22767312],
            [-0.03902813, 0.22891427],
            [-0.02986311, 0.22851579],
            [-0.02069808, 0.22811731],
            [-0.01423762, 0.22273268],
            [-0.00890552, 0.21526772],
        ],
    );
    let outlet = path(
        "outlet",
        &[
            [0.005, 0.221],
            [0.00890552, 0.21526772],
            [0.01423762, 0.22273268],
            [0.02069808, 0.22811731],
            [0.02986311, 0.22851579],
            [0.03902813, 0.22891427],
            [0.04807664, 0.22767312],
            [0.05696811, 0.22591072],
            [0.05282621, 0.21824678],
            [0.05071115, 0.20996593],
            [0.05004412, 0.20086765],
            [0.05429595, 0.19308673],
            [0.06204082, 0.18838368],
            [0.07083067, 0.18628214],
            [0.08, 0.186],
        ],
    );
    let intake = json!({"id":"intake","anchor":"engine","transform":transform([0.;3]),"space":"anchor_local",
        "window":[0,240],"rate_per_second":180,"bursts":[],"lifetime_ticks":[42,54],
        "motion":{"kind":"path","path":"inlet","radius":0.0012},
        "output":{"texture":"smoke","blend":"alpha","intensity":1.4},
        "size_over_life":[{"u":0,"value":0.0038},{"u":0.6,"value":0.0052},{"u":1,"value":0.0058}],
        "color_over_life":[{"u":0,"value":[0.035,0.32,1.,0.]},{"u":0.1,"value":[0.035,0.32,1.,0.72]},
            {"u":0.8,"value":[0.07,0.5,1.,0.58]},{"u":1,"value":[0.12,0.6,1.,0.]}]});
    let exhaust = json!({"id":"exhaust","anchor":"engine","transform":transform([0.;3]),"space":"anchor_local",
        "window":[720,960],"rate_per_second":180,"bursts":[],"lifetime_ticks":[54,72],
        "motion":{"kind":"path","path":"outlet","radius":0.0015},
        "output":{"texture":"smoke","blend":"alpha","intensity":1.2},
        "size_over_life":[{"u":0,"value":0.004},{"u":0.7,"value":0.006},{"u":1,"value":0.009}],
        "color_over_life":[{"u":0,"value":[1.,0.06,0.02,0.]},{"u":0.1,"value":[1.,0.08,0.02,0.72]},
            {"u":0.65,"value":[0.38,0.31,0.28,0.6]},{"u":1,"value":[0.35,0.35,0.35,0.]}]});
    let ignition = json!({"id":"ignition","anchor":"plug","transform":transform([0.;3]),"space":"anchor_local",
        "window":[480,481],"rate_per_second":0,"bursts":[{"tick":480,"count":32}],"lifetime_ticks":[8,16],
        "motion":{"kind":"ballistic","speed":[0.015,0.055],"cone_degrees":180,"acceleration":[0,0,0]},
        "output":{"texture":"spark","blend":"additive","intensity":5},
        "size_over_life":[{"u":0,"value":0.0025},{"u":0.2,"value":0.004},{"u":1,"value":0}],
        "color_over_life":[{"u":0,"value":[1.,0.9,0.55,1.]},{"u":0.35,"value":[1.,0.55,0.12,0.9]},{"u":1,"value":[1.,0.12,0.015,0.]}]});
    // Preserve the fixture's neighboring f64 values for the 90-degree X rotation.
    let combustion_rotation = json!([
        std::f64::consts::FRAC_1_SQRT_2.next_down(),
        0,
        0,
        std::f64::consts::FRAC_1_SQRT_2,
    ]);
    let combustion = json!({"id":"combustion","anchor":"engine","space":"anchor_local",
        "transform":{"translation":[0,0.211,0.0009],"rotation":combustion_rotation,"scale":[1,1,1]},
        "window":[480,690],"rate_per_second":36,"bursts":[],"lifetime_ticks":[18,30],
        "motion":{"kind":"ballistic","speed":[0.006,0.025],"cone_degrees":40,"acceleration":[0,0,0]},
        "output":{"texture":"flame-atlas","blend":"additive","intensity":2.2,
            "flipbook":{"columns":4,"rows":4,"first_frame":0,"frame_count":16,"padding_pixels":2,
                "order":"row_major_top_left","sampling":{"mode":"lifetime"}}},
        "size_over_life":[{"u":0,"value":0.004},{"u":0.35,"value":0.015},{"u":1,"value":0.020}],
        "color_over_life":[{"u":0,"value":[1,0.7,0.3,0]},{"u":0.12,"value":[1,0.65,0.22,0.7]},
            {"u":0.55,"value":[1,0.25,0.03,0.4]},{"u":1,"value":[1,0.08,0.015,0]}]});
    let surface = json!({"id":"cylinder-flow","anchor":"engine","transform":transform([0.,0.220,0.]),
        "window":[240,720],"geometry":{"kind":"cylinder_shell","radius":0.0195,"height":0.05,"segments":48,"pivot":"top"},
        "output":{"texture":"flow","blend":"additive","intensity":1.8,
            "uv":{"scale":[3,1],"offset":[0,0],"rotation_degrees":0,"scroll_per_second":[0,0.55],
                "rotation_speed_degrees":0,"address":"repeat"}},
        "color_over_phase":[{"u":0,"value":[0.025,0.25,1.,0.]},{"u":0.05,"value":[0.025,0.25,1.,0.26]},
            {"u":0.49,"value":[0.05,0.4,1.,0.4]},{"u":0.5,"value":[1.,0.25,0.035,0.8]},
            {"u":0.7,"value":[1.,0.1,0.015,0.4]},{"u":1,"value":[0.7,0.08,0.025,0.]}],
        "scale_over_phase":[{"u":0,"value":[1,1,1]},{"u":0.25,"value":[1,0.52,1]},
            {"u":0.5,"value":[1,0.04,1]},{"u":0.75,"value":[1,0.52,1]},{"u":1,"value":[1,1,1]}]});
    let mut fixtures = vec![];
    for (key, paths, emitters, surfaces, resources, anchors) in [
        (
            "EngineCycle",
            json!([inlet, outlet]),
            json!([intake, exhaust, ignition, combustion]),
            json!([surface]),
            json!([
                resource("smoke"),
                resource("spark"),
                resource("flow"),
                resource("flame-atlas")
            ]),
            json!([anchor("engine", [0.; 3]), anchor("plug", PLUG)]),
        ),
        (
            "Intake",
            json!([inlet]),
            json!([intake]),
            json!([]),
            json!([resource("smoke")]),
            json!([anchor("engine", [0.; 3])]),
        ),
        (
            "Exhaust",
            json!([outlet]),
            json!([exhaust]),
            json!([]),
            json!([resource("smoke")]),
            json!([anchor("engine", [0.; 3])]),
        ),
        (
            "Ignition",
            json!([]),
            json!([ignition]),
            json!([]),
            json!([resource("spark")]),
            json!([anchor("plug", PLUG)]),
        ),
        (
            "CylinderUV",
            json!([]),
            json!([]),
            json!([surface]),
            json!([resource("flow")]),
            json!([anchor("engine", [0.; 3])]),
        ),
    ] {
        fixtures.push(EffectFixture {
            key: key.into(),
            document: envelope(
                key,
                PERIOD,
                true,
                EffectContent {
                    resources,
                    anchors,
                    paths,
                    emitters,
                    surfaces,
                },
            ),
        });
    }
    fixtures.push(EffectFixture { key:"NativeFlipbook".into(), document:flipbook_effect("NativeFlipbook", "flame-atlas", 16, json!({
        "description":"Cell native procedural flame atlas; not exported or baked by any third-party application.",
        "source_tool":"Cell procedural acceptance generator","baked":false,
    })) });
    Ok(fixtures)
}
fn flipbook_effect(name: &str, texture: &str, fps: u32, metadata: Value) -> Value {
    let duration = (16_u32 * 120).div_ceil(fps);
    let mut document = envelope(
        name,
        duration,
        false,
        EffectContent {
            resources: json!([resource(texture)]),
            anchors: json!([anchor("root", [0.; 3])]),
            paths: json!([]),
            emitters: json!([]),
            surfaces: json!([{"id":"flipbook","anchor":"root","transform":transform([0.,0.065,0.]),
            "window":[0,duration],"geometry":{"kind":"quad","size":[0.13,0.13]},
            "output":{"texture":texture,"blend":"alpha","intensity":1,
                "flipbook":{"columns":4,"rows":4,"first_frame":0,"frame_count":16,"padding_pixels":2,
                    "order":"row_major_top_left","sampling":{"mode":"fps","fps":fps,"wrap":"clamp"}}},
            "color_over_phase":[{"u":0,"value":[1,1,1,1]},{"u":1,"value":[1,1,1,1]}],
            "scale_over_phase":[{"u":0,"value":[1,1,1]},{"u":1,"value":[1,1,1]}]}]),
        },
    );
    document["data"]["value"]["metadata"] = metadata;
    document
}

fn native_textures() -> Vec<TextureFixture> {
    let mut textures = Vec::new();
    for key in ["smoke", "spark", "flow", "flame-atlas"] {
        let edge = if key == "flame-atlas" { 512 } else { 128 };
        let image = RgbaImage::from_fn(edge, edge, |x, y| {
            let (u, v, phase) = if key == "flame-atlas" {
                let frame = (y / 128) * 4 + x / 128;
                let u = ((x % 128).clamp(2, 125) - 2) as f64 / 123.;
                let v = ((y % 128).clamp(2, 125) - 2) as f64 / 123.;
                (u * 2. - 1., v * 2. - 1., frame as f64 / 15.)
            } else {
                (
                    (x as f64 + 0.5) / edge as f64 * 2. - 1.,
                    (y as f64 + 0.5) / edge as f64 * 2. - 1.,
                    0.,
                )
            };
            let radial = (1. - (u * u + v * v)).max(0.);
            let (rgb, alpha) = match key {
                "smoke" => {
                    let wisps =
                        0.82 + 0.1 * (u * 8. + v * 6.).sin() + 0.08 * (u * 13. - v * 9.).cos();
                    ([255., 255., 255.], radial.powf(2.4) * wisps)
                }
                "spark" => {
                    let core = (-18. * (u * u + v * v)).exp();
                    let cross = ((-90. * u * u - 4. * v * v).exp()
                        + (-90. * v * v - 4. * u * u).exp())
                        * 0.2;
                    ([255., 255., 255.], (core + cross) * radial)
                }
                "flow" => {
                    let bands =
                        ((v * std::f64::consts::TAU * 2. + (u * 7.).sin() * 0.7).sin() * 0.5 + 0.5)
                            .powf(4.);
                    ([255., 255., 255.], 0.12 + 0.65 * bands)
                }
                _ => {
                    let t = phase;
                    let center = 0.13 * (t * 17. + v * 7.).sin() * (1. - v) * 0.5;
                    let width = 0.22 + 0.32 * (1. - v.abs()) + 0.12 * (t * 8. + v * 9.).sin();
                    let shape = (1. - ((u - center) / width.max(0.12)).powi(2)).max(0.);
                    let envelope = (1. - v * v).max(0.).powf(1.8) * (1. - t).powf(0.35);
                    let heat = (1. - v) * 0.5;
                    (
                        [255., 90. + 150. * heat, 15. + 120. * heat.powi(3)],
                        shape.powf(1.8) * envelope,
                    )
                }
            };
            Rgba([
                rgb[0] as u8,
                rgb[1] as u8,
                rgb[2] as u8,
                (alpha.clamp(0., 1.) * 255.).round() as u8,
            ])
        });
        textures.push(TextureFixture {
            key: key.into(),
            image,
            source: json!({"kind":"cell_native_procedural",
            "baked":false,"alpha":"straight","color_space":"srgb","third_party":false}),
        });
    }
    textures
}

fn append_interop(
    directory: Option<&Path>,
    textures: &mut Vec<TextureFixture>,
    effects: &mut Vec<EffectFixture>,
) -> Result<Value> {
    let mut records = Vec::new();
    for tool in ["blender", "unity", "unreal"] {
        let Some(root) = directory.map(|p| p.join(tool)) else {
            records.push(json!({"tool":tool,"status":"not_provided","visual":"pending"}));
            continue;
        };
        let manifest_path = root.join("manifest.json");
        if !manifest_path.is_file() {
            records.push(json!({"tool":tool,"status":"not_available","visual":"pending"}));
            continue;
        }
        if std::fs::metadata(&manifest_path)?.len() > 1024 * 1024 {
            return Err("交换 manifest 超预算".into());
        }
        let manifest: Value = serde_json::from_slice(&std::fs::read(&manifest_path)?)?;
        if manifest["status"] != "rendered_and_pixel_checked"
            || manifest["baked"] != true
            || manifest["alpha"] != "straight"
            || manifest["color_space"] != "srgb"
            || manifest["width"] != 512
            || manifest["height"] != 512
            || manifest["columns"] != 4
            || manifest["rows"] != 4
            || manifest["frame_count"] != 16
            || manifest["first_frame"] != 0
            || manifest["padding_pixels"] != 2
            || manifest["order"] != "row_major_top_left"
        {
            return Err(
                format!("{tool} 交换样本未满足已验证的 4×4 straight-alpha atlas 合同").into(),
            );
        }
        let atlas_path = root.join("atlas.png");
        if std::fs::metadata(&atlas_path)?.len() > 16 * 1024 * 1024 {
            return Err("交换 atlas 超预算".into());
        }
        let bytes = std::fs::read(&atlas_path)?;
        let digest = manifest["sha256"]
            .as_str()
            .ok_or("交换 atlas 缺少 SHA256")?;
        if digest.len() != 64
            || !digest.bytes().all(|b| b.is_ascii_hexdigit())
            || !digest.eq_ignore_ascii_case(&BlobId::for_bytes(&bytes).hex())
        {
            return Err(format!("{tool} atlas 摘要与来源 manifest 不一致").into());
        }
        let image =
            image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)?.to_rgba8();
        if image.dimensions() != (512, 512)
            || !image.pixels().any(|p| p[3] > 0)
            || !image.pixels().any(|p| p[3] > 0 && p[3] < 255)
        {
            return Err(format!("{tool} atlas 尺寸/透明像素验证失败").into());
        }
        let fps = manifest["fps"]
            .as_u64()
            .filter(|n| *n > 0 && *n <= 120)
            .ok_or("交换采样率无效")? as u32;
        let blend = match manifest.get("recommended_blend") {
            None => "alpha",
            Some(Value::String(value)) if value == "alpha" || value == "additive" => value.as_str(),
            _ => return Err(format!("{tool} 交换混合模式无效").into()),
        };
        let intensity = match manifest.get("recommended_intensity") {
            None => 1.,
            Some(value) => value
                .as_f64()
                .filter(|v| v.is_finite() && (0. ..=16.).contains(v))
                .ok_or("交换亮度归一化系数无效")?,
        };
        if manifest["alpha_source"] == "derived_from_additive_radiance"
            && (blend != "additive" || intensity <= 0.)
        {
            return Err("加法辐亮度 atlas 必须使用 additive 和正亮度恢复系数".into());
        }
        let key = format!("interop-{tool}");
        let effect_key = format!("Interop-{tool}");
        let metadata = json!({"description":"External baked appearance; fixed source camera/lighting. Particle behavior is not imported.",
            "source_tool":manifest["source_tool"],"source_version":manifest["source_version"],
            "bake_view":manifest["bake_view"],"license_note":manifest["license_note"],"baked":true});
        let mut document = flipbook_effect(&effect_key, &key, fps, metadata);
        document["data"]["value"]["surfaces"][0]["output"]["blend"] = json!(blend);
        document["data"]["value"]["surfaces"][0]["output"]["intensity"] = json!(intensity);
        effects.push(EffectFixture {
            key: effect_key.clone(),
            document,
        });
        textures.push(TextureFixture {
            key,
            image,
            source: manifest.clone(),
        });
        records.push(
            json!({"tool":tool,"status":"verified_atlas_imported","manifest":manifest,
            "cell_native_visual":"pending","effect":effect_key}),
        );
    }
    Ok(Value::Array(records))
}

/// Hide precisely the reviewed source FX node meshes, retaining node indices, hierarchy,
/// mechanical data, materials, BIN bytes and all remaining animation channels.
fn mechanical_only_glb(bytes: &[u8]) -> Result<(Vec<u8>, Value)> {
    if bytes.len() < 20
        || &bytes[..4] != b"glTF"
        || u32::from_le_bytes(bytes[4..8].try_into()?) != 2
        || u32::from_le_bytes(bytes[8..12].try_into()?) as usize != bytes.len()
    {
        return Err("四冲程来源不是完整 GLB v2".into());
    }
    let json_len = u32::from_le_bytes(bytes[12..16].try_into()?) as usize;
    let end = 20usize
        .checked_add(json_len)
        .filter(|end| *end <= bytes.len())
        .ok_or("GLB JSON 块越界")?;
    if &bytes[16..20] != b"JSON" {
        return Err("GLB 首块不是 JSON".into());
    }
    let mut document: Value = serde_json::from_slice(&bytes[20..end])?;
    let nodes = document["nodes"].as_array_mut().ok_or("GLB 缺少 nodes")?;
    if nodes.len() <= 266
        || nodes[266]["scale"].as_array().is_none_or(|scale| {
            scale.len() != 3
                || scale
                    .iter()
                    .any(|v| v.as_f64().is_none_or(|v| (v - 0.03).abs() > 1e-8))
        })
    {
        return Err("来源不是已标定的 Petrol Engine V3，拒绝按固定 node 白名单处理".into());
    }
    let ids: Vec<usize> = (2..=37).chain(44..=71).chain([73]).collect();
    let mut removed = Vec::new();
    for &id in &ids {
        let node = &mut nodes[id];
        let name = node["name"]
            .as_str()
            .ok_or("白名单节点缺少名称")?
            .to_string();
        let expected = if id <= 37 {
            "CHARGE"
        } else if id <= 71 {
            "FLOW"
        } else {
            "IGNITION"
        };
        if !name.contains(expected) || node.get("mesh").is_none() {
            return Err(format!("来源 node {id} 不匹配已审阅 FX 身份：{name}").into());
        }
        let mesh = node
            .as_object_mut()
            .ok_or("GLB node 不是对象")?
            .remove("mesh");
        removed.push(json!({"node":id,"name":name,"mesh":mesh}));
    }
    let mut removed_channels = 0usize;
    let mut clip_counts = Vec::new();
    for animation in document["animations"]
        .as_array_mut()
        .ok_or("GLB 没有动画")?
    {
        let channels = animation["channels"]
            .as_array_mut()
            .ok_or("动画缺少 channels")?;
        let before = channels.len();
        channels.retain(|channel| {
            channel["target"]["node"]
                .as_u64()
                .is_none_or(|n| !ids.contains(&(n as usize)))
        });
        if channels.is_empty() {
            return Err("过滤旧 FX 后机械片段为空".into());
        }
        removed_channels += before - channels.len();
        clip_counts.push(json!({"clip":animation["name"],"removed":before-animation["channels"].as_array().unwrap().len(),
            "retained":animation["channels"].as_array().unwrap().len()}));
    }
    let mut json = serde_json::to_vec(&document)?;
    while json.len() % 4 != 0 {
        json.push(b' ');
    }
    let total = 20usize
        .checked_add(json.len())
        .and_then(|v| v.checked_add(bytes.len() - end))
        .ok_or("GLB 输出长度溢出")?;
    let mut output = Vec::with_capacity(total);
    output.extend_from_slice(b"glTF");
    output.extend_from_slice(&2u32.to_le_bytes());
    output.extend_from_slice(&u32::try_from(total)?.to_le_bytes());
    output.extend_from_slice(&u32::try_from(json.len())?.to_le_bytes());
    output.extend_from_slice(b"JSON");
    output.extend(json);
    output.extend_from_slice(&bytes[end..]);
    let evidence = json!({"removed_node_meshes":removed,"removed_animation_channels":removed_channels,
        "clips":clip_counts,"node_indices_preserved":true,"remaining_glb_chunks_byte_identical":true,
        "source_root_scale":0.03,"calibrated_bounds_metres":[[-0.082,0.001,-0.048],[0.083,0.30045,0.035]],
        "spark_metres":PLUG,"cylinder_shell_top_y":0.220,"cylinder_shell_radius":0.0195,
        "cylinder_shell_height":0.05,"original_source_modified":false});
    Ok((output, evidence))
}
fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    std::fs::create_dir_all(path.parent().ok_or("输出文件缺少父目录")?)?;
    let mut file = OpenOptions::new().create_new(true).write(true).open(path)?;
    file.write_all(bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_filter_preserves_mechanics_indices_and_binary_chunks() {
        let mut nodes = (0..267)
            .map(|i| json!({"name":format!("Mechanical {i}"),"mesh":i}))
            .collect::<Vec<_>>();
        let removed: Vec<_> = (2..=37).chain(44..=71).chain([73]).collect();
        for &id in &removed {
            nodes[id]["name"] = json!(if id <= 37 {
                format!("CHARGE {id}")
            } else if id <= 71 {
                format!("FLOW {id}")
            } else {
                "IGNITION • spark".into()
            });
        }
        nodes[266]["scale"] = json!([
            0.029999999329447746,
            0.029999999329447746,
            0.029999999329447746
        ]);
        let channels = removed
            .iter()
            .chain([100].iter())
            .map(|id| json!({"sampler":0,"target":{"node":id,"path":"rotation"}}))
            .collect::<Vec<_>>();
        let original = json!({"asset":{"version":"2.0"},"nodes":nodes,
            "animations":[{"name":"Cycle_720","channels":channels,"samplers":[]}]});
        let mut json = serde_json::to_vec(&original).unwrap();
        while !json.len().is_multiple_of(4) {
            json.push(b' ');
        }
        let binary = [4u32.to_le_bytes().as_slice(), b"BIN\0", &[1, 2, 3, 4]].concat();
        let length = 20 + json.len() + binary.len();
        let mut glb = b"glTF".to_vec();
        glb.extend(2u32.to_le_bytes());
        glb.extend((length as u32).to_le_bytes());
        glb.extend((json.len() as u32).to_le_bytes());
        glb.extend(b"JSON");
        glb.extend(json);
        glb.extend(&binary);
        let before = glb.clone();
        let (prepared, report) = mechanical_only_glb(&glb).unwrap();
        assert_eq!(glb, before);
        let n = u32::from_le_bytes(prepared[12..16].try_into().unwrap()) as usize;
        let decoded: Value = serde_json::from_slice(&prepared[20..20 + n]).unwrap();
        assert_eq!(decoded["nodes"].as_array().unwrap().len(), 267);
        for id in 0..267 {
            if removed.contains(&id) {
                assert!(decoded["nodes"][id].get("mesh").is_none());
                assert_eq!(decoded["nodes"][id]["name"], original["nodes"][id]["name"]);
            } else {
                let mut actual = decoded["nodes"][id].clone();
                let mut expected = original["nodes"][id].clone();
                // serde_json's decimal parse can move a source f64 by one ULP. Geometry BIN,
                // node identities, mesh indices and all non-TRS fields remain exact below.
                for field in ["translation", "rotation", "scale", "matrix"] {
                    let a = actual.as_object_mut().unwrap().remove(field);
                    let b = expected.as_object_mut().unwrap().remove(field);
                    match (a, b) {
                        (None, None) => {}
                        (Some(Value::Array(a)), Some(Value::Array(b))) => {
                            assert_eq!(a.len(), b.len());
                            for (a, b) in a.iter().zip(&b) {
                                let (a, b) = (a.as_f64().unwrap(), b.as_f64().unwrap());
                                let tolerance = 4. * f64::EPSILON * b.abs().max(f64::MIN_POSITIVE);
                                assert!(
                                    (a - b).abs() <= tolerance,
                                    "node {id} {field}: {a} != {b}"
                                );
                            }
                        }
                        values => panic!("node {id} changed {field}: {values:?}"),
                    }
                }
                assert_eq!(actual, expected);
            }
        }
        assert_eq!(
            decoded["animations"][0]["channels"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            decoded["animations"][0]["channels"][0]["target"]["node"],
            100
        );
        assert_eq!(&prepared[20 + n..], &binary);
        assert_eq!(report["removed_animation_channels"], 65);
    }
    #[test]
    fn native_effect_candidates_are_strict_and_seekable() {
        for fixture in native_effects().unwrap() {
            let doc =
                AssetDocument::decode(&serde_json::to_vec(&fixture.document).unwrap()).unwrap();
            let AssetData::Effect(effect) = doc.data else {
                panic!("effect")
            };
            let program = effect.compile().unwrap();
            for ticks in [0., 120., 240., 480., 720., 959., 960., -1.] {
                let a = program
                    .evaluate(
                        TimeSample::from_ticks(ticks, 0).unwrap(),
                        &Default::default(),
                    )
                    .unwrap();
                let b = program
                    .evaluate(
                        TimeSample::from_ticks(ticks, 10).unwrap(),
                        &Default::default(),
                    )
                    .unwrap();
                assert_eq!(a, b, "{} at {ticks}", fixture.key);
            }
        }
    }
    #[test]
    fn direct_seek_to_ignition_shows_spark_without_prior_playback() {
        let fixture = native_effects()
            .unwrap()
            .into_iter()
            .find(|f| f.key == "Ignition")
            .unwrap();
        let AssetData::Effect(effect) =
            AssetDocument::decode(&serde_json::to_vec(&fixture.document).unwrap())
                .unwrap()
                .data
        else {
            panic!("Effect")
        };
        let program = effect.compile().unwrap();
        let before = program
            .evaluate(
                TimeSample::from_ticks(479.999, 0).unwrap(),
                &Default::default(),
            )
            .unwrap();
        assert!(before.particles.is_empty());
        let spark = program
            .evaluate(
                TimeSample::from_ticks(480., 1).unwrap(),
                &Default::default(),
            )
            .unwrap();
        assert_eq!(spark.particles.len(), 32);
        assert!(
            spark
                .particles
                .iter()
                .all(|p| p.position == PLUG && p.color[3] > 0.)
        );
        let after = program
            .evaluate(
                TimeSample::from_ticks(496., 2).unwrap(),
                &Default::default(),
            )
            .unwrap();
        assert!(after.particles.is_empty());
    }
    #[test]
    fn generated_sprites_have_straight_alpha_and_real_atlas_padding() {
        for fixture in native_textures() {
            assert!(fixture.image.pixels().any(|p| p[3] > 0 && p[3] < 255));
            if fixture.key == "flame-atlas" {
                for y in 0..512 {
                    for cell in 0..4 {
                        assert_eq!(
                            fixture.image.get_pixel(cell * 128, y),
                            fixture.image.get_pixel(cell * 128 + 2, y)
                        );
                        assert_eq!(
                            fixture.image.get_pixel(cell * 128 + 127, y),
                            fixture.image.get_pixel(cell * 128 + 125, y)
                        );
                    }
                }
            }
        }
    }
}
