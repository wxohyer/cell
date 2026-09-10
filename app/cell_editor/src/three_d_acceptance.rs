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
        port.manifest().project_id,
        scene,
        revision(port)?,
        SceneSnapshotLimits::default(),
        OperationContext::default(),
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
        project_id,
        scene,
        revision(reopened.as_ref())?,
        SceneSnapshotLimits::default(),
        OperationContext::default(),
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

fn encode_glb(source: &Value, bin: &[u8]) -> Vec<u8> {
    let mut json = serde_json::to_vec(source).unwrap();
    while json.len() % 4 != 0 {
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
