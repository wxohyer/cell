//! Native replay artifacts. Source provenance and file IO belong to the Host;
//! this is not a Project asset or another authoring/save path.
use crate::{
    asset_prep::{MODEL_PREPARATION_PROFILE, PreparationReceipt},
    cpu_budget::{CpuBudget, CpuOwned},
    input::{TraceCamera, TraceProjection},
    loader::{
        self, ENVIRONMENT_DECODE_PROFILE, EnvironmentReceipt, EnvironmentSource, LoadRequest,
        LoadedScene, ModelSource,
    },
    prepare::{self, PreparedScene},
    stage::{LightingPreset, StageKind, StageOptions},
    tracer::TraceSettings,
};
use cell_3d::render_recipe::*;
use render::pathtrace::TraceAbi;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    mem::size_of,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

pub const SNAPSHOT_SCHEMA_ID: &str = "cell.render_job_snapshot";
pub const SNAPSHOT_SCHEMA_VERSION: u32 = 1;
pub const POSE_SNAPSHOT_SCHEMA_ID: &str = "cell.render_job_pose_snapshot";
pub mod instance_pose;
pub mod pose_source;
use instance_pose::{PoseDescription, PreparedInstancePose, SharedPreparedInstancePose};
pub const RENDERER_PROFILE: &str = "cell-pathtrace-material32-f90-ms-horizon95-scalar-u24-specialized-opaque-compact4-v8-env-u24-v1";
pub const EXTENDED_RENDERER_PROFILE: &str = "cell-pathtrace-material32-f90-ms-horizon95-scalar-u24-specialized-opaque-extended8-v8-env-u24-v1";
pub const THIN_RENDERER_PROFILE: &str = "cell-pathtrace-material32-f90-ms-horizon95-scalar-u24-specialized-thin-flat-depth-verified-compact4-v8-env-u24-v1";
pub const THIN_EXTENDED_RENDERER_PROFILE: &str = "cell-pathtrace-material32-f90-ms-horizon95-scalar-u24-specialized-thin-flat-depth-verified-extended8-v8-env-u24-v1";
pub const COAT_RENDERER_PROFILE: &str =
    "cell-pathtrace-material32-smooth-coat-same-point-verified-compact4-v8-env-u24-v1";
pub const COAT_EXTENDED_RENDERER_PROFILE: &str =
    "cell-pathtrace-material32-smooth-coat-same-point-verified-extended8-v8-env-u24-v1";
pub const ROUGH_LAMBERT_RENDERER_PROFILE: &str = "cell-pathtrace-material32-ss-ggx-coat-normalized-lambert-bounded-normal-r1-compact4-v2-env-u24-v1";
pub const ROUGH_LAMBERT_EXTENDED_RENDERER_PROFILE: &str = "cell-pathtrace-material32-ss-ggx-coat-normalized-lambert-bounded-normal-r1-extended8-v2-env-u24-v1";
pub const ROUGH_PBR_RENDERER_PROFILE: &str = "cell-pathtrace-material32-ss-ggx-coat-reciprocal-joint-diffuse-correlated-base-exact-coat-pbr-compact4-v5-env-u24-v1";
pub const ROUGH_PBR_EXTENDED_RENDERER_PROFILE: &str = "cell-pathtrace-material32-ss-ggx-coat-reciprocal-joint-diffuse-correlated-base-exact-coat-pbr-extended8-v5-env-u24-v1";
pub const SOLID_RENDERER_PROFILE: &str =
    "cell-pathtrace-material32-solid-closed-ggx-radiance-absorption-compact4-v1-env-u24-v1";
pub const SOLID_EXTENDED_RENDERER_PROFILE: &str =
    "cell-pathtrace-material32-solid-closed-ggx-radiance-absorption-extended8-v1-env-u24-v1";
pub fn renderer_profile(
    abi: TraceAbi,
    transport: render::pathtrace::tracer::TraceTransportSpecialization,
) -> &'static str {
    if transport.is_solid() {
        return match abi {
            TraceAbi::Compact4 => SOLID_RENDERER_PROFILE,
            TraceAbi::Extended8 => SOLID_EXTENDED_RENDERER_PROFILE,
        };
    }
    if transport.is_rough_pbr() {
        return match abi {
            TraceAbi::Compact4 => ROUGH_PBR_RENDERER_PROFILE,
            TraceAbi::Extended8 => ROUGH_PBR_EXTENDED_RENDERER_PROFILE,
        };
    }
    if transport.is_rough_lambert() {
        return match abi {
            TraceAbi::Compact4 => ROUGH_LAMBERT_RENDERER_PROFILE,
            TraceAbi::Extended8 => ROUGH_LAMBERT_EXTENDED_RENDERER_PROFILE,
        };
    }
    if transport.is_coated() {
        return match abi {
            TraceAbi::Compact4 => COAT_RENDERER_PROFILE,
            TraceAbi::Extended8 => COAT_EXTENDED_RENDERER_PROFILE,
        };
    }
    match (abi, transport.is_thin()) {
        (TraceAbi::Compact4, false) => RENDERER_PROFILE,
        (TraceAbi::Extended8, false) => EXTENDED_RENDERER_PROFILE,
        (TraceAbi::Compact4, true) => THIN_RENDERER_PROFILE,
        (TraceAbi::Extended8, true) => THIN_EXTENDED_RENDERER_PROFILE,
    }
}
pub fn buffer_abi_key(abi: TraceAbi) -> &'static str {
    match abi {
        TraceAbi::Compact4 => "compact4",
        TraceAbi::Extended8 => "extended8",
    }
}
pub fn buffer_abi_from_key(key: &str) -> Result<TraceAbi, String> {
    match key {
        "compact4" => Ok(TraceAbi::Compact4),
        "extended8" => Ok(TraceAbi::Extended8),
        _ => Err("Unknown buffer ABI; expected compact4 or extended8".into()),
    }
}
pub const MAX_SNAPSHOT_BYTES: usize = 256 * 1024;
/// Typed metadata + bounded writer Value/Vec overlap. Reader Value and scene
/// payloads have independent owners; neither is charged to this phase.
const METADATA_PHASE: usize = 2 * 1024 * 1024;
const MAX_SOURCE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_LOCATOR: usize = 8192;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapshotModel {
    Cornell,
    Materials,
    Glb {
        locator: String,
        receipt: PreparationReceipt,
        selected_scene: u32,
        import_snapshot_sha256: String,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapshotEnvironment {
    Original,
    None,
    File {
        locator: String,
        receipt: EnvironmentReceipt,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CameraSelection {
    Fit,
    Custom,
    Source { node: u32, key: String },
}
#[derive(Clone, Debug, PartialEq)]
struct SnapshotPose {
    description: PoseDescription,
    effective_prepared_input_sha256: String,
}
#[derive(Clone, Debug, PartialEq)]
pub struct RenderJobSnapshot {
    schema_id: String,
    schema_version: u32,
    pub model: SnapshotModel,
    pub environment: SnapshotEnvironment,
    pub camera_selection: CameraSelection,
    pub parameters: RenderRecipeParameters,
    pub base_prepared_input_sha256: String,
    trace_shader_sha256: String,
    resolve_shader_sha256: String,
    renderer_profile: String,
    prepared_profile: String,
    instance_pose: Option<SnapshotPose>,
}
/// Capture metadata before asynchronous hashing/file selection. The PreparedScene
/// alias keeps its independently registered owner alive across source changes.
pub struct SnapshotCapture {
    model: SnapshotModel,
    environment: SnapshotEnvironment,
    camera_selection: CameraSelection,
    parameters: RenderRecipeParameters,
    prepared: Arc<PreparedScene>,
    captured_abi: Option<TraceAbi>,
    instance_pose: Option<SharedPreparedInstancePose>,
}
impl SnapshotCapture {
    /// Desired pose artifact, sealed by preparation from the exact loaded base.
    /// This may be frozen before GPU completion; image publication separately
    /// requires the actual applied digest. Pair data has its own CPU lease.
    pub fn new_with_instance_pose(
        budget: &CpuBudget,
        pose: SharedPreparedInstancePose,
        make: impl FnOnce() -> Result<
            (
                SnapshotModel,
                SnapshotEnvironment,
                CameraSelection,
                RenderRecipeParameters,
                Arc<PreparedScene>,
            ),
            String,
        >,
    ) -> Result<CpuOwned<Self>, String> {
        Self::with_instance_pose(Self::new(budget, make)?, pose)
    }
    pub fn with_instance_pose(
        mut capture: CpuOwned<Self>,
        pose: SharedPreparedInstancePose,
    ) -> Result<CpuOwned<Self>, String> {
        if !Arc::ptr_eq(&capture.prepared, pose.candidate().base_scene()) {
            return Err("Pose capture belongs to another prepared owner".into());
        }
        capture.instance_pose = Some(pose);
        Ok(capture)
    }
    /// Capture a current GPU job only when the existing static recipe can replay
    /// its base input. This check stays on the caller thread; expensive hashing
    /// is still deferred to freeze on a worker.
    pub fn new_for_tracer(
        budget: &CpuBudget,
        tracer: &render::pathtrace::tracer::PathTracer,
        make: impl FnOnce() -> Result<
            (
                SnapshotModel,
                SnapshotEnvironment,
                CameraSelection,
                RenderRecipeParameters,
                Arc<PreparedScene>,
            ),
            String,
        >,
    ) -> Result<CpuOwned<Self>, String> {
        let mut capture = Self::new(budget, || {
            let parts = make()?;
            tracer.qualify_static_recipe_base(&parts.4)?;
            Ok(parts)
        })?;
        capture.captured_abi = Some(tracer.actual_abi());
        Ok(capture)
    }
    pub fn new(
        budget: &CpuBudget,
        make: impl FnOnce() -> Result<
            (
                SnapshotModel,
                SnapshotEnvironment,
                CameraSelection,
                RenderRecipeParameters,
                Arc<PreparedScene>,
            ),
            String,
        >,
    ) -> Result<CpuOwned<Self>, String> {
        let mut phase = budget.reserve(METADATA_PHASE).map_err(|e| e.to_string())?;
        let (model, environment, camera_selection, parameters, prepared) = make()?;
        parameters.validate().map_err(str::to_owned)?;
        validate_sources(&model, &environment, &camera_selection)?;
        let value = Self {
            model,
            environment,
            camera_selection,
            parameters,
            prepared,
            captured_abi: None,
            instance_pose: None,
        };
        let retained = size_of::<Self>()
            + metadata_heap(
                &value.model,
                &value.environment,
                &value.camera_selection,
                &value.parameters,
            )?;
        phase.own(value, retained).map_err(|e| e.to_string())
    }
    pub fn freeze(&self, budget: &CpuBudget) -> Result<CpuOwned<RenderJobSnapshot>, String> {
        self.freeze_with_abi(budget, self.captured_abi.unwrap_or(TraceAbi::Compact4))
    }
    pub fn freeze_with_abi(
        &self,
        budget: &CpuBudget,
        abi: TraceAbi,
    ) -> Result<CpuOwned<RenderJobSnapshot>, String> {
        if self.captured_abi.is_some_and(|captured| captured != abi) {
            return Err("Snapshot ABI differs from the captured GPU job".into());
        }
        let mut phase = budget.reserve(METADATA_PHASE).map_err(|e| e.to_string())?;
        let (trace_shader_sha256, resolve_shader_sha256) = shader_digests(abi);
        let value = RenderJobSnapshot {
            schema_id: if self.instance_pose.is_some() {
                POSE_SNAPSHOT_SCHEMA_ID
            } else {
                SNAPSHOT_SCHEMA_ID
            }
            .into(),
            schema_version: SNAPSHOT_SCHEMA_VERSION,
            model: self.model.clone(),
            environment: self.environment.clone(),
            camera_selection: self.camera_selection.clone(),
            parameters: self.parameters.clone(),
            base_prepared_input_sha256: hex(&self.prepared.render_input_digest()),
            trace_shader_sha256,
            resolve_shader_sha256,
            renderer_profile: renderer_profile(
                abi,
                render::pathtrace::tracer::TraceTransportSpecialization::for_prepared(
                    &self.prepared,
                ),
            )
            .into(),
            prepared_profile: self.prepared.input_profile().into(),
            instance_pose: self.instance_pose.as_ref().map(|pose| SnapshotPose {
                description: pose.description().clone(),
                effective_prepared_input_sha256: hex(&pose.candidate().render_input_digest()),
            }),
        };
        value.validate()?;
        let bytes = value.retained_bytes()?;
        phase.own(value, bytes).map_err(|e| e.to_string())
    }
}
fn hex(bytes: &[u8; 32]) -> String {
    let mut text = String::with_capacity(64);
    const DIGITS: &[u8] = b"0123456789abcdef";
    for &byte in bytes {
        text.push(DIGITS[(byte >> 4) as usize] as char);
        text.push(DIGITS[(byte & 15) as usize] as char);
    }
    text
}
fn shader_digests(abi: TraceAbi) -> (String, String) {
    let [(_, trace), (_, resolve)] = render::pathtrace::shader_sources_for_abi(abi);
    (
        db::BlobId::for_bytes(trace.as_bytes()).hex(),
        db::BlobId::for_bytes(resolve.as_bytes()).hex(),
    )
}
fn hex_valid(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|v| v.is_ascii_digit() || (b'a'..=b'f').contains(&v))
}
fn digest(value: &Value) -> Result<String, String> {
    let value = text(value, 64)?;
    if !hex_valid(value) {
        return Err("snapshot SHA-256 must be 64 lowercase hex digits".into());
    }
    Ok(value.to_owned())
}
fn blob(value: &Value) -> Result<db::BlobId, String> {
    format!("blob:{}", digest(value)?).parse()
}
fn text(value: &Value, cap: usize) -> Result<&str, String> {
    value
        .as_str()
        .filter(|v| !v.is_empty() && v.len() <= cap && !v.chars().any(char::is_control))
        .ok_or("invalid bounded snapshot text".into())
}
fn object<'a>(value: &'a Value, keys: &[&str]) -> Result<&'a Map<String, Value>, String> {
    let map = value
        .as_object()
        .ok_or("snapshot field must be an object")?;
    if map.len() != keys.len() || keys.iter().any(|k| !map.contains_key(*k)) {
        return Err("snapshot object has missing or unknown fields".into());
    }
    Ok(map)
}
fn unsigned(value: &Value) -> Result<u32, String> {
    value
        .as_u64()
        .and_then(|v| v.try_into().ok())
        .ok_or("snapshot index must be an unsigned 32-bit integer".into())
}
fn file_size(value: &Value) -> Result<u64, String> {
    value
        .as_u64()
        .filter(|v| *v > 0 && *v <= MAX_SOURCE_BYTES)
        .ok_or("snapshot source bytes exceed 64 MiB or are invalid".into())
}
fn locator_valid(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_LOCATOR
        && !value.chars().any(char::is_control)
        && !value.contains("://")
}
fn validate_sources(
    model: &SnapshotModel,
    environment: &SnapshotEnvironment,
    camera: &CameraSelection,
) -> Result<(), String> {
    if let SnapshotModel::Glb {
        locator,
        receipt,
        selected_scene,
        import_snapshot_sha256,
    } = model
    {
        if !locator_valid(locator)
            || receipt.source_bytes == 0
            || receipt.source_bytes > MAX_SOURCE_BYTES
            || receipt.profile != MODEL_PREPARATION_PROFILE
            || !crate::asset_prep::valid_texture_edge(receipt.texture_edge)
            || *selected_scene >= 4096
            || !hex_valid(import_snapshot_sha256)
        {
            return Err("unsupported or invalid frozen GLB receipt".into());
        }
    }
    if let SnapshotEnvironment::File { locator, receipt } = environment {
        if !locator_valid(locator)
            || receipt.source_bytes == 0
            || receipt.source_bytes > MAX_SOURCE_BYTES
            || receipt.decode_profile != ENVIRONMENT_DECODE_PROFILE
        {
            return Err("unsupported or invalid frozen environment receipt".into());
        }
    }
    if let CameraSelection::Source { node, key } = camera {
        if !matches!(model, SnapshotModel::Glb { .. })
            || *node >= 4096
            || key.is_empty()
            || key.len() > 256
            || key.chars().any(char::is_control)
        {
            return Err("source camera must belong to the qualified GLB snapshot".into());
        }
    }
    Ok(())
}
fn metadata_heap(
    model: &SnapshotModel,
    environment: &SnapshotEnvironment,
    camera: &CameraSelection,
    parameters: &RenderRecipeParameters,
) -> Result<usize, String> {
    use crate::cpu_resources::{add, multiply};
    parameters.validate().map_err(str::to_owned)?;
    let mut bytes = multiply(
        parameters.material_overrides.capacity(),
        size_of::<RecipeMaterialOverride>(),
    )?;
    if let SnapshotModel::Glb {
        locator,
        import_snapshot_sha256,
        ..
    } = model
    {
        bytes = add(
            bytes,
            add(locator.capacity(), import_snapshot_sha256.capacity())?,
        )?;
    }
    if let SnapshotEnvironment::File { locator, .. } = environment {
        bytes = add(bytes, locator.capacity())?;
    }
    if let CameraSelection::Source { key, .. } = camera {
        bytes = add(bytes, key.capacity())?;
    }
    if let RecipeStage::Parts { recipe } = &parameters.stage {
        bytes = add(
            bytes,
            multiply(recipe.parts.capacity(), size_of::<StagePart>())?,
        )?;
    }
    if let RecipeLighting::Lights { recipe } = &parameters.lighting {
        bytes = add(
            bytes,
            multiply(recipe.lights.capacity(), size_of::<StudioLight>())?,
        )?;
    }
    if bytes > METADATA_PHASE {
        return Err("snapshot typed metadata exceeds admitted layout".into());
    }
    Ok(bytes)
}
impl RenderJobSnapshot {
    pub fn has_instance_pose(&self) -> bool {
        self.instance_pose.is_some()
    }
    pub fn effective_prepared_input_sha256(&self) -> &str {
        self.instance_pose
            .as_ref()
            .map_or(&self.base_prepared_input_sha256, |v| {
                &v.effective_prepared_input_sha256
            })
    }
    pub fn prepare_pose(
        &self,
        loaded: &LoadedScene,
        budget: &CpuBudget,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<CpuOwned<PreparedInstancePose>>, String> {
        self.verify_loaded(loaded)?;
        let Some(pose) = &self.instance_pose else {
            return Ok(None);
        };
        let prepared = pose.description.prepare_bound(loaded, budget, cancelled)?;
        if cancelled() {
            return Err("pose verification cancelled".into());
        }
        if hex(&prepared.candidate().render_input_digest()) != pose.effective_prepared_input_sha256
        {
            return Err("snapshot effective pose input differs; replay refused".into());
        }
        if cancelled() {
            return Err("pose verification cancelled".into());
        }
        Ok(Some(prepared))
    }
    /// Only exact known renderer profiles select a layout; device capabilities never rewrite it.
    pub fn buffer_abi(&self) -> Result<TraceAbi, String> {
        match self.renderer_profile.as_str() {
            RENDERER_PROFILE
            | THIN_RENDERER_PROFILE
            | COAT_RENDERER_PROFILE
            | ROUGH_LAMBERT_RENDERER_PROFILE
            | ROUGH_PBR_RENDERER_PROFILE
            | SOLID_RENDERER_PROFILE => Ok(TraceAbi::Compact4),
            EXTENDED_RENDERER_PROFILE
            | THIN_EXTENDED_RENDERER_PROFILE
            | COAT_EXTENDED_RENDERER_PROFILE
            | ROUGH_LAMBERT_EXTENDED_RENDERER_PROFILE
            | ROUGH_PBR_EXTENDED_RENDERER_PROFILE
            | SOLID_EXTENDED_RENDERER_PROFILE => Ok(TraceAbi::Extended8),
            _ => Err("render snapshot requires a different renderer/shader/input profile".into()),
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_id
            != if self.instance_pose.is_some() {
                POSE_SNAPSHOT_SCHEMA_ID
            } else {
                SNAPSHOT_SCHEMA_ID
            }
            || self.schema_version != SNAPSHOT_SCHEMA_VERSION
        {
            return Err("unsupported render snapshot identity or version".into());
        }
        self.parameters.validate().map_err(str::to_owned)?;
        validate_sources(&self.model, &self.environment, &self.camera_selection)?;
        let abi = self.buffer_abi()?;
        let solid_variant = matches!(
            self.renderer_profile.as_str(),
            SOLID_RENDERER_PROFILE | SOLID_EXTENDED_RENDERER_PROFILE
        );
        if solid_variant
            != [
                prepare::SOLID_PREPARED_INPUT_PROFILE,
                prepare::SUBSURFACE_PREPARED_INPUT_PROFILE,
                prepare::COMPOSITE_CLOSED_PREPARED_INPUT_PROFILE,
            ]
            .contains(&self.prepared_profile.as_str())
        {
            return Err("snapshot solid specialization differs from its input profile".into());
        }
        let thin_variant = matches!(
            self.renderer_profile.as_str(),
            THIN_RENDERER_PROFILE | THIN_EXTENDED_RENDERER_PROFILE
        );
        let coat_variant = matches!(
            self.renderer_profile.as_str(),
            COAT_RENDERER_PROFILE | COAT_EXTENDED_RENDERER_PROFILE
        );
        let composite_surface =
            self.prepared_profile == prepare::COMPOSITE_SURFACE_PREPARED_INPUT_PROFILE;
        // The composite surface profile records a material family set rather than
        // a single transport. load() still derives and compares the exact renderer,
        // shader and full prepared-input digest before replay.
        if !composite_surface
            && coat_variant != (self.prepared_profile == prepare::COAT_PREPARED_INPUT_PROFILE)
        {
            return Err("snapshot coat specialization differs from its input profile".into());
        }
        let rough_variant = matches!(
            self.renderer_profile.as_str(),
            ROUGH_LAMBERT_RENDERER_PROFILE | ROUGH_LAMBERT_EXTENDED_RENDERER_PROFILE
        );
        if !composite_surface
            && rough_variant
                != (self.prepared_profile == prepare::ROUGH_LAMBERT_PREPARED_INPUT_PROFILE)
        {
            return Err("snapshot rough Lambert model differs from its input profile".into());
        }
        let pbr_variant = matches!(
            self.renderer_profile.as_str(),
            ROUGH_PBR_RENDERER_PROFILE | ROUGH_PBR_EXTENDED_RENDERER_PROFILE
        );
        if !composite_surface
            && pbr_variant != (self.prepared_profile == prepare::ROUGH_PBR_PREPARED_INPUT_PROFILE)
        {
            return Err("snapshot rough PBR model differs from its input profile".into());
        }
        if !composite_surface
            && thin_variant != (self.prepared_profile == prepare::THIN_PREPARED_INPUT_PROFILE)
        {
            return Err("snapshot transport specialization differs from its input profile".into());
        }
        let (trace, resolve) = shader_digests(abi);
        if ![
            prepare::SOLID_PREPARED_INPUT_PROFILE,
            prepare::SUBSURFACE_PREPARED_INPUT_PROFILE,
            prepare::ANISOTROPY_PREPARED_INPUT_PROFILE,
            prepare::SHEEN_PREPARED_INPUT_PROFILE,
            prepare::COMPOSITE_SURFACE_PREPARED_INPUT_PROFILE,
            prepare::COMPOSITE_CLOSED_PREPARED_INPUT_PROFILE,
            prepare::PREPARED_INPUT_PROFILE,
            prepare::THIN_PREPARED_INPUT_PROFILE,
            prepare::COAT_PREPARED_INPUT_PROFILE,
            prepare::ROUGH_LAMBERT_PREPARED_INPUT_PROFILE,
            prepare::ROUGH_PBR_PREPARED_INPUT_PROFILE,
        ]
        .contains(&self.prepared_profile.as_str())
            || self.trace_shader_sha256 != trace
            || self.resolve_shader_sha256 != resolve
        {
            return Err(
                "render snapshot requires a different renderer/shader/input profile".into(),
            );
        }
        if !hex_valid(&self.base_prepared_input_sha256) {
            return Err("invalid snapshot prepared input digest".into());
        }
        if let Some(pose) = &self.instance_pose {
            pose.description.validate()?;
            if !hex_valid(&pose.effective_prepared_input_sha256) {
                return Err("invalid effective pose input digest".into());
            }
        }
        Ok(())
    }
    fn retained_bytes(&self) -> Result<usize, String> {
        Ok(size_of::<Self>()
            + self.schema_id.capacity()
            + self.base_prepared_input_sha256.capacity()
            + self.trace_shader_sha256.capacity()
            + self.resolve_shader_sha256.capacity()
            + self.renderer_profile.capacity()
            + self.prepared_profile.capacity()
            + self.instance_pose.as_ref().map_or(0, |v| {
                v.description.overrides.capacity() * size_of::<instance_pose::PoseOverride>()
                    + v.effective_prepared_input_sha256.capacity()
            })
            + metadata_heap(
                &self.model,
                &self.environment,
                &self.camera_selection,
                &self.parameters,
            )?)
    }
    fn to_value(&self) -> Result<Value, String> {
        self.validate()?;
        let model = match &self.model {
            SnapshotModel::Cornell => json!({"kind":"builtin","fixture":"cornell-v1"}),
            SnapshotModel::Materials => json!({"kind":"builtin","fixture":"material-spheres-v1"}),
            SnapshotModel::Glb {
                locator,
                receipt,
                selected_scene,
                import_snapshot_sha256,
            } => {
                json!({"kind":"glb","locator":locator,"source_bytes":receipt.source_bytes,"source_sha256":receipt.source_sha256.hex(),"prepared_glb_sha256":receipt.prepared_sha256.hex(),"preparation_profile":receipt.profile,"texture_edge":receipt.texture_edge,"tool_sha256":receipt.tools.map(|v|v.hex()),"source_dependencies":[],"selected_scene":selected_scene,"import_snapshot_sha256":import_snapshot_sha256})
            }
        };
        let environment = match &self.environment {
            SnapshotEnvironment::Original => json!({"kind":"original"}),
            SnapshotEnvironment::None => json!({"kind":"none"}),
            SnapshotEnvironment::File { locator, receipt } => {
                json!({"kind":"file","locator":locator,"source_bytes":receipt.source_bytes,"source_sha256":receipt.source_sha256.hex(),"decode_profile":receipt.decode_profile})
            }
        };
        let camera = match &self.camera_selection {
            CameraSelection::Fit => json!({"kind":"fit"}),
            CameraSelection::Custom => json!({"kind":"custom"}),
            CameraSelection::Source { node, key } => json!({"kind":"source","node":node,"key":key}),
        };
        let mut value = json!({"schema_id":self.schema_id,"schema_version":self.schema_version,"model":model,"environment":environment,"camera_selection":camera,"parameters":serde_json::to_value(&self.parameters).map_err(|_|"cannot encode render recipe parameters")?,"base_prepared_input_sha256":self.base_prepared_input_sha256,"renderer":{"profile":self.renderer_profile,"prepared_input_profile":self.prepared_profile,"trace_shader_sha256":self.trace_shader_sha256,"resolve_shader_sha256":self.resolve_shader_sha256}});
        if let Some(pose) = &self.instance_pose {
            value.as_object_mut().unwrap().insert(
                "instance_pose".into(),
                json!({
                    "description": pose.description.to_value()?,
                    "effective_prepared_input_sha256": pose.effective_prepared_input_sha256,
                }),
            );
        }
        Ok(value)
    }
    pub fn encode(&self, budget: &CpuBudget) -> Result<CpuOwned<Vec<u8>>, String> {
        let mut phase = budget.reserve(METADATA_PHASE).map_err(|e| e.to_string())?;
        let bytes = serde_json::to_vec_pretty(&self.to_value()?)
            .map_err(|_| "cannot encode render snapshot")?;
        if bytes.len() > MAX_SNAPSHOT_BYTES {
            return Err("render snapshot byte budget exceeded".into());
        }
        let retained = size_of::<Vec<u8>>() + bytes.capacity();
        phase.own(bytes, retained).map_err(|e| e.to_string())
    }
    pub fn decode(
        bytes: &[u8],
        budget: &CpuBudget,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<CpuOwned<Self>, String> {
        if bytes.is_empty() || bytes.len() > MAX_SNAPSHOT_BYTES {
            return Err("render snapshot byte budget exceeded".into());
        }
        let raw = crate::cpu_json::parse_with(bytes, budget, cancelled, |bytes| {
            serde_json::from_slice::<UniqueValue>(bytes)
                .map(|v| v.0)
                .map_err(|_| "invalid snapshot JSON or duplicate object key".into())
        })?;
        let mut phase = budget.reserve(METADATA_PHASE).map_err(|e| e.to_string())?;
        let id = raw
            .as_object()
            .and_then(|m| m.get("schema_id"))
            .ok_or("snapshot identity is required")?;
        let pose = match text(id, 64)? {
            SNAPSHOT_SCHEMA_ID => false,
            POSE_SNAPSHOT_SCHEMA_ID => true,
            _ => return Err("unsupported render snapshot identity".into()),
        };
        let map = object(
            &raw,
            if pose {
                &[
                    "schema_id",
                    "schema_version",
                    "model",
                    "environment",
                    "camera_selection",
                    "parameters",
                    "base_prepared_input_sha256",
                    "renderer",
                    "instance_pose",
                ][..]
            } else {
                &[
                    "schema_id",
                    "schema_version",
                    "model",
                    "environment",
                    "camera_selection",
                    "parameters",
                    "base_prepared_input_sha256",
                    "renderer",
                ][..]
            },
        )?;
        if unsigned(&map["schema_version"])? != SNAPSHOT_SCHEMA_VERSION {
            return Err("unsupported render snapshot version".into());
        }
        let instance_pose = if pose {
            let data = object(
                &map["instance_pose"],
                &["description", "effective_prepared_input_sha256"],
            )?;
            Some(SnapshotPose {
                description: instance_pose::decode_description(&data["description"])?,
                effective_prepared_input_sha256: digest(&data["effective_prepared_input_sha256"])?,
            })
        } else {
            None
        };
        let model = decode_model(&map["model"])?;
        let environment = decode_environment(&map["environment"])?;
        let camera_selection = decode_camera_selection(&map["camera_selection"])?;
        let renderer = object(
            &map["renderer"],
            &[
                "profile",
                "prepared_input_profile",
                "trace_shader_sha256",
                "resolve_shader_sha256",
            ],
        )?;
        // Borrow the admitted tree. Cloning an arbitrary parameter subtree here
        // would bypass the fixed typed metadata phase before validation.
        let parameters = RenderRecipeParameters::deserialize(&map["parameters"])
            .map_err(|_| "invalid render recipe parameter structure")?;
        let value = Self {
            schema_id: if pose {
                POSE_SNAPSHOT_SCHEMA_ID
            } else {
                SNAPSHOT_SCHEMA_ID
            }
            .into(),
            schema_version: SNAPSHOT_SCHEMA_VERSION,
            model,
            environment,
            camera_selection,
            parameters,
            base_prepared_input_sha256: digest(&map["base_prepared_input_sha256"])?,
            trace_shader_sha256: digest(&renderer["trace_shader_sha256"])?,
            resolve_shader_sha256: digest(&renderer["resolve_shader_sha256"])?,
            renderer_profile: text(&renderer["profile"], 256)?.into(),
            prepared_profile: text(&renderer["prepared_input_profile"], 256)?.into(),
            instance_pose,
        };
        value.validate()?;
        if cancelled() {
            return Err("snapshot decode cancelled".into());
        }
        let retained = value.retained_bytes()?;
        phase.own(value, retained).map_err(|e| e.to_string())
    }
    /// Check bytes before, and receipts after, loading. A concurrent source edit
    /// cannot substitute latest content. No device is created here.
    pub fn load(
        &self,
        directory: &Path,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<LoadedScene, String> {
        self.load_with_observer(directory, cancelled, None)
    }
    /// Same strict replay and receipt checks, with borrowed CPU stage observations.
    pub fn load_with_observer(
        &self,
        directory: &Path,
        cancelled: &dyn Fn() -> bool,
        observer: Option<&dyn Fn(crate::prepare::PreparationEvent)>,
    ) -> Result<LoadedScene, String> {
        self.load_with_observers(directory, cancelled, observer, None)
    }
    /// Strict source/receipt replay with borrowed preparation and source observations.
    pub fn load_with_observers(
        &self,
        directory: &Path,
        cancelled: &dyn Fn() -> bool,
        observer: Option<&dyn Fn(crate::prepare::PreparationEvent)>,
        source_observer: Option<&dyn Fn(crate::source_observation::SourceEvent)>,
    ) -> Result<LoadedScene, String> {
        self.validate()?;
        let budget = crate::cpu_budget::host_cpu_budget();
        let model = match &self.model {
            SnapshotModel::Cornell => ModelSource::Cornell,
            SnapshotModel::Materials => ModelSource::Materials,
            SnapshotModel::Glb {
                locator, receipt, ..
            } => {
                if crate::asset_prep::tool_digests_with_budget(budget, cancelled)? != receipt.tools
                {
                    return Err("snapshot converter tools changed; replay refused".into());
                }
                let path = resolve_locator(directory, locator);
                verify_file(
                    &path,
                    receipt.source_bytes,
                    receipt.source_sha256,
                    budget,
                    cancelled,
                )?;
                ModelSource::File(path)
            }
        };
        let environment = match &self.environment {
            SnapshotEnvironment::Original => EnvironmentSource::Original,
            SnapshotEnvironment::None => EnvironmentSource::None,
            SnapshotEnvironment::File { locator, receipt } => {
                let path = resolve_locator(directory, locator);
                verify_file(
                    &path,
                    receipt.source_bytes,
                    receipt.source_sha256,
                    budget,
                    cancelled,
                )?;
                EnvironmentSource::File(path)
            }
        };
        let loaded = loader::load_with_scene_choices_and_observers(
            LoadRequest {
                texture_edge: match &self.model {
                    SnapshotModel::Glb { receipt, .. } => receipt.texture_edge,
                    _ => 512,
                },
                model,
                environment,
                stage: stage_options(&self.parameters),
                selected_scene: match &self.model {
                    SnapshotModel::Glb { selected_scene, .. } => Some(*selected_scene),
                    _ => None,
                },
                source_views: None,
                frozen_model: None,
                canonical: None,
            },
            cancelled,
            &|_, _| {},
            observer,
            source_observer,
        )?;
        self.verify_loaded(&loaded)?;
        Ok(loaded)
    }
    pub fn verify_loaded(&self, loaded: &LoadedScene) -> Result<(), String> {
        if let SnapshotModel::Glb {
            receipt,
            selected_scene,
            import_snapshot_sha256,
            ..
        } = &self.model
        {
            let model = loaded
                .frozen_model
                .as_ref()
                .ok_or("snapshot lost frozen GLB receipt")?;
            let views = loaded
                .source_views
                .as_ref()
                .ok_or("snapshot lost source scene metadata")?;
            if model.receipt != *receipt
                || views.selected_scene != *selected_scene
                || views.import_snapshot_digest.hex() != *import_snapshot_sha256
            {
                return Err(
                    "snapshot source, converter/profile or import metadata mismatch".into(),
                );
            }
        }
        if let SnapshotEnvironment::File { receipt, .. } = &self.environment {
            if loaded.environment_receipt != Some(*receipt) {
                return Err("snapshot environment content/profile changed during loading".into());
            }
        }
        if renderer_profile(
            self.buffer_abi()?,
            render::pathtrace::tracer::TraceTransportSpecialization::for_prepared(&loaded.prepared),
        ) != self.renderer_profile
            || loaded.prepared.input_profile() != self.prepared_profile
            || hex(&loaded.prepared.render_input_digest()) != self.base_prepared_input_sha256
        {
            return Err("snapshot base prepared input differs; replay refused".into());
        }
        if self
            .parameters
            .material_overrides
            .iter()
            .any(|p| p.index as usize >= loaded.scene.materials.len())
        {
            return Err("snapshot material target is outside qualified input".into());
        }
        if let CameraSelection::Source { node, key } = &self.camera_selection {
            if !loaded.source_views.as_ref().is_some_and(|views| {
                views.cameras.iter().any(|camera| {
                    camera.source_node == *node
                        && camera.key == *key
                        && camera.unavailable_reason.is_none()
                })
            }) {
                return Err("snapshot source camera identity is unavailable or changed".into());
            }
        }
        let pose = camera(&self.parameters, loaded.prepared.origin())?;
        render::pathtrace::CameraSnapshot::new(
            pose,
            loaded.prepared.origin(),
            loaded.prepared.bounds(),
            (
                self.parameters.output.size[0],
                self.parameters.output.size[1],
            ),
        )?;
        Ok(())
    }
}
fn decode_model(value: &Value) -> Result<SnapshotModel, String> {
    match value
        .get("kind")
        .and_then(Value::as_str)
        .ok_or("snapshot model kind missing")?
    {
        "builtin" => {
            let row = object(value, &["kind", "fixture"])?;
            match text(&row["fixture"], 64)? {
                "cornell-v1" => Ok(SnapshotModel::Cornell),
                "material-spheres-v1" => Ok(SnapshotModel::Materials),
                _ => Err("unsupported builtin snapshot fixture".into()),
            }
        }
        "glb" => {
            let row = object(
                value,
                &[
                    "kind",
                    "locator",
                    "source_bytes",
                    "source_sha256",
                    "prepared_glb_sha256",
                    "preparation_profile",
                    "texture_edge",
                    "tool_sha256",
                    "source_dependencies",
                    "selected_scene",
                    "import_snapshot_sha256",
                ],
            )?;
            if text(&row["preparation_profile"], 256)? != MODEL_PREPARATION_PROFILE
                || !crate::asset_prep::valid_texture_edge(unsigned(&row["texture_edge"])?)
            {
                return Err("unsupported snapshot GLB preparation profile".into());
            }
            if row["source_dependencies"]
                .as_array()
                .is_none_or(|v| !v.is_empty())
            {
                return Err("snapshot profile accepts only self-contained GLB dependencies".into());
            }
            let tools = row["tool_sha256"]
                .as_array()
                .filter(|v| v.len() == 3)
                .ok_or("snapshot requires exactly three converter digests")?;
            Ok(SnapshotModel::Glb {
                locator: text(&row["locator"], MAX_LOCATOR)?.into(),
                receipt: PreparationReceipt {
                    source_sha256: blob(&row["source_sha256"])?,
                    source_bytes: file_size(&row["source_bytes"])?,
                    prepared_sha256: blob(&row["prepared_glb_sha256"])?,
                    profile: MODEL_PREPARATION_PROFILE,
                    texture_edge: unsigned(&row["texture_edge"])?,
                    tools: [blob(&tools[0])?, blob(&tools[1])?, blob(&tools[2])?],
                },
                selected_scene: unsigned(&row["selected_scene"])?,
                import_snapshot_sha256: digest(&row["import_snapshot_sha256"])?,
            })
        }
        _ => Err("unsupported snapshot model kind".into()),
    }
}
fn decode_environment(value: &Value) -> Result<SnapshotEnvironment, String> {
    match value
        .get("kind")
        .and_then(Value::as_str)
        .ok_or("snapshot environment kind missing")?
    {
        "original" => {
            object(value, &["kind"])?;
            Ok(SnapshotEnvironment::Original)
        }
        "none" => {
            object(value, &["kind"])?;
            Ok(SnapshotEnvironment::None)
        }
        "file" => {
            let row = object(
                value,
                &[
                    "kind",
                    "locator",
                    "source_bytes",
                    "source_sha256",
                    "decode_profile",
                ],
            )?;
            if text(&row["decode_profile"], 256)? != ENVIRONMENT_DECODE_PROFILE {
                return Err("unsupported snapshot environment decode profile".into());
            }
            Ok(SnapshotEnvironment::File {
                locator: text(&row["locator"], MAX_LOCATOR)?.into(),
                receipt: EnvironmentReceipt {
                    source_sha256: blob(&row["source_sha256"])?,
                    source_bytes: file_size(&row["source_bytes"])?,
                    decode_profile: ENVIRONMENT_DECODE_PROFILE,
                },
            })
        }
        _ => Err("unsupported snapshot environment kind".into()),
    }
}
fn decode_camera_selection(value: &Value) -> Result<CameraSelection, String> {
    match value
        .get("kind")
        .and_then(Value::as_str)
        .ok_or("snapshot camera selection missing")?
    {
        "fit" => {
            object(value, &["kind"])?;
            Ok(CameraSelection::Fit)
        }
        "custom" => {
            object(value, &["kind"])?;
            Ok(CameraSelection::Custom)
        }
        "source" => {
            let row = object(value, &["kind", "node", "key"])?;
            Ok(CameraSelection::Source {
                node: unsigned(&row["node"])?,
                key: text(&row["key"], 256)?.into(),
            })
        }
        _ => Err("unsupported snapshot camera selection".into()),
    }
}
fn resolve_locator(directory: &Path, locator: &str) -> PathBuf {
    let path = Path::new(locator);
    if path.is_absolute() {
        path.to_owned()
    } else {
        directory.join(path)
    }
}
fn verify_file(
    path: &Path,
    len: u64,
    expected: db::BlobId,
    budget: &CpuBudget,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    let mut phase = budget
        .reserve(len as usize + size_of::<Vec<u8>>())
        .map_err(|e| e.to_string())?;
    let bytes = read_bounded(path, len, cancelled)?;
    let retained = size_of::<Vec<u8>>() + bytes.capacity();
    let bytes = phase.own(bytes, retained).map_err(|e| e.to_string())?;
    if bytes.len() as u64 != len || db::BlobId::for_bytes(&bytes) != expected {
        return Err("snapshot locator bytes changed; source reload required".into());
    }
    Ok(())
}
fn read_bounded(path: &Path, limit: u64, cancelled: &dyn Fn() -> bool) -> Result<Vec<u8>, String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    if size == 0 || size > limit {
        return Err("snapshot file exceeds its declared byte budget".into());
    }
    let mut bytes = crate::cpu_scene::reserve(size as usize)?;
    let mut chunk = [0u8; 8192];
    loop {
        if cancelled() {
            return Err("snapshot file read cancelled".into());
        }
        let n = file.read(&mut chunk).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        if bytes.len() + n > size as usize {
            return Err("snapshot source changed size while reading".into());
        }
        bytes.extend_from_slice(&chunk[..n]);
    }
    Ok(bytes)
}
pub fn read_snapshot(
    path: &Path,
    budget: &CpuBudget,
    cancelled: &dyn Fn() -> bool,
) -> Result<CpuOwned<RenderJobSnapshot>, String> {
    let mut phase = budget
        .reserve(MAX_SNAPSHOT_BYTES + size_of::<Vec<u8>>())
        .map_err(|e| e.to_string())?;
    let bytes = read_bounded(path, MAX_SNAPSHOT_BYTES as u64, cancelled)?;
    let retained = size_of::<Vec<u8>>() + bytes.capacity();
    let bytes = phase.own(bytes, retained).map_err(|e| e.to_string())?;
    RenderJobSnapshot::decode(&bytes, budget, cancelled)
}
/// Publish a complete new artifact without overwriting any existing path. Both
/// paths live in one directory; unsupported hard links return an explicit error.
pub fn write_snapshot_new(
    path: &Path,
    snapshot: &RenderJobSnapshot,
    budget: &CpuBudget,
) -> Result<(), String> {
    let bytes = snapshot.encode(budget)?;
    write_artifact_new(path, |file| {
        file.write_all(&bytes).map_err(|e| e.to_string())
    })
}
/// Same publication policy for snapshot and image exports. Streaming encoders
/// write to the already opened file, so no temporary-name reopen is necessary.
pub fn write_artifact_new(
    path: &Path,
    encode: impl FnOnce(&mut File) -> Result<(), String>,
) -> Result<(), String> {
    if path.as_os_str().as_encoded_bytes().len() > MAX_LOCATOR {
        return Err("export path exceeds metadata budget".into());
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temporary = None;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    for _ in 0..128 {
        let next = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_add(1))
            .map_err(|_| "snapshot staging identity exhausted")?;
        let candidate = parent.join(format!(
            ".cell-render-export-{}-{next}.tmp",
            std::process::id()
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                temporary = Some((candidate, file));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    let (temporary_path, mut file) = temporary.ok_or("snapshot staging path budget exhausted")?;
    let result = (|| {
        encode(&mut file)?;
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        std::fs::hard_link(&temporary_path, path).map_err(|e| e.to_string())?;
        Ok(())
    })();
    let cleanup = std::fs::remove_file(&temporary_path);
    if result.is_ok() && cleanup.is_err() {
        return Err(
            "snapshot published, but staging cleanup failed; do not retry publication".into(),
        );
    }
    result
}

pub fn stage_options(parameters: &RenderRecipeParameters) -> StageOptions {
    let (stage, stage_recipe) = match &parameters.stage {
        RecipeStage::None => (StageKind::None, None),
        RecipeStage::Floor => (StageKind::Floor, None),
        RecipeStage::Pedestal => (StageKind::Pedestal, None),
        RecipeStage::Parts { recipe } => (
            recipe
                .preset
                .map(StageKind::Preset)
                .unwrap_or(StageKind::None),
            Some(recipe.clone()),
        ),
    };
    let (lighting, studio_recipe) = match &parameters.lighting {
        RecipeLighting::Source => (LightingPreset::Model, None),
        RecipeLighting::None => (LightingPreset::None, None),
        RecipeLighting::Studio => (LightingPreset::Studio, None),
        RecipeLighting::LightBox => (LightingPreset::LightBox, None),
        RecipeLighting::Lights { recipe } => (
            recipe
                .preset
                .map(LightingPreset::Preset)
                .unwrap_or(LightingPreset::None),
            Some(recipe.clone()),
        ),
    };
    StageOptions {
        stage,
        lighting,
        stage_recipe,
        studio_recipe,
    }
}
pub fn camera(
    parameters: &RenderRecipeParameters,
    new_origin: [f64; 3],
) -> Result<TraceCamera, String> {
    render::pathtrace::recipe_input::camera_at(parameters, [0.; 3], new_origin)
}
pub fn trace_settings_at(
    parameters: &RenderRecipeParameters,
    new_origin: [f64; 3],
) -> Result<TraceSettings, String> {
    render::pathtrace::recipe_input::trace_settings_at(parameters, [0.; 3], new_origin)
}
pub fn trace_settings(parameters: &RenderRecipeParameters) -> TraceSettings {
    render::pathtrace::recipe_input::map_trace_settings(&parameters.trace)
}
pub fn parameters(
    camera: TraceCamera,
    origin: [f64; 3],
    settings: TraceSettings,
    size: (u32, u32),
    spp: u32,
    batch: u32,
    exposure: f32,
    display_profile: RecipeDisplayProfile,
    denoise: RecipeDenoise,
    options: &StageOptions,
    patches: &[(usize, f32, f32)],
) -> Result<RenderRecipeParameters, String> {
    if let Some(recipe) = &options.stage_recipe {
        recipe.validate().map_err(str::to_owned)?;
    }
    if let Some(recipe) = &options.studio_recipe {
        recipe.validate().map_err(str::to_owned)?;
    }
    if patches.len() > 128 {
        return Err("recipe material override budget exceeded".into());
    }
    let stage = if let Some(recipe) = &options.stage_recipe {
        RecipeStage::Parts {
            recipe: recipe.clone(),
        }
    } else {
        match options.stage {
            StageKind::None => RecipeStage::None,
            StageKind::Floor => RecipeStage::Floor,
            StageKind::Pedestal => RecipeStage::Pedestal,
            StageKind::Preset(p) => RecipeStage::Parts {
                recipe: StageRecipe::from_preset(p),
            },
        }
    };
    let lighting = if let Some(recipe) = &options.studio_recipe {
        RecipeLighting::Lights {
            recipe: recipe.clone(),
        }
    } else {
        match options.lighting {
            LightingPreset::Model => RecipeLighting::Source,
            LightingPreset::None => RecipeLighting::None,
            LightingPreset::Studio => RecipeLighting::Studio,
            LightingPreset::LightBox => RecipeLighting::LightBox,
            LightingPreset::Preset(p) => RecipeLighting::Lights {
                recipe: StudioRecipe::from_preset(p),
            },
        }
    };
    let parameters = RenderRecipeParameters {
        camera: RecipeCamera {
            origin,
            position: camera.position,
            target: camera.target,
            up: camera.up,
            projection: match camera.projection {
                TraceProjection::Perspective => RecipeProjection::Perspective,
                TraceProjection::Orthographic { half_height } => {
                    RecipeProjection::Orthographic { half_height }
                }
            },
            fov_y_degrees: camera.fov_y,
            aspect_ratio: camera.aspect_ratio,
            near: camera.near,
            far: camera.far,
        },
        trace: RecipeTrace {
            mask_filter: settings.mask_filter,
            normal_filter: settings.normal_filter,
            sampling: settings.sampling,
            grounded_background: settings.grounded_background,
            shadow_catcher: settings.shadow_catcher,
            seed: settings.seed,
            max_bounces: settings.max_bounces,
            diffuse_bounces: settings.diffuse_bounces,
            glossy_bounces: settings.glossy_bounces,
            roulette_start: settings.roulette_start,
            environment_rotation_radians: settings.environment_rotation,
            environment_intensity: settings.environment_intensity,
            diagnostic: match settings.debug_mode {
                0 => RecipeDiagnostic::Beauty,
                1 => RecipeDiagnostic::Normals,
                2 => RecipeDiagnostic::Depth,
                _ => return Err("unsupported diagnostic mode".into()),
            },
            background: match settings.background_mode {
                0 => RecipeBackground::Environment,
                1 => RecipeBackground::White,
                2 => RecipeBackground::Gray,
                3 => RecipeBackground::Black,
                4 => RecipeBackground::Transparent,
                _ => return Err("unsupported background mode".into()),
            },
        },
        output: RecipeOutput {
            display_profile,
            size: [size.0, size.1],
            samples_per_pixel: spp,
            batch_pixels: batch,
            exposure_ev: exposure,
            denoise,
        },
        stage,
        lighting,
        material_overrides: patches
            .iter()
            .map(|&(index, metallic, roughness)| {
                Ok(RecipeMaterialOverride {
                    index: index
                        .try_into()
                        .map_err(|_| "material target index overflow")?,
                    metallic,
                    roughness,
                })
            })
            .collect::<Result<_, String>>()?,
    };
    parameters.validate().map_err(str::to_owned)?;
    Ok(parameters)
}

struct UniqueValue(Value);
impl<'de> serde::Deserialize<'de> for UniqueValue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = UniqueValue;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("JSON with unique object keys")
            }
            fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<Self::Value, E> {
                Ok(UniqueValue(v.into()))
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(UniqueValue(v.into()))
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(UniqueValue(v.into()))
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Self::Value, E> {
                serde_json::Number::from_f64(v)
                    .map(|v| UniqueValue(Value::Number(v)))
                    .ok_or_else(|| E::custom("nonfinite snapshot number"))
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(UniqueValue(v.into()))
            }
            fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(UniqueValue(v.into()))
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(UniqueValue(Value::Null))
            }
            fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(UniqueValue(Value::Null))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Self::Value, A::Error> {
                let mut values = Vec::new();
                while let Some(value) = seq.next_element::<UniqueValue>()? {
                    values.push(value.0);
                }
                Ok(UniqueValue(Value::Array(values)))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut values = Map::new();
                while let Some(key) = map.next_key::<String>()? {
                    if values.contains_key(&key) {
                        return Err(serde::de::Error::custom("duplicate snapshot object key"));
                    }
                    values.insert(key, map.next_value::<UniqueValue>()?.0);
                }
                Ok(UniqueValue(Value::Object(values)))
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "M48 actual GPU static recipe qualification must reject derived instance pose"]
    fn static_recipe_capture_rejects_pending_and_applied_refit_then_accepts_base_restore() {
        use render::core::device_resources::DeviceResources;
        let domain = pollster::block_on(async {
            let instance = Arc::new(wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle(),
            ));
            let adapter = instance.request_adapter(&Default::default()).await.unwrap();
            eprintln!("M48 snapshot qualification: {:?}", adapter.get_info());
            let profile = render::core::device_profile::for_adapter(
                &adapter,
                render::pathtrace::gpu_requirements(true),
            )
            .unwrap();
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    required_limits: profile.limits,
                    ..Default::default()
                })
                .await
                .unwrap();
            DeviceResources::new(instance, device, queue, Default::default())
        });
        let errors = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let loaded = loaded();
        let budget = CpuBudget::new(64 * 1024 * 1024);
        let capture = capture(&loaded, &budget);
        let parts = || {
            Ok((
                capture.model.clone(),
                capture.environment.clone(),
                capture.camera_selection.clone(),
                capture.parameters.clone(),
                loaded.prepared.clone(),
            ))
        };
        let mut job = crate::job::RenderJob::new(
            domain.clone(),
            loaded.prepared.clone(),
            loaded.prepared.default_camera(),
            32,
            32,
            4,
        )
        .unwrap();
        let before = SnapshotCapture::new_for_tracer(&budget, &job.tracer, parts).unwrap();
        let before = before.freeze(&budget).unwrap();
        let encoded = before.encode(&budget).unwrap();
        let other_job = render::pathtrace::job::RenderJob::new_with_abi(
            domain.clone(),
            loaded.prepared.clone(),
            loaded.prepared.default_camera(),
            32,
            32,
            4,
            TraceAbi::Extended8,
        )
        .unwrap();
        let other_capture =
            SnapshotCapture::new_for_tracer(&budget, &other_job.tracer, parts).unwrap();
        assert_eq!(
            other_capture.freeze(&budget).unwrap().buffer_abi().unwrap(),
            TraceAbi::Extended8
        );
        assert!(
            other_capture
                .freeze_with_abi(&budget, TraceAbi::Compact4)
                .is_err()
        );
        let original: Vec<_> = loaded.scene.instances.iter().map(|v| v.world).collect();
        let mut worlds = original.clone();
        worlds[0][3][0] += 0.5;
        let changed = crate::cpu_prepare::prepare_instance_refit_with_budget(
            &loaded.prepared,
            &worlds,
            crate::cpu_budget::host_cpu_budget(),
            &|| false,
        )
        .unwrap();
        assert!(job.set_instance_refit(changed.clone()).unwrap());
        let used = budget.stats().unwrap().used;
        assert!(SnapshotCapture::new_for_tracer(&budget, &job.tracer, parts).is_err());
        assert_eq!(budget.stats().unwrap().used, used);
        assert!(job.tracer.applied_prepared_input_digest().is_err());
        let finish = |job: &mut crate::job::RenderJob| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while !job.is_complete() {
                assert!(std::time::Instant::now() < deadline, "M48 job watchdog");
                job.advance().unwrap();
                domain
                    .device()
                    .poll(wgpu::PollType::Wait {
                        submission_index: None,
                        timeout: Some(std::time::Duration::from_secs(5)),
                    })
                    .unwrap();
            }
        };
        finish(&mut job);
        assert_eq!(
            job.tracer.applied_prepared_input_digest().unwrap(),
            changed.render_input_digest()
        );
        assert!(SnapshotCapture::new_for_tracer(&budget, &job.tracer, parts).is_err());
        assert_eq!(budget.stats().unwrap().used, used);
        // A capture already frozen before the pose remains that earlier request.
        assert_eq!(&*before.encode(&budget).unwrap(), &*encoded);
        let restored = crate::cpu_prepare::prepare_instance_refit_with_budget(
            &loaded.prepared,
            &original,
            crate::cpu_budget::host_cpu_budget(),
            &|| false,
        )
        .unwrap();
        assert!(job.set_instance_refit(restored).unwrap());
        finish(&mut job);
        let after = SnapshotCapture::new_for_tracer(&budget, &job.tracer, parts).unwrap();
        let after = after.freeze(&budget).unwrap();
        assert_eq!(&*after.encode(&budget).unwrap(), &*encoded);
        assert_eq!(
            job.tracer.applied_prepared_input_digest().unwrap(),
            loaded.prepared.render_input_digest()
        );
        assert!(pollster::block_on(errors.pop()).is_none());
    }
    fn loaded() -> LoadedScene {
        loader::load(
            LoadRequest {
                texture_edge: 512,
                model: ModelSource::Materials,
                environment: EnvironmentSource::Original,
                stage: StageOptions::default(),
                selected_scene: None,
                source_views: None,
                frozen_model: None,
                canonical: None,
            },
            &|| false,
        )
        .unwrap()
    }
    fn capture(loaded: &LoadedScene, budget: &CpuBudget) -> CpuOwned<SnapshotCapture> {
        SnapshotCapture::new(budget, || {
            Ok((
                SnapshotModel::Materials,
                SnapshotEnvironment::Original,
                CameraSelection::Custom,
                parameters(
                    loaded.prepared.default_camera(),
                    loaded.prepared.origin(),
                    TraceSettings {
                        seed: 31,
                        background_mode: 4,
                        ..Default::default()
                    },
                    (64, 64),
                    2,
                    4096,
                    0.5,
                    RecipeDisplayProfile::default(),
                    RecipeDenoise::Off,
                    &StageOptions::default(),
                    &[(1, 0.4, 0.7)],
                )?,
                loaded.prepared.clone(),
            ))
        })
        .unwrap()
    }
    #[test]
    fn glb_receipt_roundtrips_all_texture_qualities_and_rejects_foreign_policy() {
        let hash = db::BlobId::for_bytes(b"source").hex();
        let mut value = json!({
            "kind":"glb", "locator":"model.glb", "source_bytes":6,
            "source_sha256":hash, "prepared_glb_sha256":hash,
            "preparation_profile":MODEL_PREPARATION_PROFILE, "texture_edge":512,
            "tool_sha256":[hash,hash,hash], "source_dependencies":[],
            "selected_scene":0, "import_snapshot_sha256":hash,
        });
        for edge in [512, 1024, 2048, 0] {
            value["texture_edge"] = json!(edge);
            let SnapshotModel::Glb { receipt, .. } = decode_model(&value).unwrap() else {
                panic!()
            };
            assert_eq!(receipt.texture_edge, edge);
        }
        for edge in [1, 768, 4096] {
            value["texture_edge"] = json!(edge);
            assert!(decode_model(&value).is_err());
        }
        value["texture_edge"] = json!(512);
        value["preparation_profile"] =
            json!("gltf-prep-v1;maxtri=200000;texture-budget=6291456;decoded=134217728");
        assert!(decode_model(&value).is_err());
    }
    #[test]
    fn strict_envelope_roundtrip_preserves_pose_settings_and_material_qualification() {
        let loaded = loaded();
        let budget = CpuBudget::new(16 * 1024 * 1024);
        let capture = capture(&loaded, &budget);
        let snapshot = capture.freeze(&budget).unwrap();
        let bytes = snapshot.encode(&budget).unwrap();
        let decoded = RenderJobSnapshot::decode(&bytes, &budget, &|| false).unwrap();
        assert_eq!(*decoded, *snapshot);
        decoded.verify_loaded(&loaded).unwrap();
        assert_eq!(
            camera(&decoded.parameters, loaded.prepared.origin()).unwrap(),
            loaded.prepared.default_camera()
        );
        assert_eq!(trace_settings(&decoded.parameters).seed, 31);
        assert_eq!(decoded.parameters.material_overrides[0].index, 1);
        let replay = decoded.load(Path::new("."), &|| false).unwrap();
        decoded.verify_loaded(&replay).unwrap();
        drop(decoded);
        drop(bytes);
        drop(snapshot);
        drop(capture);
        assert_eq!(budget.stats().unwrap().used, 0);
    }
    #[test]
    fn buffer_abi_keys_are_exact_and_do_not_accept_automatic_selection() {
        for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
            assert_eq!(buffer_abi_from_key(buffer_abi_key(abi)).unwrap(), abi);
        }
        for key in ["", "auto", "compact", "extended", "Compact4", "extended8 "] {
            assert!(buffer_abi_from_key(key).is_err(), "{key:?}");
        }
    }
    #[test]
    fn environment_u24_profiles_reject_all_previous_renderer_and_input_domains() {
        let loaded = loaded();
        let budget = CpuBudget::new(16 * 1024 * 1024);
        let snapshot = capture(&loaded, &budget).freeze(&budget).unwrap();
        for profile in [
            RENDERER_PROFILE,
            EXTENDED_RENDERER_PROFILE,
            THIN_RENDERER_PROFILE,
            THIN_EXTENDED_RENDERER_PROFILE,
            COAT_RENDERER_PROFILE,
            COAT_EXTENDED_RENDERER_PROFILE,
            ROUGH_LAMBERT_RENDERER_PROFILE,
            ROUGH_LAMBERT_EXTENDED_RENDERER_PROFILE,
            ROUGH_PBR_RENDERER_PROFILE,
            ROUGH_PBR_EXTENDED_RENDERER_PROFILE,
            SOLID_RENDERER_PROFILE,
            SOLID_EXTENDED_RENDERER_PROFILE,
        ] {
            let mut old = (*snapshot).clone();
            old.renderer_profile = profile.strip_suffix("-env-u24-v1").unwrap().into();
            assert!(old.validate().is_err(), "{profile}");
        }
        for profile in [
            prepare::PREPARED_INPUT_PROFILE,
            prepare::THIN_PREPARED_INPUT_PROFILE,
            prepare::COAT_PREPARED_INPUT_PROFILE,
            prepare::ROUGH_LAMBERT_PREPARED_INPUT_PROFILE,
            prepare::ROUGH_PBR_PREPARED_INPUT_PROFILE,
            prepare::SOLID_PREPARED_INPUT_PROFILE,
            prepare::SUBSURFACE_PREPARED_INPUT_PROFILE,
            prepare::SHEEN_PREPARED_INPUT_PROFILE,
            prepare::ANISOTROPY_PREPARED_INPUT_PROFILE,
            prepare::COMPOSITE_SURFACE_PREPARED_INPUT_PROFILE,
            prepare::COMPOSITE_CLOSED_PREPARED_INPUT_PROFILE,
        ] {
            let mut old = (*snapshot).clone();
            old.prepared_profile = profile.strip_suffix("-env-u24-v1").unwrap().into();
            assert!(old.validate().is_err(), "{profile}");
        }
    }
    #[test]
    fn transport_profiles_are_derived_and_reject_mismatched_input_domains() {
        use render::pathtrace::input::*;
        let loaded = loaded();
        let budget = CpuBudget::new(16 * 1024 * 1024);
        let snapshot = capture(&loaded, &budget).freeze(&budget).unwrap();
        let mut material = TraceMaterial::default();
        material.roughness = 0.;
        material.double_sided = true;
        material.extensions.transmission.factor = 1.;
        let mut scene = TraceScene {
            meshes: vec![TraceMesh {
                name: "controlled profile triangle".into(),
                geometry: cell_3d::asset::DecodedPrimitive {
                    positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
                    indices: vec![0, 1, 2],
                    normals: None,
                    tangents: None,
                    colors: None,
                    texcoords: vec![],
                    joints: None,
                    weights: None,
                },
            }],
            materials: vec![material],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world: IDENTITY,
            }],
            ..Default::default()
        };
        let thin = prepare::prepare(&scene).unwrap();
        let derived = render::pathtrace::tracer::TraceTransportSpecialization::for_prepared(&thin);
        assert!(derived.is_thin());
        for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
            let mut value = (*snapshot).clone();
            value.renderer_profile = renderer_profile(abi, derived).into();
            value.trace_shader_sha256 = shader_digests(abi).0;
            assert!(value.validate().is_err());
            value.prepared_profile = thin.input_profile().into();
            assert!(value.validate().is_ok());
            assert_eq!(value.buffer_abi().unwrap(), abi);
            assert!(value.verify_loaded(&loaded).is_err());
            value.renderer_profile = renderer_profile(
                abi,
                render::pathtrace::tracer::TraceTransportSpecialization::for_prepared(
                    &loaded.prepared,
                ),
            )
            .into();
            assert!(value.validate().is_err());
        }
        scene.materials[0].extensions.transmission.factor = 0.;
        scene.materials[0].extensions.clearcoat.weight = 0.5;
        let coat = prepare::prepare(&scene).unwrap();
        let derived = render::pathtrace::tracer::TraceTransportSpecialization::for_prepared(&coat);
        assert!(derived.is_coated() && !derived.is_thin());
        for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
            let mut value = (*snapshot).clone();
            value.renderer_profile = renderer_profile(abi, derived).into();
            value.trace_shader_sha256 = shader_digests(abi).0;
            assert!(value.validate().is_err());
            value.prepared_profile = coat.input_profile().into();
            assert!(value.validate().is_ok());
            assert_eq!(value.buffer_abi().unwrap(), abi);
            assert!(value.verify_loaded(&loaded).is_err());
            value.renderer_profile = "cell-pathtrace-material30-f90-ms-horizon95-scalar-u24-specialized-opaque-compact4-v7".into();
            assert!(value.validate().is_err());
        }
    }
    // Synthetic CPU source: these tests exercise snapshot identity against a
    // fresh prepare of the same frozen input. File/GLB loader replay is separate.
    fn composite_loaded(kind: u8, budget: &CpuBudget) -> LoadedScene {
        use render::pathtrace::input::*;
        let closed = kind == 1;
        let thin = kind == 2;
        let mut first = TraceMaterial::default();
        if closed {
            first.double_sided = true;
            first.extensions.subsurface.weight = 0.5;
            first.extensions.subsurface.anisotropy = 0.6;
        } else if thin {
            first.double_sided = true;
            first.roughness = 0.;
            first.extensions.transmission.factor = 1.;
        } else {
            first.extensions.clearcoat.weight = 0.5;
        }
        let mut second = TraceMaterial::default();
        second.extensions.sheen.weight = 0.5;
        let mut shifted = IDENTITY;
        shifted[3][0] = 4.;
        let scene = TraceScene {
            name: "snapshot composite identity fixture".into(),
            meshes: vec![TraceMesh {
                name: "closed cube and independent surface".into(),
                geometry: if thin {
                    cell_3d::asset::DecodedPrimitive {
                        positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
                        indices: vec![0, 1, 2],
                        normals: None,
                        tangents: None,
                        colors: None,
                        texcoords: vec![],
                        joints: None,
                        weights: None,
                    }
                } else {
                    cell_3d::asset::DecodedPrimitive {
                        positions: vec![
                            [-1., -1., -1.],
                            [1., -1., -1.],
                            [1., 1., -1.],
                            [-1., 1., -1.],
                            [-1., -1., 1.],
                            [1., -1., 1.],
                            [1., 1., 1.],
                            [-1., 1., 1.],
                        ],
                        indices: vec![
                            0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 4, 7, 0, 7, 3, 1, 2, 6, 1, 6, 5,
                            0, 1, 5, 0, 5, 4, 3, 7, 6, 3, 6, 2,
                        ],
                        normals: None,
                        tangents: None,
                        colors: None,
                        texcoords: vec![],
                        joints: None,
                        weights: None,
                    }
                },
            }],
            materials: vec![first, second],
            instances: vec![
                TraceInstance {
                    mesh: 0,
                    material: 0,
                    world: IDENTITY,
                },
                TraceInstance {
                    mesh: 0,
                    material: 1,
                    world: shifted,
                },
            ],
            ..Default::default()
        };
        let base = Arc::new(scene.clone());
        let bytes = crate::cpu_scene::retained_scene_bytes(&base).unwrap() + 2 * size_of::<usize>();
        budget
            .reserve(bytes)
            .unwrap()
            .bind_arc(&base, bytes)
            .unwrap();
        let bytes = crate::cpu_scene::retained_scene_bytes(&scene).unwrap();
        let scene = budget.reserve(bytes).unwrap().own(scene, bytes).unwrap();
        let prepared = crate::cpu_prepare::prepare_with_budget(&scene, budget, &|| false).unwrap();
        LoadedScene {
            base,
            scene,
            prepared,
            model_path: None,
            environment_path: None,
            environment_receipt: None,
            keep_camera: false,
            source_views: None,
            frozen_model: None,
            canonical: None,
            raster: Err("CPU snapshot identity fixture has no raster source".into()),
        }
    }

    fn composite_capture(loaded: &LoadedScene, budget: &CpuBudget) -> CpuOwned<SnapshotCapture> {
        let settings = TraceSettings {
            max_bounces: 8,
            diffuse_bounces: 8,
            glossy_bounces: 8,
            roulette_start: 8,
            ..Default::default()
        };
        render::pathtrace::tracer::validate_scene_settings(&loaded.prepared, settings).unwrap();
        SnapshotCapture::new(budget, || {
            Ok((
                SnapshotModel::Materials,
                SnapshotEnvironment::Original,
                CameraSelection::Custom,
                parameters(
                    loaded.prepared.default_camera(),
                    loaded.prepared.origin(),
                    settings,
                    (32, 32),
                    2,
                    4096,
                    0.5,
                    RecipeDisplayProfile::default(),
                    RecipeDenoise::Off,
                    &StageOptions::default(),
                    &[],
                )?,
                loaded.prepared.clone(),
            ))
        })
        .unwrap()
    }

    #[test]
    fn composite_profiles_roundtrip_both_abis_and_verify_fresh_preparation() {
        for kind in 0..3 {
            let closed = kind == 1;
            let thin = kind == 2;
            let budget = CpuBudget::new(256 * 1024 * 1024);
            let loaded = composite_loaded(kind, &budget);
            let profile = if closed {
                prepare::COMPOSITE_CLOSED_PREPARED_INPUT_PROFILE
            } else {
                prepare::COMPOSITE_SURFACE_PREPARED_INPUT_PROFILE
            };
            assert_eq!(loaded.prepared.input_profile(), profile);
            let derived = render::pathtrace::tracer::TraceTransportSpecialization::for_prepared(
                &loaded.prepared,
            );
            assert_eq!(derived.is_solid(), closed);
            assert_eq!(derived.is_coated(), !closed && !thin);
            assert_eq!(derived.is_thin(), thin);
            let capture = composite_capture(&loaded, &budget);
            let mut abi_digest = None;
            for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
                let snapshot = capture.freeze_with_abi(&budget, abi).unwrap();
                assert_eq!(snapshot.prepared_profile, profile);
                assert_eq!(snapshot.renderer_profile, renderer_profile(abi, derived));
                assert_eq!(snapshot.buffer_abi().unwrap(), abi);
                if let Some(digest) = &abi_digest {
                    assert_eq!(&snapshot.base_prepared_input_sha256, digest);
                } else {
                    abi_digest = Some(snapshot.base_prepared_input_sha256.clone());
                }
                let bytes = snapshot.encode(&budget).unwrap();
                let decoded = RenderJobSnapshot::decode(&bytes, &budget, &|| false).unwrap();
                assert_eq!(*decoded, *snapshot);
                decoded.verify_loaded(&loaded).unwrap();
                let mut replay = composite_loaded(kind, &budget);
                assert!(!Arc::ptr_eq(&loaded.prepared, &replay.prepared));
                decoded.verify_loaded(&replay).unwrap();
                // Valid author data can change while retaining the same model
                // family/profile. The complete prepared digest must catch it.
                replay.scene.materials[1].extensions.sheen.weight = 0.25;
                replay.prepared =
                    crate::cpu_prepare::prepare_with_budget(&replay.scene, &budget, &|| false)
                        .unwrap();
                assert_eq!(replay.prepared.input_profile(), profile);
                assert!(
                    decoded
                        .verify_loaded(&replay)
                        .unwrap_err()
                        .contains("base prepared input differs")
                );
            }
            drop(capture);
            drop(loaded);
            assert_eq!(budget.stats().unwrap().used, 0);
        }
    }

    #[test]
    fn composite_profiles_reject_tampered_renderer_transport_and_input_domains() {
        for kind in 0..3 {
            let closed = kind == 1;
            let thin = kind == 2;
            let budget = CpuBudget::new(256 * 1024 * 1024);
            let loaded = composite_loaded(kind, &budget);
            let capture = composite_capture(&loaded, &budget);
            for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
                let snapshot = capture.freeze_with_abi(&budget, abi).unwrap();
                let original = snapshot.to_value().unwrap();
                let before = budget.stats().unwrap().used;
                let opposite_composite = if closed {
                    prepare::COMPOSITE_SURFACE_PREPARED_INPUT_PROFILE
                } else {
                    prepare::COMPOSITE_CLOSED_PREPARED_INPUT_PROFILE
                };
                for (key, value) in [
                    ("profile", "unknown-composite-renderer-v1"),
                    ("prepared_input_profile", "unknown-composite-input-v1"),
                    ("prepared_input_profile", opposite_composite),
                ] {
                    let mut bad = original.clone();
                    bad["renderer"][key] = json!(value);
                    assert!(
                        RenderJobSnapshot::decode(
                            &serde_json::to_vec(&bad).unwrap(),
                            &budget,
                            &|| false
                        )
                        .is_err(),
                        "closed={closed}, ABI={abi:?}, field={key}, value={value}"
                    );
                    assert_eq!(budget.stats().unwrap().used, before);
                }
                // Composite Surface intentionally admits several surface
                // transports at the metadata stage. Replay must still derive
                // the exact transport from the newly prepared immutable input.
                let mut changed_transport = original.clone();
                changed_transport["renderer"]["profile"] = json!(match abi {
                    TraceAbi::Compact4 => RENDERER_PROFILE,
                    TraceAbi::Extended8 => EXTENDED_RENDERER_PROFILE,
                });
                let parsed = RenderJobSnapshot::decode(
                    &serde_json::to_vec(&changed_transport).unwrap(),
                    &budget,
                    &|| false,
                );
                if closed {
                    assert!(parsed.is_err());
                } else {
                    let parsed = parsed.unwrap();
                    assert!(
                        parsed
                            .verify_loaded(&loaded)
                            .unwrap_err()
                            .contains("base prepared input differs")
                    );
                }
                assert_eq!(budget.stats().unwrap().used, before);
                // A known single-family input domain has valid syntax and can
                // match the transport, but cannot relabel a composite owner.
                let mut changed_domain = original.clone();
                changed_domain["renderer"]["prepared_input_profile"] = json!(if closed {
                    prepare::SUBSURFACE_PREPARED_INPUT_PROFILE
                } else if thin {
                    prepare::THIN_PREPARED_INPUT_PROFILE
                } else {
                    prepare::COAT_PREPARED_INPUT_PROFILE
                });
                let parsed = RenderJobSnapshot::decode(
                    &serde_json::to_vec(&changed_domain).unwrap(),
                    &budget,
                    &|| false,
                )
                .unwrap();
                assert!(
                    parsed
                        .verify_loaded(&loaded)
                        .unwrap_err()
                        .contains("base prepared input differs")
                );
                drop(parsed);
                assert_eq!(budget.stats().unwrap().used, before);
                let mut mixed_abi = original.clone();
                let other_abi = if abi == TraceAbi::Compact4 {
                    TraceAbi::Extended8
                } else {
                    TraceAbi::Compact4
                };
                mixed_abi["renderer"]["profile"] = json!(renderer_profile(
                    other_abi,
                    render::pathtrace::tracer::TraceTransportSpecialization::for_prepared(
                        &loaded.prepared
                    )
                ));
                assert!(
                    RenderJobSnapshot::decode(
                        &serde_json::to_vec(&mixed_abi).unwrap(),
                        &budget,
                        &|| false
                    )
                    .is_err()
                );
                assert_eq!(budget.stats().unwrap().used, before);
            }
            drop(capture);
            drop(loaded);
            assert_eq!(budget.stats().unwrap().used, 0);
        }
    }

    #[test]
    fn both_buffer_abis_roundtrip_with_the_same_canonical_input_and_parameters() {
        let loaded = loaded();
        let budget = CpuBudget::new(16 * 1024 * 1024);
        let capture = capture(&loaded, &budget);
        let compact = capture.freeze(&budget).unwrap();
        let extended = capture
            .freeze_with_abi(&budget, TraceAbi::Extended8)
            .unwrap();
        assert_eq!(compact.buffer_abi().unwrap(), TraceAbi::Compact4);
        assert_eq!(extended.buffer_abi().unwrap(), TraceAbi::Extended8);
        assert_eq!(compact.parameters, extended.parameters);
        assert_eq!(compact.model, extended.model);
        assert_eq!(compact.environment, extended.environment);
        assert_eq!(compact.camera_selection, extended.camera_selection);
        assert_eq!(compact.prepared_profile, extended.prepared_profile);
        assert_eq!(
            compact.base_prepared_input_sha256,
            extended.base_prepared_input_sha256
        );
        assert_ne!(compact.renderer_profile, extended.renderer_profile);
        assert_ne!(compact.trace_shader_sha256, extended.trace_shader_sha256);
        assert_eq!(
            compact.resolve_shader_sha256,
            extended.resolve_shader_sha256
        );
        for snapshot in [&compact, &extended] {
            let bytes = snapshot.encode(&budget).unwrap();
            let decoded = RenderJobSnapshot::decode(&bytes, &budget, &|| false).unwrap();
            assert_eq!(*decoded, **snapshot);
            decoded.verify_loaded(&loaded).unwrap();
        }
        drop(extended);
        drop(compact);
        drop(capture);
        assert_eq!(budget.stats().unwrap().used, 0);
    }
    #[test]
    fn mixed_or_unknown_buffer_abi_qualification_is_rejected_and_refunded() {
        let loaded = loaded();
        let budget = CpuBudget::new(16 * 1024 * 1024);
        let capture = capture(&loaded, &budget);
        let compact = capture.freeze(&budget).unwrap();
        let extended = capture
            .freeze_with_abi(&budget, TraceAbi::Extended8)
            .unwrap();
        let before = budget.stats().unwrap().used;
        for (snapshot, other) in [(&compact, &extended), (&extended, &compact)] {
            for (key, value) in [
                ("profile", json!(other.renderer_profile)),
                ("trace_shader_sha256", json!(other.trace_shader_sha256)),
                ("profile", json!("unknown-extended8-v2")),
                (
                    "profile",
                    json!(format!("{}-suffix", snapshot.renderer_profile)),
                ),
            ] {
                let mut bad = snapshot.to_value().unwrap();
                bad["renderer"][key] = value;
                assert!(
                    RenderJobSnapshot::decode(&serde_json::to_vec(&bad).unwrap(), &budget, &|| {
                        false
                    })
                    .is_err(),
                    "{key} must not silently select another ABI"
                );
                assert_eq!(budget.stats().unwrap().used, before);
            }
        }
        drop(extended);
        drop(compact);
        drop(capture);
        assert_eq!(budget.stats().unwrap().used, 0);
    }
    #[test]
    fn foreign_missing_duplicate_and_unbounded_snapshot_inputs_refund_without_replacement() {
        let loaded = loaded();
        let budget = CpuBudget::new(16 * 1024 * 1024);
        let capture = capture(&loaded, &budget);
        let snapshot = capture.freeze(&budget).unwrap();
        let valid = snapshot.to_value().unwrap();
        let before = budget.stats().unwrap().used;
        for (key, value) in [
            ("schema_id", json!("cell.scene")),
            ("schema_version", json!(2)),
            ("extra", json!(true)),
        ] {
            let mut bad = valid.clone();
            bad[key] = value;
            assert!(
                RenderJobSnapshot::decode(&serde_json::to_vec(&bad).unwrap(), &budget, &|| false)
                    .is_err()
            );
            assert_eq!(budget.stats().unwrap().used, before);
        }
        for key in ["schema_id", "schema_version"] {
            let mut bad = valid.clone();
            bad.as_object_mut().unwrap().remove(key);
            assert!(
                RenderJobSnapshot::decode(&serde_json::to_vec(&bad).unwrap(), &budget, &|| false)
                    .is_err()
            );
        }
        let bytes = serde_json::to_string(&valid).unwrap();
        for (key, old_profile) in [
            (
                "profile",
                "cell-pathtrace-ior-specular-f90-material30-unified-ms-horizon95-scalar-diffuse-node-loss-u24-smooth-thin-flat-depth-verified-compact4-v6",
            ),
            (
                "profile",
                "cell-pathtrace-ior-specular-f90-material30-unified-ms-horizon95-scalar-diffuse-node-loss-u24-smooth-thin-flat-depth-verified-extended8-v6",
            ),
            (
                "profile",
                "cell-pathtrace-ior-specular-f90-material30-unified-ms-horizon95-scalar-diffuse-node-loss-u24-ray-interval-compact4-v5",
            ),
            (
                "profile",
                "cell-pathtrace-ior-specular-f90-material30-unified-ms-horizon95-scalar-diffuse-node-loss-u24-ray-interval-extended8-v5",
            ),
            (
                "profile",
                "cell-pathtrace-ior-specular-f90-material30-unified-ms-horizon95-scalar-diffuse-node-loss-u24-compact4-v4",
            ),
            (
                "profile",
                "cell-pathtrace-ior-specular-f90-material30-unified-ms-horizon95-scalar-diffuse-node-loss-u24-extended8-v4",
            ),
            (
                "profile",
                "cell-pathtrace-ior-specular-f90-material30-unified-ms-scalar-diffuse-node-loss-u24-compact4-v3",
            ),
            (
                "profile",
                "cell-pathtrace-ior-specular-f90-material30-unified-ms-scalar-diffuse-node-loss-u24-extended8-v3",
            ),
            (
                "prepared_input_profile",
                "cell-pathtrace-material32-ior-specular-f90-unified-ms-scalar-diffuse-node-loss-u24-mips-source-alpha-sah16-input-v2",
            ),
            (
                "profile",
                "cell-pathtrace-ior-specular-f90-material30-unified-ms-scalar-diffuse-u24-compact4-v3",
            ),
            (
                "profile",
                "cell-pathtrace-ior-specular-f90-material30-unified-ms-scalar-diffuse-u24-extended8-v3",
            ),
            (
                "prepared_input_profile",
                "cell-pathtrace-material32-ior-specular-f90-unified-ms-scalar-diffuse-u24-mips-source-alpha-sah16-input-v2",
            ),
            (
                "profile",
                "cell-pathtrace-ggx-ms-smooth-schlick-power-source-alpha-sah16-fixed-sampling-display-normal-mask-filter-v1-primary-mips-float-guides-compact4-v2",
            ),
            (
                "profile",
                "cell-pathtrace-ggx-ms-smooth-schlick-power-source-alpha-sah16-fixed-sampling-display-normal-mask-filter-v1-primary-mips-float-guides-extended8-v2",
            ),
            (
                "prepared_input_profile",
                "cell-pathtrace-compact4-mips-normal-certificate-source-alpha-sah16-energy-power-input-v1",
            ),
            (
                "profile",
                "cell-pathtrace-ggx-ms-smooth-schlick-power-source-alpha-sah16-fixed-sampling-display-normal-mask-filter-v1-primary-mips-float-guides-compact4-v1",
            ),
            (
                "profile",
                "cell-pathtrace-ggx-ms-smooth-schlick-power-source-alpha-fixed-sampling-display-normal-mask-filter-v1-primary-mips-float-guides-compact4-v1",
            ),
            (
                "prepared_input_profile",
                "cell-pathtrace-compact4-mips-normal-certificate-source-alpha-energy-power-input-v1",
            ),
            (
                "profile",
                "cell-pathtrace-ggx-ms-smooth-schlick-power-fixed-sampling-display-normal-mask-filter-v1-primary-mips-float-guides-compact4-v1",
            ),
            (
                "prepared_input_profile",
                "cell-pathtrace-compact4-mips-normal-certificate-stable-alpha-energy-power-input-v1",
            ),
        ] {
            let mut bad = valid.clone();
            bad["renderer"][key] = json!(old_profile);
            assert!(
                RenderJobSnapshot::decode(&serde_json::to_vec(&bad).unwrap(), &budget, &|| false)
                    .is_err()
            );
            assert_eq!(budget.stats().unwrap().used, before);
        }
        let duplicate = bytes.replacen(
            "\"schema_version\":1",
            "\"schema_version\":0,\"schema_version\":1",
            1,
        );
        assert_ne!(duplicate, bytes);
        assert!(RenderJobSnapshot::decode(duplicate.as_bytes(), &budget, &|| false).is_err());
        let nested = bytes.replacen("\"seed\":31", "\"seed\":1,\"seed\":31", 1);
        assert_ne!(nested, bytes);
        assert!(RenderJobSnapshot::decode(nested.as_bytes(), &budget, &|| false).is_err());
        let mut bad = valid.clone();
        bad["parameters"]["camera"]
            .as_object_mut()
            .unwrap()
            .remove("far");
        assert!(
            RenderJobSnapshot::decode(&serde_json::to_vec(&bad).unwrap(), &budget, &|| false)
                .is_err()
        );
        let mut bad = valid.clone();
        bad["renderer"]["trace_shader_sha256"] = json!("0".repeat(64));
        assert!(
            RenderJobSnapshot::decode(&serde_json::to_vec(&bad).unwrap(), &budget, &|| false)
                .is_err()
        );
        assert!(
            RenderJobSnapshot::decode(&vec![b' '; MAX_SNAPSHOT_BYTES + 1], &budget, &|| false)
                .is_err()
        );
        assert!(RenderJobSnapshot::decode(bytes.as_bytes(), &budget, &|| true).is_err());
        assert_eq!(budget.stats().unwrap().used, before);
        let poor = CpuBudget::new(1);
        assert!(snapshot.encode(&poor).is_err());
        assert_eq!(poor.stats().unwrap().used, 0);
    }
    #[test]
    fn receiver_and_dome_settings_follow_the_frozen_camera_frame() {
        let loaded = loaded();
        let budget = CpuBudget::new(16 * 1024 * 1024);
        let mut snapshot = capture(&loaded, &budget).freeze(&budget).unwrap();
        snapshot.parameters.stage = RecipeStage::None;
        snapshot.parameters.trace.background = RecipeBackground::Transparent;
        snapshot.parameters.trace.shadow_catcher = Some(ShadowCatcher { ground_height: 2. });
        snapshot.parameters.trace.grounded_background = Some(GroundedBackground {
            ground_height: 2.,
            ..Default::default()
        });
        let old_origin = snapshot.parameters.camera.origin;
        let new_origin = [
            old_origin[0] + 10.,
            old_origin[1] + 30.,
            old_origin[2] - 20.,
        ];
        let settings = trace_settings_at(&snapshot.parameters, new_origin).unwrap();
        assert_eq!(settings.shadow_catcher.unwrap().ground_height, -28.);
        assert_eq!(settings.grounded_background.unwrap().ground_height, -28.);
        assert_eq!(settings.grounded_background.unwrap().center, [-10., 20.]);
    }
    #[test]
    fn origin_frame_is_exact_and_replay_never_refits_a_custom_camera() {
        let loaded = loaded();
        let budget = CpuBudget::new(16 * 1024 * 1024);
        let capture = capture(&loaded, &budget);
        let mut snapshot = capture.freeze(&budget).unwrap();
        snapshot.parameters.camera.origin = [1e15, 0., 0.];
        snapshot.parameters.camera.position = [-0., 2., 4.];
        snapshot.parameters.camera.target = [-0., 1., 0.];
        let original = camera(&snapshot.parameters, [1e15, 0., 0.]).unwrap();
        assert_eq!(original.position[0].to_bits(), (-0f32).to_bits());
        let shifted = camera(&snapshot.parameters, [1e15 + 1., 0., 0.]).unwrap();
        assert_eq!(shifted.position[0], -1.);
        assert_eq!(shifted.target[0], -1.);
        let encoded = snapshot.encode(&budget).unwrap();
        let parsed = RenderJobSnapshot::decode(&encoded, &budget, &|| false).unwrap();
        assert_eq!(
            parsed.parameters.camera.origin.map(f64::to_bits),
            snapshot.parameters.camera.origin.map(f64::to_bits)
        );
        snapshot.base_prepared_input_sha256 = "0".repeat(64);
        assert!(snapshot.verify_loaded(&loaded).is_err());
    }
    #[test]
    fn new_file_publication_reopens_and_does_not_overwrite_source_or_existing_snapshot() {
        let loaded = loaded();
        let budget = CpuBudget::new(16 * 1024 * 1024);
        let capture = capture(&loaded, &budget);
        let snapshot = capture.freeze(&budget).unwrap();
        let directory = std::env::temp_dir().join(format!(
            "cell-snapshot-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("recipe.json");
        write_snapshot_new(&path, &snapshot, &budget).unwrap();
        let original = std::fs::read(&path).unwrap();
        assert!(write_snapshot_new(&path, &snapshot, &budget).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let parsed = read_snapshot(&path, &budget, &|| false).unwrap();
        assert_eq!(*parsed, *snapshot);
        let source = directory.join("model.glb");
        std::fs::write(&source, b"source-bytes").unwrap();
        assert!(write_snapshot_new(&source, &snapshot, &budget).is_err());
        assert_eq!(std::fs::read(&source).unwrap(), b"source-bytes");
        verify_file(
            &source,
            12,
            db::BlobId::for_bytes(b"source-bytes"),
            &budget,
            &|| false,
        )
        .unwrap();
        std::fs::write(&source, b"changed-data").unwrap();
        assert!(
            verify_file(
                &source,
                12,
                db::BlobId::for_bytes(b"source-bytes"),
                &budget,
                &|| false
            )
            .is_err()
        );
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 2);
        std::fs::remove_dir_all(directory).unwrap();
    }
}
