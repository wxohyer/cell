//! Unified WebGPU progressive path tracer with SAH BVH, Skyline texture atlas,
//! Spatial Power LightTree, 2D HDR environment CDF, GPU Turquin multiscattering LUT,
//! and real-time non-destructive display resolve.
pub mod atlas;
pub mod bvh;
mod camera;
pub use camera::{CameraClipAdjustment, CameraSnapshot};
#[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
pub mod denoise_oidn;
pub mod environment_texture;
pub mod input;
pub mod input_layout;
pub mod interactive_scene;
pub mod job;
pub mod job_work;
pub mod light_tree;
pub(crate) mod lut;
pub mod material_input;
pub mod model_bridge;
pub mod model_stage;
mod pipelines;
pub use pipelines::{
    TracePipelinePoolStats, TracePipelinePreparation, TraceTransportSpecialization,
};
pub mod prepare;
pub mod recipe_input;
pub mod recipe_lighting;
pub mod tracer;
pub use tracer::{GpuDenoiseMode, TraceDiagnosticSummary, validate_scene_settings};

pub(super) const INTEGRATOR_SOURCE: &str = concat!(
    include_str!("shaders/sample_state.wgsl"),
    include_str!("../three_d/grounded_background.wgsl"),
    "\n",
    include_str!("shaders/structs.wgsl"),
    "\n",
    include_str!("shaders/rng.wgsl"),
    "\n",
    include_str!("shaders/atlas.wgsl"),
    "\n",
    include_str!("shaders/bvh.wgsl"),
    "\n",
    include_str!("shaders/bsdf.wgsl"),
    "\n",
    include_str!("shaders/medium.wgsl"),
    "\n",
    include_str!("shaders/lights.wgsl"),
    "\n",
    include_str!("shaders/megakernel.wgsl"),
);

pub(super) const UTILITY_SOURCE: &str = concat!(
    include_str!("shaders/sample_state.wgsl"),
    include_str!("shaders/tally.wgsl"),
);
pub(super) const TURQUIN_LUT_SOURCE: &str = include_str!("shaders/turquin_lut.wgsl");
pub(super) const DENOISE_SOURCE: &str = concat!(
    include_str!("shaders/sample_state.wgsl"),
    include_str!("shaders/denoise_atrous.wgsl"),
);
pub(super) const RESOLVE_SOURCE: &str = concat!(
    include_str!("../shaders/display.wgsl"),
    "\n",
    include_str!("shaders/resolve.wgsl"),
);

/// Production WGSL shader sources validated on Native and Browser WebGPU backends.
pub fn shader_sources() -> [(&'static str, &'static str); 5] {
    [
        ("render.pathtrace.integrator", INTEGRATOR_SOURCE),
        ("render.pathtrace.utility", UTILITY_SOURCE),
        ("render.pathtrace.turquin_lut", TURQUIN_LUT_SOURCE),
        ("render.pathtrace.denoise_atrous", DENOISE_SOURCE),
        ("render.pathtrace.resolve", RESOLVE_SOURCE),
    ]
}

pub fn shader_sources_for_abi(_abi: TraceAbi) -> [(&'static str, &'static str); 2] {
    [
        ("render.pathtrace.integrator", INTEGRATOR_SOURCE),
        ("render.pathtrace.resolve", RESOLVE_SOURCE),
    ]
}

/// GPU storage-buffer ABI profile. Both `Compact4` and `Extended8` share the unified
/// 3-storage-buffer megakernel layout, fitting within WebGPU's strictest 4-buffer stage limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TraceAbi {
    Compact4,
    Extended8,
}

#[derive(Clone, Debug)]
pub struct TraceCapabilities {
    pub supported: bool,
    pub active_abi: TraceAbi,
    pub extended_slots_reserved: bool,
    pub reason: Option<String>,
}

impl TraceCapabilities {
    pub fn from_device(device: &wgpu::Device) -> Self {
        let limits = device.limits();
        let supported = limits.max_storage_buffers_per_shader_stage >= 4
            && limits.max_storage_textures_per_shader_stage >= 2
            && limits.max_compute_invocations_per_workgroup >= 64
            && limits.max_compute_workgroup_size_x >= 64;
        Self {
            supported,
            active_abi: TraceAbi::Compact4,
            extended_slots_reserved: limits.max_storage_buffers_per_shader_stage >= 8,
            reason: (!supported).then(|| {
                "The startup device does not provide the compute profile required for path tracing"
                    .into()
            }),
        }
    }
}

pub fn gpu_requirements(required: bool) -> crate::core::device_profile::GpuRequirements {
    crate::core::device_profile::GpuRequirements {
        required_compute_storage_buffers: if required { 4 } else { 0 },
        preferred_compute_storage_buffers: 8,
    }
}
