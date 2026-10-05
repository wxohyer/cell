//! Optional portable software path tracing. Hosts own source reads, submission and polling.
mod camera;
pub use camera::{CameraClipAdjustment, CameraSnapshot};
#[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
pub mod denoise_oidn;
pub mod input;
pub mod job;
pub mod prepare;
pub mod tracer;

/// Production shader text, also used by backend validation.
pub fn shader_sources() -> [(&'static str, &'static str); 2] {
    [
        (
            "render.pathtrace.integrator",
            include_str!("shaders/trace.wgsl"),
        ),
        (
            "render.pathtrace.resolve",
            include_str!("shaders/resolve.wgsl"),
        ),
    ]
}

/// Baseline ABI is implemented today; eight slots are reserved for later guide/accel layouts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
            && limits.max_compute_invocations_per_workgroup >= 64
            && limits.max_compute_workgroup_size_x >= 64;
        Self { supported, active_abi: TraceAbi::Compact4,
            extended_slots_reserved: limits.max_storage_buffers_per_shader_stage >= 8,
            reason: (!supported).then(|| "The startup device does not provide the four-buffer compute profile; use raster or restart with tracing enabled".into()) }
    }
}
pub fn gpu_requirements(required: bool) -> crate::core::device_profile::GpuRequirements {
    crate::core::device_profile::GpuRequirements {
        required_compute_storage_buffers: if required { 4 } else { 0 },
        preferred_compute_storage_buffers: 8,
    }
}
