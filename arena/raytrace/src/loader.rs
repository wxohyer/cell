//! Native CPU source-loading worker. Only derived previews are changed; source
//! files and the frozen base model never acquire stage/environment modifications.
use crate::source_observation::{SourceEvent, SourceOutcome, SourcePhase, emit};
use crate::{
    adapters, asset_prep,
    cpu_budget::{CpuOwned, host_cpu_budget},
    input::TraceScene,
    prepare::PreparedScene,
    stage::{self, StageOptions},
};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Debug)]
pub struct FrozenModel {
    pub path: PathBuf,
    pub bytes: Arc<Vec<u8>>,
    pub diagnostics: Vec<String>,
    /// Receipt from the actual original/prepared reads, never regenerated at export.
    pub receipt: asset_prep::PreparationReceipt,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnvironmentReceipt {
    pub source_sha256: db::BlobId,
    pub source_bytes: u64,
    pub decode_profile: &'static str,
}
pub const ENVIRONMENT_DECODE_PROFILE: &str = "cell-hdr-exr-rgb32f-equirect-image-0.25.10-v1";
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
    /// Derived maximum texture edge: 512, 1024, 2048, or 0 for original.
    pub texture_edge: u32,
    pub model: ModelSource,
    pub environment: EnvironmentSource,
    pub stage: StageOptions,
    pub selected_scene: Option<u32>,
    /// Retained only when recomposing the same frozen model.
    pub source_views: Option<Arc<crate::source_camera::SourceViewMetadata>>,
    pub frozen_model: Option<Arc<FrozenModel>>,
    pub canonical: Option<Arc<adapters::CanonicalPreview>>,
}
pub struct LoadedScene {
    /// Original model, before any temporary environment or stage choices.
    pub base: Arc<TraceScene>,
    pub scene: CpuOwned<TraceScene>,
    pub prepared: Arc<PreparedScene>,
    /// Present for File/Dialog; Existing leaves the app's previous path in place.
    pub model_path: Option<PathBuf>,
    /// Present for File/Dialog environment choices.
    pub environment_path: Option<PathBuf>,
    pub environment_receipt: Option<EnvironmentReceipt>,
    pub keep_camera: bool,
    pub source_views: Option<Arc<crate::source_camera::SourceViewMetadata>>,
    pub frozen_model: Option<Arc<FrozenModel>>,
    pub canonical: Option<Arc<adapters::CanonicalPreview>>,
    /// Independent backend capability. Unsupported raster preparation does not
    /// discard an otherwise valid trace snapshot.
    pub raster: Result<Arc<crate::raster_source::RasterPreview>, String>,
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
    choices: &dyn Fn(Arc<FrozenModel>, Arc<Vec<crate::source_camera::SourceSceneChoice>>),
) -> Result<LoadedScene, String> {
    load_with_scene_choices_and_observer(request, cancelled, choices, None)
}

/// Optional short-lived CPU preparation observations; source and replay rules are unchanged.
pub fn load_with_scene_choices_and_observer(
    request: LoadRequest,
    cancelled: &dyn Fn() -> bool,
    choices: &dyn Fn(Arc<FrozenModel>, Arc<Vec<crate::source_camera::SourceSceneChoice>>),
    observer: Option<&dyn Fn(crate::prepare::PreparationEvent)>,
) -> Result<LoadedScene, String> {
    load_with_scene_choices_and_observers(request, cancelled, choices, observer, None)
}
/// Source observers remain borrowed on the existing synchronous loader worker.
/// They must not panic or change source/cancellation state.
pub fn load_with_scene_choices_and_observers(
    request: LoadRequest,
    cancelled: &dyn Fn() -> bool,
    choices: &dyn Fn(Arc<FrozenModel>, Arc<Vec<crate::source_camera::SourceSceneChoice>>),
    observer: Option<&dyn Fn(crate::prepare::PreparationEvent)>,
    source_observer: Option<&dyn Fn(SourceEvent)>,
) -> Result<LoadedScene, String> {
    emit(source_observer, SourceEvent::Begin(SourcePhase::Load));
    check_cancel(cancelled)?;
    if !asset_prep::valid_texture_edge(request.texture_edge) {
        return Err("texture edge must be 512, 1024, 2048 or 0 (original)".into());
    }
    if let ModelSource::Frozen(model) = &request.model {
        if model.receipt.texture_edge != request.texture_edge {
            return Err("frozen model texture quality differs from load request".into());
        }
    }
    if matches!(&request.model, ModelSource::Existing(_))
        && request
            .frozen_model
            .as_ref()
            .is_some_and(|model| model.receipt.texture_edge != request.texture_edge)
    {
        return Err("existing model texture quality differs from load request".into());
    }
    let keep_camera = matches!(&request.model, ModelSource::Existing(_))
        || matches!((&request.model, &request.frozen_model, &request.source_views),
            (ModelSource::File(path), Some(old), Some(views))
            if *path == old.path && old.receipt.texture_edge != request.texture_edge
                && request.selected_scene == Some(views.selected_scene));
    let (base, model_path, source_views, frozen_model, canonical) = match request.model {
        ModelSource::Cornell => (
            load_builtin_with_observer(false, host_cpu_budget(), cancelled, source_observer)?,
            None,
            None,
            None,
            None,
        ),
        ModelSource::Materials => (
            load_builtin_with_observer(true, host_cpu_budget(), cancelled, source_observer)?,
            None,
            None,
            None,
            None,
        ),
        ModelSource::Existing(scene) => (
            scene,
            None,
            request.source_views,
            request.frozen_model,
            request.canonical,
        ),
        ModelSource::Frozen(model) => load_frozen_model(
            model,
            request.selected_scene,
            cancelled,
            choices,
            source_observer,
        )?,
        ModelSource::File(path) => load_model(
            path,
            request.selected_scene,
            request.texture_edge,
            cancelled,
            choices,
            source_observer,
        )?,
        ModelSource::Dialog => {
            let path = rfd::FileDialog::new()
                .add_filter("GLB", &["glb"])
                .pick_file()
                .ok_or("已取消模型文件选择")?;
            check_cancel(cancelled)?;
            load_model(
                path,
                request.selected_scene,
                request.texture_edge,
                cancelled,
                choices,
                source_observer,
            )?
        }
    };
    check_cancel(cancelled)?;
    let environment = match request.environment {
        EnvironmentSource::Dialog => {
            let path = rfd::FileDialog::new()
                .add_filter("HDR / OpenEXR", &["hdr", "exr"])
                .pick_file()
                .ok_or("已取消环境文件选择")?;
            check_cancel(cancelled)?;
            EnvironmentSource::File(
                path.canonicalize()
                    .map_err(|error| format!("环境 {}: {error}", path.display()))?,
            )
        }
        EnvironmentSource::File(path) => EnvironmentSource::File(
            path.canonicalize()
                .map_err(|error| format!("环境 {}: {error}", path.display()))?,
        ),
        other => other,
    };
    let keep_environment = matches!(environment, EnvironmentSource::Original);
    let note_bytes = match &environment {
        EnvironmentSource::Original => 0,
        EnvironmentSource::File(path) => path
            .as_os_str()
            .as_encoded_bytes()
            .len()
            .checked_mul(6)
            .and_then(|n| n.checked_add(4096))
            .ok_or("environment path size overflow")?,
        _ => 512,
    };
    emit(
        source_observer,
        SourceEvent::Begin(SourcePhase::Composition),
    );
    let plan = stage::CompositionPlan::new(
        &base,
        request.stage,
        keep_environment,
        note_bytes,
        cancelled,
    )?;
    let composition_upper = plan.estimate.retained_bytes_upper;
    let budget = host_cpu_budget();
    let mut reservation = budget
        .reserve(plan.estimate.managed_peak_bytes_upper)
        .map_err(|e| e.to_string())?;
    let mut scene = plan.compose(&base, cancelled)?;
    emit(
        source_observer,
        SourceEvent::End(SourcePhase::Composition, SourceOutcome::Success),
    );
    let (environment_path, environment_receipt) = match environment {
        EnvironmentSource::Original => (None, None),
        EnvironmentSource::None => {
            // The copy omitted the original HDR; the default pixel has zero intensity.
            scene.environment.pixels[0] = [0.; 3];
            scene.environment.intensity = 0.;
            scene
                .diagnostics
                .push("临时关闭环境照明；模型原始环境未改变。".into());
            (None, None)
        }
        EnvironmentSource::File(path) => {
            // Admits our compressed file buffer and RGB/rgba conversion/output
            // arrays. EXR decoder internals/metadata and allocator overhead remain
            // outside this managed-layout budget; this is not a process RSS cap.
            let environment_phase = budget
                .reserve(224 * 1024 * 1024)
                .map_err(|e| e.to_string())?;
            let (path, receipt) = load_environment(&mut scene, path, cancelled, source_observer)?;
            reservation
                .merge(environment_phase)
                .map_err(|e| e.to_string())?;
            (Some(path), Some(receipt))
        }
        EnvironmentSource::Dialog => unreachable!(),
    };
    check_cancel(cancelled)?;
    let retained = crate::cpu_scene::retained_scene_bytes(&scene)?;
    let upper = composition_upper
        .checked_add(if environment_path.is_some() {
            4_194_304 * std::mem::size_of::<[f32; 3]>()
        } else {
            0
        })
        .ok_or("derived scene size overflow")?;
    if retained > upper {
        return Err("derived scene exceeded admitted layout".into());
    }
    let scene = reservation
        .own(scene, retained)
        .map_err(|e| e.to_string())?;
    // Release the transient slots before starting the next preparation phase.
    drop(reservation);
    let prepared =
        crate::cpu_prepare::prepare_with_budget_and_observer(&scene, budget, cancelled, observer)?;
    check_cancel(cancelled)?;
    emit(
        source_observer,
        SourceEvent::Begin(SourcePhase::RasterPreparation),
    );
    let raster = crate::raster_source::prepare(
        &scene,
        base.meshes.len(),
        canonical.clone(),
        budget,
        cancelled,
    );
    check_cancel(cancelled)?;
    emit(
        source_observer,
        SourceEvent::End(
            SourcePhase::RasterPreparation,
            if raster.is_ok() {
                SourceOutcome::Success
            } else {
                SourceOutcome::HandledUnavailable
            },
        ),
    );
    emit(
        source_observer,
        SourceEvent::End(SourcePhase::Load, SourceOutcome::Success),
    );
    Ok(LoadedScene {
        base,
        scene,
        prepared,
        model_path,
        environment_path,
        environment_receipt,
        keep_camera,
        source_views,
        frozen_model,
        canonical,
        raster,
    })
}

fn load_model(
    path: PathBuf,
    selected_scene: Option<u32>,
    texture_edge: u32,
    cancelled: &dyn Fn() -> bool,
    choices: &dyn Fn(Arc<FrozenModel>, Arc<Vec<crate::source_camera::SourceSceneChoice>>),
    source_observer: Option<&dyn Fn(SourceEvent)>,
) -> Result<
    (
        Arc<TraceScene>,
        Option<PathBuf>,
        Option<Arc<crate::source_camera::SourceViewMetadata>>,
        Option<Arc<FrozenModel>>,
        Option<Arc<adapters::CanonicalPreview>>,
    ),
    String,
> {
    let path = path
        .canonicalize()
        .map_err(|error| format!("模型 {}: {error}", path.display()))?;
    let model = freeze_model_with_observer(
        path,
        texture_edge,
        host_cpu_budget(),
        cancelled,
        source_observer,
    )?;
    load_frozen_model(model, selected_scene, cancelled, choices, source_observer)
}
#[cfg(test)]
fn load_builtin(
    materials: bool,
    budget: &crate::cpu_budget::CpuBudget,
    cancelled: &dyn Fn() -> bool,
) -> Result<Arc<TraceScene>, String> {
    load_builtin_with_observer(materials, budget, cancelled, None)
}
fn load_builtin_with_observer(
    materials: bool,
    budget: &crate::cpu_budget::CpuBudget,
    cancelled: &dyn Fn() -> bool,
    source_observer: Option<&dyn Fn(SourceEvent)>,
) -> Result<Arc<TraceScene>, String> {
    emit(
        source_observer,
        SourceEvent::Begin(SourcePhase::BuiltinScene),
    );
    let mut phase = budget
        .reserve(crate::samples::managed_peak_upper()?)
        .map_err(|e| e.to_string())?;
    check_cancel(cancelled)?;
    let scene = Arc::new(if materials {
        crate::samples::material_spheres()
    } else {
        crate::samples::cornell_box()
    });
    check_cancel(cancelled)?;
    let bytes = crate::cpu_resources::add(
        crate::cpu_scene::retained_scene_bytes(&scene)?,
        crate::cpu_resources::ARC_HEADER,
    )?;
    phase.bind_arc(&scene, bytes).map_err(|e| e.to_string())?;
    emit(
        source_observer,
        SourceEvent::End(SourcePhase::BuiltinScene, SourceOutcome::Success),
    );
    Ok(scene)
}
/// Both Arcs are registered separately, so even a consumer retaining only the
/// byte snapshot keeps that buffer charged. Vec -> Arc<Vec> moves its buffer.
#[cfg(test)]
fn freeze_model(
    path: PathBuf,
    texture_edge: u32,
    budget: &crate::cpu_budget::CpuBudget,
    cancelled: &dyn Fn() -> bool,
) -> Result<Arc<FrozenModel>, String> {
    freeze_model_with_observer(path, texture_edge, budget, cancelled, None)
}
fn freeze_model_with_observer(
    path: PathBuf,
    texture_edge: u32,
    budget: &crate::cpu_budget::CpuBudget,
    cancelled: &dyn Fn() -> bool,
    source_observer: Option<&dyn Fn(SourceEvent)>,
) -> Result<Arc<FrozenModel>, String> {
    let mut reservation = budget
        .reserve(asset_prep::MANAGED_PHASE_BYTES)
        .map_err(|e| e.to_string())?;
    let prepared = asset_prep::prepare_model_with_texture_limit_and_observer(
        &path,
        cancelled,
        texture_edge,
        source_observer,
    )?;
    check_cancel(cancelled)?;
    let bytes = Arc::new(prepared.bytes);
    let frozen = Arc::new(FrozenModel {
        path,
        bytes,
        diagnostics: prepared.diagnostics,
        receipt: prepared.receipt,
    });
    register_frozen(&frozen, &mut reservation)?;
    Ok(frozen)
}
fn register_frozen(
    model: &Arc<FrozenModel>,
    reservation: &mut crate::cpu_budget::CpuReservation,
) -> Result<(), String> {
    use std::mem::size_of;
    let overflow = || "frozen model layout overflow".to_owned();
    let bytes_layout = size_of::<Vec<u8>>()
        .checked_add(2 * size_of::<usize>())
        .and_then(|n| n.checked_add(model.bytes.capacity()))
        .ok_or_else(overflow)?;
    let mut metadata = size_of::<FrozenModel>()
        .checked_add(2 * size_of::<usize>())
        .and_then(|n| n.checked_add(model.path.capacity()))
        .and_then(|n| {
            model
                .diagnostics
                .capacity()
                .checked_mul(size_of::<String>())
                .and_then(|d| n.checked_add(d))
        })
        .ok_or_else(overflow)?;
    for line in &model.diagnostics {
        metadata = metadata.checked_add(line.capacity()).ok_or_else(overflow)?;
    }
    reservation
        .bind_arc(&model.bytes, bytes_layout)
        .map_err(|e| e.to_string())?;
    reservation
        .bind_arc(model, metadata)
        .map_err(|e| e.to_string())
}
fn load_frozen_model(
    model: Arc<FrozenModel>,
    selected_scene: Option<u32>,
    cancelled: &dyn Fn() -> bool,
    choices: &dyn Fn(Arc<FrozenModel>, Arc<Vec<crate::source_camera::SourceSceneChoice>>),
    source_observer: Option<&dyn Fn(SourceEvent)>,
) -> Result<
    (
        Arc<TraceScene>,
        Option<PathBuf>,
        Option<Arc<crate::source_camera::SourceViewMetadata>>,
        Option<Arc<FrozenModel>>,
        Option<Arc<adapters::CanonicalPreview>>,
    ),
    String,
> {
    emit(
        source_observer,
        SourceEvent::Begin(SourcePhase::SourceMetadata),
    );
    choices(
        model.clone(),
        crate::source_camera::scene_choices_with_budget(
            &model.bytes,
            host_cpu_budget(),
            cancelled,
        )?,
    );
    emit(
        source_observer,
        SourceEvent::End(SourcePhase::SourceMetadata, SourceOutcome::Success),
    );
    let imported =
        pollster::block_on(adapters::import_preview_with_budget_and_notes_and_observer(
            &model.bytes,
            selected_scene,
            cancelled,
            host_cpu_budget(),
            &model.diagnostics,
            source_observer,
        ))?;
    check_cancel(cancelled)?;
    Ok((
        imported.scene,
        Some(model.path.clone()),
        Some(imported.source),
        Some(model),
        Some(imported.canonical),
    ))
}

fn load_environment(
    scene: &mut TraceScene,
    path: PathBuf,
    cancelled: &dyn Fn() -> bool,
    source_observer: Option<&dyn Fn(SourceEvent)>,
) -> Result<(PathBuf, EnvironmentReceipt), String> {
    let path = path
        .canonicalize()
        .map_err(|error| format!("环境 {}: {error}", path.display()))?;
    emit(
        source_observer,
        SourceEvent::Begin(SourcePhase::EnvironmentRead),
    );
    let bytes = read_hdr_bytes(&path, cancelled)?;
    let receipt = EnvironmentReceipt {
        source_sha256: db::BlobId::for_bytes(&bytes),
        source_bytes: bytes.len() as u64,
        decode_profile: ENVIRONMENT_DECODE_PROFILE,
    };
    emit(
        source_observer,
        SourceEvent::End(SourcePhase::EnvironmentRead, SourceOutcome::Success),
    );
    emit(
        source_observer,
        SourceEvent::Begin(SourcePhase::EnvironmentDecode),
    );
    let environment = crate::environment_decode::import_environment(&bytes)?;
    check_cancel(cancelled)?;
    emit(
        source_observer,
        SourceEvent::End(SourcePhase::EnvironmentDecode, SourceOutcome::Success),
    );
    scene.environment = environment;
    scene.diagnostics.push(format!(
        "临时环境：{}；{}×{} 线性 HDR/EXR，源文件只读。",
        path.display(),
        scene.environment.width,
        scene.environment.height
    ));
    Ok((path, receipt))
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
    let mut bytes = crate::cpu_scene::reserve(metadata.len() as usize)?;
    let mut chunk = [0u8; 65536];
    loop {
        check_cancel(cancelled)?;
        let count = file.read(&mut chunk).map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        if bytes.len() as u64 + count as u64 > metadata.len() {
            return Err("HDR source grew while freezing its declared file size".into());
        }
        bytes.extend_from_slice(&chunk[..count]);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frozen_byte_owner_moves_buffer_and_outlives_container_charge() {
        use std::mem::size_of;
        let budget = crate::cpu_budget::CpuBudget::new(8192);
        let mut reservation = budget.reserve(8192).unwrap();
        let bytes = vec![7u8; 4096];
        let buffer = bytes.as_ptr();
        let frozen = Arc::new(FrozenModel {
            path: PathBuf::from("source.glb"),
            receipt: asset_prep::PreparationReceipt::fixture(&bytes),
            bytes: Arc::new(bytes),
            diagnostics: vec!["preview".into()],
        });
        assert_eq!(frozen.bytes.as_ptr(), buffer);
        register_frozen(&frozen, &mut reservation).unwrap();
        drop(reservation);
        let alias = frozen.clone();
        let byte_consumer = frozen.bytes.clone();
        let total = budget.stats().unwrap().used;
        let payload = size_of::<Vec<u8>>() + 2 * size_of::<usize>() + 4096;
        assert!(total > payload);
        drop(frozen);
        assert_eq!(budget.stats().unwrap().used, total);
        drop(alias);
        assert_eq!(budget.stats().unwrap().used, payload);
        assert_eq!(byte_consumer[0], 7);
        drop(byte_consumer);
        assert_eq!(budget.stats().unwrap().used, 0);
    }
    #[test]
    fn frozen_source_phase_rejects_before_io_and_cancel_refunds() {
        let path = PathBuf::from("/never-open-this-unavailable-model.glb");
        let small = crate::cpu_budget::CpuBudget::new(1);
        let error = freeze_model(path.clone(), 512, &small, &|| false).unwrap_err();
        assert!(error.contains("预算不足"), "{error}");
        assert_eq!(small.stats().unwrap().used, 0);
        let budget = crate::cpu_budget::CpuBudget::new(asset_prep::MANAGED_PHASE_BYTES);
        let error = freeze_model(path, 512, &budget, &|| true).unwrap_err();
        assert!(error.contains("cancelled"), "{error}");
        assert_eq!(budget.stats().unwrap().used, 0);
        let frozen = candidate_with_texture(false);
        for existing in [false, true] {
            let request = LoadRequest {
                texture_edge: 1024,
                model: if existing {
                    ModelSource::Existing(Arc::new(crate::samples::cornell_box()))
                } else {
                    ModelSource::Frozen(frozen.clone())
                },
                environment: EnvironmentSource::None,
                stage: Default::default(),
                selected_scene: None,
                source_views: None,
                frozen_model: Some(frozen.clone()),
                canonical: None,
            };
            let error = load(request, &|| false).err().unwrap();
            assert!(error.contains("texture quality differs"), "{error}");
        }
        assert_eq!(
            budget.stats().unwrap().peak,
            asset_prep::MANAGED_PHASE_BYTES
        );
    }
    #[test]
    fn loader_none_omits_original_hdr_and_retains_derived_charge() {
        let mut base = crate::samples::cornell_box();
        base.environment = crate::input::TraceEnvironment {
            width: 64,
            height: 32,
            pixels: vec![[2.; 3]; 64 * 32],
            intensity: 2.,
            rotation: 1.,
        };
        let original = Arc::new(base);
        let expected_triangles = crate::prepare::estimate_preparation(&original)
            .unwrap()
            .triangles;
        let loaded = load(
            LoadRequest {
                texture_edge: 512,
                model: ModelSource::Existing(original.clone()),
                environment: EnvironmentSource::None,
                stage: StageOptions::default(),
                selected_scene: None,
                source_views: None,
                frozen_model: None,
                canonical: None,
            },
            &|| false,
        )
        .unwrap();
        assert_eq!(loaded.scene.environment.pixels, vec![[0.; 3]]);
        assert_eq!(loaded.scene.environment.intensity, 0.);
        assert_eq!(loaded.scene.environment.rotation, 0.);
        assert_eq!(original.environment.pixels.len(), 64 * 32);
        assert_eq!(original.environment.rotation, 1.);
        let derived_bytes = crate::cpu_scene::retained_scene_bytes(&loaded.scene).unwrap();
        assert_eq!(loaded.scene.lease().bytes(), derived_bytes);
        let prepared = loaded.prepared.clone();
        drop(loaded);
        assert_eq!(prepared.triangle_count(), expected_triangles);
        assert!(host_cpu_budget().stats().unwrap().tracked_allocations > 0);
        drop(prepared);
        host_cpu_budget().collect().unwrap();
    }
    fn candidate() -> Arc<FrozenModel> {
        candidate_with_texture(false)
    }
    fn observed_request(model: ModelSource) -> LoadRequest {
        LoadRequest {
            texture_edge: 512,
            model,
            environment: EnvironmentSource::Original,
            stage: StageOptions::default(),
            selected_scene: Some(0),
            source_views: None,
            frozen_model: None,
            canonical: None,
        }
    }
    #[test]
    fn source_observations_preserve_real_frozen_glb_bytes_and_decode_once() {
        use std::cell::RefCell;
        let frozen = candidate_with_texture(true);
        let original_bytes = frozen.bytes.clone();
        let plain = load(
            observed_request(ModelSource::Frozen(frozen.clone())),
            &|| false,
        )
        .unwrap();
        let events = RefCell::new(Vec::new());
        let observe = |event| events.borrow_mut().push(event);
        let observed = load_with_scene_choices_and_observers(
            observed_request(ModelSource::Frozen(frozen.clone())),
            &|| false,
            &|_, _| {},
            None,
            Some(&observe),
        )
        .unwrap();
        assert!(Arc::ptr_eq(&frozen.bytes, &original_bytes));
        assert_eq!(*frozen.bytes, *original_bytes);
        assert_eq!(
            plain.prepared.render_input_digest(),
            observed.prepared.render_input_digest()
        );
        // The public digest hashes every canonical prepared input word. Keep
        // GPU buffer access private; both ABI raw output gates run on Metal.
        assert_eq!(
            plain.prepared.retained_cpu_bytes().unwrap(),
            observed.prepared.retained_cpu_bytes().unwrap()
        );
        assert_eq!(
            plain.prepared.input_profile(),
            observed.prepared.input_profile()
        );
        let events = events.borrow();
        assert_eq!(events.first(), Some(&SourceEvent::Begin(SourcePhase::Load)));
        assert_eq!(
            events.last(),
            Some(&SourceEvent::End(SourcePhase::Load, SourceOutcome::Success))
        );
        assert!(events.contains(&SourceEvent::Begin(SourcePhase::CanonicalImport)));
        assert_eq!(
            events
                .iter()
                .filter(|event| **event == SourceEvent::Begin(SourcePhase::VerifiedPrimitiveDecode))
                .count(),
            1
        );
        assert_eq!(
            events
                .iter()
                .filter(|event| **event == SourceEvent::Begin(SourcePhase::VerifiedTextureDecode))
                .count(),
            1
        );
        assert!(!events.contains(&SourceEvent::Begin(SourcePhase::NodeChild)));
        let mut stack = Vec::new();
        for event in events.iter() {
            match *event {
                SourceEvent::Begin(phase) => stack.push(phase),
                SourceEvent::End(phase, _) => assert_eq!(stack.pop(), Some(phase)),
            }
        }
        assert!(stack.is_empty());
    }
    #[test]
    fn truncated_real_glb_and_early_cancel_leave_source_scopes_incomplete() {
        use std::cell::RefCell;
        let frozen = candidate();
        let truncated = Arc::new(FrozenModel {
            path: frozen.path.clone(),
            bytes: Arc::new(frozen.bytes[..frozen.bytes.len() - 8].to_vec()),
            diagnostics: frozen.diagnostics.clone(),
            receipt: frozen.receipt.clone(),
        });
        let events = RefCell::new(Vec::new());
        let observe = |event| events.borrow_mut().push(event);
        assert!(
            load_with_scene_choices_and_observers(
                observed_request(ModelSource::Frozen(truncated)),
                &|| false,
                &|_, _| {},
                None,
                Some(&observe),
            )
            .is_err()
        );
        assert!(
            !events
                .borrow()
                .contains(&SourceEvent::End(SourcePhase::Load, SourceOutcome::Success))
        );
        events.borrow_mut().clear();
        assert!(
            load_with_scene_choices_and_observers(
                observed_request(ModelSource::Cornell),
                &|| true,
                &|_, _| {},
                None,
                Some(&observe),
            )
            .is_err()
        );
        assert_eq!(*events.borrow(), [SourceEvent::Begin(SourcePhase::Load)]);
    }
    #[test]
    fn independently_unavailable_raster_does_not_claim_success_or_fail_trace_load() {
        use std::cell::RefCell;
        let mut source = crate::samples::cornell_box();
        let unused = source.meshes[0].clone();
        // Core admits this source; the existing raster adapter refuses more than
        // 128 temporary meshes. The observation cannot change that independent result.
        source.meshes.resize(129, unused);
        let events = RefCell::new(Vec::new());
        let observe = |event| events.borrow_mut().push(event);
        let loaded = load_with_scene_choices_and_observers(
            observed_request(ModelSource::Existing(Arc::new(source))),
            &|| false,
            &|_, _| {},
            None,
            Some(&observe),
        )
        .unwrap();
        assert!(loaded.raster.is_err());
        assert!(loaded.prepared.triangle_count() > 0);
        assert!(events.borrow().contains(&SourceEvent::End(
            SourcePhase::RasterPreparation,
            SourceOutcome::HandledUnavailable
        )));
        assert!(!events.borrow().contains(&SourceEvent::End(
            SourcePhase::RasterPreparation,
            SourceOutcome::Success
        )));
        assert_eq!(
            events.borrow().last(),
            Some(&SourceEvent::End(SourcePhase::Load, SourceOutcome::Success))
        );
    }
    fn candidate_with_texture(textured: bool) -> Arc<FrozenModel> {
        let mut raw: serde_json::Value = serde_json::from_str(include_str!(
            "../../../docs/development/evidence/pathtrace-rt2b-2026-10-05/camera-fixture.json"
        ))
        .unwrap();
        let positions = [-1f32, -1., 0., 1., -1., 0., 0., 1., 0.];
        let mut binary = positions
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect::<Vec<_>>();
        if textured {
            use image::ImageEncoder;
            let uv = [0f32, 0., 1., 0., 0.5, 1.];
            binary.extend(uv.into_iter().flat_map(f32::to_le_bytes));
            let mut png = Vec::new();
            image::codecs::png::PngEncoder::new(&mut png)
                .write_image(&[128, 64, 32, 255], 1, 1, image::ExtendedColorType::Rgba8)
                .unwrap();
            raw["bufferViews"].as_array_mut().unwrap().extend([
                serde_json::json!({"buffer":0,"byteOffset":36,"byteLength":24}),
                serde_json::json!({"buffer":0,"byteOffset":60,"byteLength":png.len()}),
            ]);
            raw["accessors"].as_array_mut().unwrap().push(
                serde_json::json!({"bufferView":1,"componentType":5126,"count":3,"type":"VEC2"}),
            );
            raw["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_0"] = 1.into();
            raw["meshes"][0]["primitives"][0]["material"] = 0.into();
            raw["images"] = serde_json::json!([{"bufferView":2,"mimeType":"image/png"}]);
            raw["textures"] = serde_json::json!([{"source":0}]);
            raw["materials"] = serde_json::json!([{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}},"occlusionTexture":{"index":0}}]);
            binary.extend(png);
            binary.resize(binary.len().next_multiple_of(4), 0);
            raw["buffers"][0]["byteLength"] = binary.len().into();
        }
        let mut json = serde_json::to_vec(&raw).unwrap();
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut bytes = b"glTF".to_vec();
        for word in [
            2,
            (12 + 8 + json.len() + 8 + binary.len()) as u32,
            json.len() as u32,
            0x4e4f534a,
        ] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes.extend(json);
        bytes.extend_from_slice(&(binary.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&0x004e4942u32.to_le_bytes());
        bytes.extend(binary);
        Arc::new(FrozenModel {
            path: PathBuf::from("/unreadable-source-is-a-locator-only/ambiguous.glb"),
            receipt: asset_prep::PreparationReceipt::fixture(&bytes),
            bytes: bytes.into(),
            diagnostics: vec![],
        })
    }
    #[test]
    fn canonical_proofs_include_all_material_textures_and_preserve_base_mip() {
        use render::three_d::SceneRenderSource;
        let imported = pollster::block_on(adapters::import_preview(
            &candidate_with_texture(true).bytes,
            Some(0),
            &|| false,
        ))
        .unwrap();
        let canonical = imported.canonical;
        let source = canonical.resources();
        let draw = &canonical.projection().draws[0];
        let material = source
            .material(source.resolve(&draw.material.unwrap()).unwrap())
            .unwrap();
        assert!(
            material
                .textures
                .iter()
                .any(|t| t.usage == cell_3d::asset::TextureUsage::Occlusion)
        );
        for binding in &material.textures {
            let version = source.resolve(&binding.texture).unwrap();
            let proof = source.decoded_mips(version).unwrap();
            assert_eq!(proof[0].bytes(), [128, 64, 32, 255]);
        }
        assert_eq!(imported.scene.textures.len(), 1);
        assert_eq!(
            imported.scene.textures[0].authored_mips().unwrap()[0].bytes(),
            [128, 64, 32, 255]
        );
        let proof = source.decoded_primitive(&draw.geometry).unwrap();
        assert_eq!(proof.texcoords, imported.scene.meshes[0].geometry.texcoords);
        assert!(
            imported
                .scene
                .diagnostics
                .iter()
                .any(|d| d.starts_with("Occlusion texture intentionally omitted"))
        );
    }
    #[test]
    fn canonical_budget_tracks_independent_model_geometry_and_mip_owners() {
        use crate::{cpu_budget::CpuBudget, cpu_resources as layout};
        use render::three_d::SceneRenderSource;
        let budget = CpuBudget::new(16 * 1024 * 1024);
        let imported = pollster::block_on(adapters::import_preview_with_budget(
            &candidate_with_texture(true).bytes,
            Some(0),
            &|| false,
            &budget,
        ))
        .unwrap();
        let canonical = imported.canonical.clone();
        let source = canonical.resources();
        let draw = &canonical.projection().draws[0];
        let model = source.model_owner(canonical.model().version).unwrap();
        let model_bytes = std::mem::size_of::<
            cell_3d::projection::Versioned<cell_3d::asset::ModelAsset>,
        >() + layout::ARC_HEADER
            + layout::model_heap(model.model()).unwrap();
        let proof = source.decoded_primitive(&draw.geometry).unwrap();
        let decoded = proof.decoded_arc();
        let decoded_bytes = std::mem::size_of::<cell_3d::asset::DecodedPrimitive>()
            + layout::ARC_HEADER
            + crate::cpu_scene::geometry_bytes(&decoded, true, &|| false).unwrap();
        let material = source
            .material(source.resolve(&draw.material.unwrap()).unwrap())
            .unwrap();
        let mips = source
            .decoded_mips(source.resolve(&material.textures[0].texture).unwrap())
            .unwrap();
        let mip = mips[0].clone();
        let mip_bytes = std::mem::size_of::<cell_3d::asset::DecodedTextureMip>()
            + layout::ARC_HEADER
            + mip.capacity_bytes() as usize;
        assert!(budget.stats().unwrap().tracked_allocations >= 8);
        drop(mips);
        drop(proof);
        drop(imported);
        drop(canonical);
        assert_eq!(
            budget.stats().unwrap().used,
            model_bytes + decoded_bytes + mip_bytes
        );
        assert_eq!(budget.stats().unwrap().tracked_allocations, 3);
        drop(model);
        assert_eq!(budget.stats().unwrap().used, decoded_bytes + mip_bytes);
        assert_eq!(decoded.positions.len(), 3);
        assert_eq!(mip.bytes(), [128, 64, 32, 255]);
        drop(decoded);
        assert_eq!(budget.stats().unwrap().used, mip_bytes);
        drop(mip);
        assert_eq!(budget.stats().unwrap().used, 0);
    }
    #[test]
    fn canonical_admission_rejects_with_old_owners_and_refunds_cancelled_import() {
        use crate::cpu_budget::CpuBudget;
        let frozen = candidate_with_texture(true);
        let measure = CpuBudget::new(16 * 1024 * 1024);
        let measured = pollster::block_on(adapters::import_preview_with_budget(
            &frozen.bytes,
            Some(0),
            &|| false,
            &measure,
        ))
        .unwrap();
        let peak = measure.stats().unwrap().peak;
        drop(measured);
        assert_eq!(measure.stats().unwrap().used, 0);
        let budget = CpuBudget::new(peak);
        let old = pollster::block_on(adapters::import_preview_with_budget(
            &frozen.bytes,
            Some(0),
            &|| false,
            &budget,
        ))
        .unwrap();
        let retained = budget.stats().unwrap().used;
        assert!(
            pollster::block_on(adapters::import_preview_with_budget(
                &frozen.bytes,
                Some(0),
                &|| false,
                &budget
            ))
            .is_err()
        );
        assert_eq!(budget.stats().unwrap().used, retained);
        assert_eq!(old.scene.meshes[0].geometry.positions.len(), 3);
        drop(old);
        assert_eq!(budget.stats().unwrap().used, 0);
        let cancelled = || measure.stats().unwrap().tracked_allocations > 0;
        assert!(
            pollster::block_on(adapters::import_preview_with_budget(
                &frozen.bytes,
                Some(0),
                &cancelled,
                &measure
            ))
            .is_err()
        );
        assert!(measure.stats().unwrap().peak > 0);
        assert_eq!(measure.stats().unwrap().used, 0);
    }
    #[test]
    fn canonical_layout_forecasts_cover_instancing_lights_and_four_uv_sets() {
        use crate::cpu_resources as layout;
        use cell_3d::{asset::*, light::*, projection::*};
        use render::three_d::SceneRenderSource;
        let imported = pollster::block_on(adapters::import_preview(
            &candidate_with_texture(true).bytes,
            Some(0),
            &|| false,
        ))
        .unwrap();
        let mut model = imported.canonical.model().clone();
        let mut node = model
            .document
            .nodes
            .iter()
            .find(|n| n.mesh.is_some())
            .unwrap()
            .clone();
        node.parent = None;
        model.document.nodes.clear();
        model.document.nodes.reserve_exact(128);
        let mut bindings = Vec::with_capacity(128);
        for i in 0..64 {
            let mut id = String::with_capacity(256);
            id.push_str(&format!("instance-{i}"));
            node.id = LocalId::new(id).unwrap();
            node.name = String::with_capacity(512);
            node.name.push_str("instance");
            bindings.push(ModelLightBinding {
                node: node.id.clone(),
                light: LocalId::new("one-light").unwrap(),
            });
            model.document.nodes.push(node.clone());
        }
        let mut name = String::with_capacity(512);
        name.push_str("point");
        model.document.lighting = Some(ModelLighting {
            lights: vec![ModelLight {
                id: LocalId::new("one-light").unwrap(),
                name,
                light: PunctualLight::Point {
                    color_linear: [1.; 3],
                    intensity_candela: 1.,
                    range_meters: None,
                },
            }],
            bindings,
        });
        let primitive = &mut model.document.meshes[0].primitives[0];
        primitive.texcoords = vec![primitive.texcoords[0].clone(); 4];
        let id = primitive.id.clone();
        let output_upper = layout::primitive_output_layout(&model.document, &id).unwrap();
        let proof = Arc::new(
            model
                .document
                .decode_verified_primitive(&id, 1024 * 1024, |b| {
                    imported.canonical.resources().block(b)
                })
                .unwrap(),
        );
        let budget = crate::cpu_budget::CpuBudget::new(output_upper);
        let mut phase = budget.reserve(output_upper).unwrap();
        layout::register_primitive(&proof, &mut phase).unwrap();
        assert_eq!(proof.texcoords.len(), 4);
        drop(phase);
        drop(proof);
        assert_eq!(budget.stats().unwrap().used, 0);
        let peak = layout::projection_output_peak(&model.document).unwrap();
        let projection = project_static_model(&model, Default::default(), &|| false).unwrap();
        assert_eq!(projection.draws.len(), 64);
        assert!(layout::projection_layout(&projection).unwrap() <= peak);
        assert!(
            layout::model_heap(&model.document).unwrap()
                >= 128 * std::mem::size_of::<ModelNode>()
                    + 128 * std::mem::size_of::<ModelLightBinding>()
                    + 512
        );
    }
    #[test]
    fn base_and_source_metadata_arcs_keep_exact_charges_and_copy_notes_once() {
        use crate::{cpu_budget::CpuBudget, cpu_resources as layout};
        let budget = CpuBudget::new(32 * 1024 * 1024);
        let mut note = String::with_capacity(4096);
        note.push_str("来源诊断🛰️");
        let notes = vec![note];
        let imported = pollster::block_on(adapters::import_preview_with_budget_and_notes(
            &candidate_with_texture(true).bytes,
            Some(0),
            &|| false,
            &budget,
            &notes,
        ))
        .unwrap();
        let base = imported.scene.clone();
        let metadata = imported.source.clone();
        let base_bytes =
            crate::cpu_scene::retained_scene_bytes(&base).unwrap() + layout::ARC_HEADER;
        let metadata_bytes = crate::source_camera::metadata_layout(&metadata).unwrap();
        assert_eq!(base.diagnostics.last().unwrap(), &notes[0]);
        assert_eq!(base.diagnostics.last().unwrap().capacity(), notes[0].len());
        assert_eq!(metadata.cameras.len(), 2);
        drop(imported);
        assert_eq!(budget.stats().unwrap().used, base_bytes + metadata_bytes);
        assert_eq!(budget.stats().unwrap().tracked_allocations, 2);
        drop(base);
        assert_eq!(budget.stats().unwrap().used, metadata_bytes);
        assert_eq!(metadata.cameras[1].source_node, 2);
        drop(metadata);
        assert_eq!(budget.stats().unwrap().used, 0);
    }
    #[test]
    fn builtin_admission_precedes_generation_and_aliases_refund_after_last_owner() {
        use crate::cpu_budget::CpuBudget;
        let upper = crate::samples::managed_peak_upper().unwrap();
        let small = CpuBudget::new(upper - 1);
        assert!(load_builtin(true, &small, &|| false).is_err());
        assert_eq!(small.stats().unwrap().peak, 0);
        let budget = CpuBudget::new(upper);
        assert!(load_builtin(true, &budget, &|| true).is_err());
        assert_eq!(budget.stats().unwrap().used, 0);
        for materials in [false, true] {
            let base = load_builtin(materials, &budget, &|| false).unwrap();
            let used = budget.stats().unwrap().used;
            assert!(used > 0 && used < upper);
            let alias = base.clone();
            drop(base);
            assert_eq!(budget.stats().unwrap().used, used);
            assert!(load_builtin(materials, &budget, &|| false).is_err());
            assert!(
                alias
                    .meshes
                    .iter()
                    .all(|m| !m.geometry.positions.is_empty())
            );
            drop(alias);
            assert_eq!(budget.stats().unwrap().used, 0);
        }
    }
    #[test]
    fn ambiguous_scene_can_retry_the_exact_frozen_candidate_without_rereading_a_path() {
        let model = candidate();
        let notified = std::sync::Mutex::new(None);
        let error = load_with_scene_choices(
            LoadRequest {
                texture_edge: 512,
                model: ModelSource::Frozen(model.clone()),
                environment: EnvironmentSource::Original,
                stage: Default::default(),
                selected_scene: None,
                source_views: None,
                frozen_model: None,
                canonical: None,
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
                texture_edge: 512,
                model: ModelSource::Frozen(retained),
                environment: EnvironmentSource::Original,
                stage: Default::default(),
                selected_scene: Some(0),
                source_views: None,
                frozen_model: None,
                canonical: None,
            },
            &|| false,
        )
        .unwrap();
        let views = loaded.source_views.as_ref().unwrap().clone();
        use render::three_d::SceneRenderSource;
        let canonical = loaded.canonical.as_ref().unwrap().clone();
        let owner = canonical
            .resources()
            .model_owner(canonical.model().version)
            .unwrap();
        assert!(std::ptr::eq(
            owner.model(),
            canonical
                .resources()
                .model(canonical.model().version)
                .unwrap()
        ));
        assert!(std::ptr::eq(owner.model(), &canonical.model().document));
        let key = &canonical.projection().draws[0].geometry;
        let proof = canonical.resources().decoded_primitive(key).unwrap();
        assert_eq!(proof.positions, loaded.base.meshes[0].geometry.positions);
        assert_eq!(proof.indices, loaded.base.meshes[0].geometry.indices);
        assert!(canonical.resources().payload_bytes() > 36);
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
                texture_edge: 512,
                model: ModelSource::Existing(loaded.base),
                environment: EnvironmentSource::None,
                stage: Default::default(),
                selected_scene: Some(0),
                source_views: loaded.source_views,
                frozen_model: loaded.frozen_model,
                canonical: loaded.canonical,
            },
            &|| false,
        )
        .unwrap();
        assert!(Arc::ptr_eq(
            recomposed.frozen_model.as_ref().unwrap(),
            &model
        ));
        assert!(Arc::ptr_eq(
            recomposed.canonical.as_ref().unwrap(),
            &canonical
        ));
        assert_eq!(
            recomposed.source_views.unwrap().cameras[1].key,
            views.cameras[1].key
        );
    }
    #[test]
    #[ignore = "requires a real native GPU"]
    fn frozen_canonical_cold_streamed_raster_upload_uses_verified_data() {
        use render::{
            core::{frame_resources::FrameResourceBudget, upload_scheduler::UploadScheduler},
            three_d::*,
        };
        pollster::block_on(async {
            let loaded = load(
                LoadRequest {
                    texture_edge: 512,
                    model: ModelSource::Frozen(candidate_with_texture(true)),
                    environment: EnvironmentSource::None,
                    stage: Default::default(),
                    selected_scene: Some(0),
                    source_views: None,
                    frozen_model: None,
                    canonical: None,
                },
                &|| false,
            )
            .unwrap();
            let canonical = loaded.canonical.unwrap();
            let instance = Arc::new(wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle(),
            ));
            let adapter = instance.request_adapter(&Default::default()).await.unwrap();
            eprintln!("cold canonical raster GPU: {:?}", adapter.get_info());
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    required_limits: wgpu::Limits::downlevel_defaults()
                        .using_resolution(adapter.limits()),
                    ..Default::default()
                })
                .await
                .unwrap();
            let ctx = render::RenderContext::new(instance, device, queue, None, None);
            let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
            let mut renderer = StaticSceneRenderer::new(&ctx, Default::default());
            renderer
                .begin_streamed_models(
                    std::slice::from_ref(canonical.projection()),
                    canonical.resources(),
                )
                .unwrap();
            let scheduler = UploadScheduler::shared(ctx.device_resources()).unwrap();
            for _ in 0..100 {
                let mut budget = FrameResourceBudget::default();
                let packed = renderer
                    .prepare_streamed_uploads(budget.cpu_prepare_remaining())
                    .unwrap();
                budget.report_cpu_prepared(packed.cpu_packed_bytes).unwrap();
                let finished = renderer
                    .finish_streamed_uploads_with_budget(&mut budget)
                    .unwrap();
                let report = scheduler.pump(budget.begin_upload_pump().unwrap()).unwrap();
                budget
                    .finish_upload_pump(
                        report.staging_bytes,
                        report.payload_bytes,
                        report.blocked.is_some(),
                    )
                    .unwrap();
                ctx.device()
                    .poll(wgpu::PollType::Wait {
                        submission_index: None,
                        timeout: Some(std::time::Duration::from_secs(10)),
                    })
                    .unwrap();
                if finished {
                    break;
                }
            }
            assert!(!renderer.streamed_status().pending);
            assert_eq!(renderer.stats().draws, 1);
            let mut view = StaticSceneView::new(&renderer, Default::default());
            let mut ui =
                render::UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
            let target = ui
                .external_images_mut()
                .create_target(
                    cell_graphics::paint_image::ExternalImageId::new(),
                    64,
                    64,
                    wgpu::TextureFormat::Rgba8UnormSrgb,
                )
                .unwrap();
            let camera = StaticCamera {
                view_projection: [
                    [1., 0., 0., 0.],
                    [0., 1., 0., 0.],
                    [0., 0., 1., 0.],
                    [0., 0., 0., 1.],
                ],
                origin: [0.; 3],
                forward: [0., 0., -1.],
            };
            let mut encoder = ctx.device().create_command_encoder(&Default::default());
            renderer
                .encode(&mut view, &mut encoder, &target, camera, [0.; 4])
                .unwrap();
            let readback = ctx.device().create_buffer(&wgpu::BufferDescriptor {
                label: Some("canonical raster QA"),
                size: 64 * 64 * 4,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: target.texture(),
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(256),
                        rows_per_image: Some(64),
                    },
                },
                wgpu::Extent3d {
                    width: 64,
                    height: 64,
                    depth_or_array_layers: 1,
                },
            );
            let mut pins = ctx.device_resources().new_frame().unwrap();
            renderer.pin_frame(&mut pins).unwrap();
            view.pin_frame(&mut pins).unwrap();
            ctx.device_resources()
                .submit_tracked(encoder.finish(), pins)
                .unwrap();
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            readback.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                tx.send(r).unwrap();
            });
            ctx.device()
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(std::time::Duration::from_secs(10)),
                })
                .unwrap();
            rx.recv().unwrap().unwrap();
            let pixels = readback.slice(..).get_mapped_range().unwrap();
            assert_eq!(
                &pixels[(32 * 64 + 32) * 4..(32 * 64 + 32) * 4 + 4],
                &[128, 64, 32, 255]
            );
            assert_eq!(&pixels[..4], &[0; 4]);
            drop(pixels);
            readback.unmap();
            assert!(scope.pop().await.is_none());
        });
    }
}
