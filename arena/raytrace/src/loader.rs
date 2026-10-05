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
pub enum ModelSource {
    Cornell,
    Materials,
    File(PathBuf),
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
}

/// Run on a CPU worker, never synchronously from a UI callback. The caller must
/// discard results whose request generation is no longer current. File dialogs
/// are modal and cannot be interrupted by the callback; cancellation is checked
/// immediately after they close and throughout subsequent reads/preparation.
pub fn load(request: LoadRequest, cancelled: &dyn Fn() -> bool) -> Result<LoadedScene, String> {
    check_cancel(cancelled)?;
    let keep_camera = matches!(&request.model, ModelSource::Existing(_));
    let (base, model_path) = match request.model {
        ModelSource::Cornell => (Arc::new(crate::samples::cornell_box()), None),
        ModelSource::Materials => (Arc::new(crate::samples::material_spheres()), None),
        ModelSource::Existing(scene) => (scene, None),
        ModelSource::File(path) => load_model(path, cancelled)?,
        ModelSource::Dialog => {
            let path = rfd::FileDialog::new()
                .add_filter("GLB", &["glb"])
                .pick_file()
                .ok_or("已取消模型文件选择")?;
            check_cancel(cancelled)?;
            load_model(path, cancelled)?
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
                .add_filter("Radiance HDR", &["hdr"])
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
    })
}

fn load_model(
    path: PathBuf,
    cancelled: &dyn Fn() -> bool,
) -> Result<(Arc<TraceScene>, Option<PathBuf>), String> {
    let path = path
        .canonicalize()
        .map_err(|error| format!("模型 {}: {error}", path.display()))?;
    let model = asset_prep::prepare_model(&path, cancelled)?;
    check_cancel(cancelled)?;
    let mut scene = pollster::block_on(adapters::import_glb_with_cancel(&model.bytes, cancelled))?;
    check_cancel(cancelled)?;
    scene.diagnostics.extend(model.diagnostics);
    Ok((Arc::new(scene), Some(path)))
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
    let environment = adapters::import_hdr(&bytes)?;
    check_cancel(cancelled)?;
    scene.environment = environment;
    scene.diagnostics.push(format!(
        "临时环境：{}；{}×{} HDR，源文件只读。",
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
