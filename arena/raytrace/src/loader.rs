//! Native CPU source-loading worker. Only derived previews are changed; source
//! files and the frozen base model never acquire stage/environment modifications.
use crate::{
    adapters, asset_prep,
    input::{TraceEnvironment, TraceScene},
    prepare::{self, PreparedScene},
    stage::{self, StageOptions},
};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Debug)]
pub struct FrozenModel {
    pub path: PathBuf,
    pub bytes: Arc<[u8]>,
    pub diagnostics: Vec<String>,
}
#[derive(Clone, Debug)]
pub enum ModelSource {
    Cornell,
    Materials,
    File(PathBuf),
    Frozen(Arc<FrozenModel>),
    Dialog,
    Existing(Arc<TraceScene>),
}
#[derive(Clone, Debug)]
pub enum EnvironmentSource {
    Original,
    None,
    File(PathBuf),
    Dialog,
}
#[derive(Clone, Debug)]
pub struct LoadRequest {
    pub model: ModelSource,
    pub environment: EnvironmentSource,
    pub stage: StageOptions,
    pub selected_scene: Option<u32>,
    /// Retained only when recomposing the same frozen model.
    pub source_views: Option<Arc<crate::source_camera::SourceViewMetadata>>,
    pub frozen_model: Option<Arc<FrozenModel>>,
}
pub struct LoadedScene {
    /// Original model, before any temporary environment or stage choices.
    pub base: Arc<TraceScene>,
    pub scene: TraceScene,
    pub prepared: Arc<PreparedScene>,
    /// Present for File/Dialog; Existing leaves the app's previous path in place.
    pub model_path: Option<PathBuf>,
    /// Present for File/Dialog environment choices.
    pub environment_path: Option<PathBuf>,
    pub keep_camera: bool,
    pub source_views: Option<Arc<crate::source_camera::SourceViewMetadata>>,
    pub frozen_model: Option<Arc<FrozenModel>>,
}

/// Run on a CPU worker, never synchronously from a UI callback. The caller must
/// discard results whose request generation is no longer current. File dialogs
/// are modal and cannot be interrupted by the callback; cancellation is checked
/// immediately after they close and throughout subsequent reads/preparation.
pub fn load(request: LoadRequest, cancelled: &dyn Fn() -> bool) -> Result<LoadedScene, String> {
    load_with_scene_choices(request, cancelled, &|_, _| {})
}

pub fn load_with_scene_choices(
    request: LoadRequest,
    cancelled: &dyn Fn() -> bool,
    choices: &dyn Fn(Arc<FrozenModel>, Vec<crate::source_camera::SourceSceneChoice>),
) -> Result<LoadedScene, String> {
    check_cancel(cancelled)?;
    let keep_camera = matches!(&request.model, ModelSource::Existing(_));
    let (base, model_path, source_views, frozen_model) = match request.model {
        ModelSource::Cornell => (Arc::new(crate::samples::cornell_box()), None, None, None),
        ModelSource::Materials => (
            Arc::new(crate::samples::material_spheres()),
            None,
            None,
            None,
        ),
        ModelSource::Existing(scene) => (scene, None, request.source_views, request.frozen_model),
        ModelSource::Frozen(model) => {
            load_frozen_model(model, request.selected_scene, cancelled, choices)?
        }
        ModelSource::File(path) => load_model(path, request.selected_scene, cancelled, choices)?,
        ModelSource::Dialog => {
            let path = rfd::FileDialog::new()
                .add_filter("GLB", &["glb"])
                .pick_file()
                .ok_or("已取消模型文件选择")?;
            check_cancel(cancelled)?;
            load_model(path, request.selected_scene, cancelled, choices)?
        }
    };
    check_cancel(cancelled)?;
    // Compose clones the base once. Environment replacement then moves its data
    // into that derived scene, avoiding a second clone of mesh/texture arrays.
    let mut scene = stage::compose_with_cancel(&base, request.stage, cancelled)?;
    let environment_path = match request.environment {
        EnvironmentSource::Original => None,
        EnvironmentSource::None => {
            scene.environment = TraceEnvironment {
                width: 1,
                height: 1,
                pixels: vec![[0.; 3]],
                intensity: 0.,
                rotation: 0.,
            };
            scene
                .diagnostics
                .push("临时关闭环境照明；模型原始环境未改变。".into());
            None
        }
        EnvironmentSource::File(path) => Some(load_environment(&mut scene, path, cancelled)?),
        EnvironmentSource::Dialog => {
            let path = rfd::FileDialog::new()
                .add_filter("HDR / OpenEXR", &["hdr", "exr"])
                .pick_file()
                .ok_or("已取消环境文件选择")?;
            check_cancel(cancelled)?;
            Some(load_environment(&mut scene, path, cancelled)?)
        }
    };
    check_cancel(cancelled)?;
    let prepared = Arc::new(prepare::prepare_with_cancel(&scene, cancelled)?);
    check_cancel(cancelled)?;
    Ok(LoadedScene {
        base,
        scene,
        prepared,
        model_path,
        environment_path,
        keep_camera,
        source_views,
        frozen_model,
    })
}

fn load_model(
    path: PathBuf,
    selected_scene: Option<u32>,
    cancelled: &dyn Fn() -> bool,
    choices: &dyn Fn(Arc<FrozenModel>, Vec<crate::source_camera::SourceSceneChoice>),
) -> Result<
    (
        Arc<TraceScene>,
        Option<PathBuf>,
        Option<Arc<crate::source_camera::SourceViewMetadata>>,
        Option<Arc<FrozenModel>>,
    ),
    String,
> {
    let path = path
        .canonicalize()
        .map_err(|error| format!("模型 {}: {error}", path.display()))?;
    let model = asset_prep::prepare_model(&path, cancelled)?;
    check_cancel(cancelled)?;
    load_frozen_model(
        Arc::new(FrozenModel {
            path,
            bytes: model.bytes.into(),
            diagnostics: model.diagnostics,
        }),
        selected_scene,
        cancelled,
        choices,
    )
}
fn load_frozen_model(
    model: Arc<FrozenModel>,
    selected_scene: Option<u32>,
    cancelled: &dyn Fn() -> bool,
    choices: &dyn Fn(Arc<FrozenModel>, Vec<crate::source_camera::SourceSceneChoice>),
) -> Result<
    (
        Arc<TraceScene>,
        Option<PathBuf>,
        Option<Arc<crate::source_camera::SourceViewMetadata>>,
        Option<Arc<FrozenModel>>,
    ),
    String,
> {
    choices(
        model.clone(),
        crate::source_camera::scene_choices(&model.bytes, cancelled)?,
    );
    let imported = pollster::block_on(adapters::import_preview(
        &model.bytes,
        selected_scene,
        cancelled,
    ))?;
    check_cancel(cancelled)?;
    let mut scene = imported.scene;
    scene.diagnostics.extend(model.diagnostics.clone());
    Ok((
        Arc::new(scene),
        Some(model.path.clone()),
        Some(Arc::new(imported.source)),
        Some(model),
    ))
}

fn load_environment(
    scene: &mut TraceScene,
    path: PathBuf,
    cancelled: &dyn Fn() -> bool,
) -> Result<PathBuf, String> {
    let path = path
        .canonicalize()
        .map_err(|error| format!("环境 {}: {error}", path.display()))?;
    let bytes = read_hdr_bytes(&path, cancelled)?;
    let environment = crate::environment_decode::import_environment(&bytes)?;
    check_cancel(cancelled)?;
    scene.environment = environment;
    scene.diagnostics.push(format!(
        "临时环境：{}；{}×{} 线性 HDR/EXR，源文件只读。",
        path.display(),
        scene.environment.width,
        scene.environment.height
    ));
    Ok(path)
}

fn check_cancel(cancelled: &dyn Fn() -> bool) -> Result<(), String> {
    if cancelled() {
        Err("场景准备已取消".into())
    } else {
        Ok(())
    }
}

/// Convert the canonical source pose once, after the prepared scene has chosen its origin.
pub fn source_trace_camera(
    camera: &crate::source_camera::SourceCamera,
    origin: [f64; 3],
) -> Result<crate::input::TraceCamera, String> {
    use crate::{
        input::{TraceCamera, TraceProjection},
        source_camera::SourceProjection,
    };
    let pose = camera.pose.ok_or_else(|| {
        camera
            .unavailable_reason
            .clone()
            .unwrap_or("Source camera pose is unavailable".into())
    })?;
    let position: [f32; 3] = std::array::from_fn(|i| (pose.position[i] - origin[i]) as f32);
    let target: [f32; 3] =
        std::array::from_fn(|i| (pose.position[i] - origin[i] + pose.forward[i]) as f32);
    let up = pose.up.map(|v| v as f32);
    let mut result = TraceCamera {
        position,
        target,
        up,
        ..Default::default()
    };
    match camera.projection {
        SourceProjection::Perspective {
            yfov_radians,
            aspect_ratio,
            znear,
            zfar,
        } => {
            result.fov_y = yfov_radians.to_degrees() as f32;
            result.aspect_ratio = aspect_ratio.map(|v| v as f32);
            result.near = znear as f32;
            result.far = zfar.map(|v| v as f32);
        }
        SourceProjection::Orthographic {
            xmag,
            ymag,
            znear,
            zfar,
        } => {
            result.projection = TraceProjection::Orthographic {
                half_height: ymag as f32,
            };
            result.aspect_ratio = Some((xmag / ymag) as f32);
            result.near = znear as f32;
            result.far = Some(zfar as f32);
        }
    }
    if !position
        .into_iter()
        .chain(target)
        .chain(up)
        .all(f32::is_finite)
        || position == target
        || !result.near.is_finite()
        || result.near < 0.
        || result
            .far
            .is_some_and(|v| !v.is_finite() || v <= result.near || v <= 0.)
        || result
            .aspect_ratio
            .is_some_and(|v| !v.is_finite() || v <= 0. || v > 1e6)
        || match result.projection {
            TraceProjection::Perspective => {
                !result.fov_y.is_finite()
                    || !(0.001..179.).contains(&result.fov_y)
                    || result.near < 0.
            }
            TraceProjection::Orthographic { half_height } => {
                !half_height.is_finite() || half_height <= 0.
            }
        }
    {
        return Err("Source camera exceeds the portable f32 projection range".into());
    }
    Ok(result)
}
fn read_hdr_bytes(path: &Path, cancelled: &dyn Fn() -> bool) -> Result<Vec<u8>, String> {
    const LIMIT: u64 = 64 * 1024 * 1024;
    check_cancel(cancelled)?;
    let mut file = File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let metadata = file.metadata().map_err(|error| error.to_string())?;
    if !metadata.is_file() || metadata.len() > LIMIT {
        return Err("HDR source must be a regular file within 64 MiB".into());
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    let mut chunk = [0u8; 65536];
    loop {
        check_cancel(cancelled)?;
        let count = file.read(&mut chunk).map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        if bytes.len() as u64 + count as u64 > LIMIT {
            return Err("HDR source grew beyond 64 MiB".into());
        }
        bytes.extend_from_slice(&chunk[..count]);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn candidate() -> Arc<FrozenModel> {
        let raw: serde_json::Value = serde_json::from_str(include_str!(
            "../../../docs/development/evidence/pathtrace-rt2b-2026-10-05/camera-fixture.json"
        ))
        .unwrap();
        let mut json = serde_json::to_vec(&raw).unwrap();
        json.resize(json.len().next_multiple_of(4), b' ');
        let positions = [-1f32, -1., 0., 1., -1., 0., 0., 1., 0.];
        let mut bytes = b"glTF".to_vec();
        for word in [
            2,
            (12 + 8 + json.len() + 8 + 36) as u32,
            json.len() as u32,
            0x4e4f534a,
        ] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes.extend(json);
        bytes.extend_from_slice(&36u32.to_le_bytes());
        bytes.extend_from_slice(&0x004e4942u32.to_le_bytes());
        for value in positions {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        Arc::new(FrozenModel {
            path: PathBuf::from("/unreadable-source-is-a-locator-only/ambiguous.glb"),
            bytes: bytes.into(),
            diagnostics: vec![],
        })
    }
    #[test]
    fn ambiguous_scene_can_retry_the_exact_frozen_candidate_without_rereading_a_path() {
        let model = candidate();
        let notified = std::sync::Mutex::new(None);
        let error = load_with_scene_choices(
            LoadRequest {
                model: ModelSource::Frozen(model.clone()),
                environment: EnvironmentSource::Original,
                stage: Default::default(),
                selected_scene: None,
                source_views: None,
                frozen_model: None,
            },
            &|| false,
            &|model, choices| {
                assert_eq!(choices.len(), 2);
                *notified.lock().unwrap() = Some(model);
            },
        )
        .err()
        .unwrap();
        assert!(error.contains("no unambiguous default scene"));
        let retained = notified.into_inner().unwrap().unwrap();
        assert!(Arc::ptr_eq(&retained, &model));
        let loaded = load(
            LoadRequest {
                model: ModelSource::Frozen(retained),
                environment: EnvironmentSource::Original,
                stage: Default::default(),
                selected_scene: Some(0),
                source_views: None,
                frozen_model: None,
            },
            &|| false,
        )
        .unwrap();
        let views = loaded.source_views.as_ref().unwrap().clone();
        assert_eq!(views.selected_scene, 0);
        assert_eq!(views.cameras.len(), 2);
        let orthographic =
            source_trace_camera(&views.cameras[1], loaded.prepared.origin()).unwrap();
        assert_eq!(
            orthographic.projection,
            crate::input::TraceProjection::Orthographic { half_height: 2. }
        );
        assert_eq!(orthographic.output_extent(768), (768, 512));
        let recomposed = load(
            LoadRequest {
                model: ModelSource::Existing(loaded.base),
                environment: EnvironmentSource::None,
                stage: Default::default(),
                selected_scene: Some(0),
                source_views: loaded.source_views,
                frozen_model: loaded.frozen_model,
            },
            &|| false,
        )
        .unwrap();
        assert!(Arc::ptr_eq(
            recomposed.frozen_model.as_ref().unwrap(),
            &model
        ));
        assert_eq!(
            recomposed.source_views.unwrap().cameras[1].key,
            views.cameras[1].key
        );
    }
}
