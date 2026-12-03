//! Optional portable software path tracing. Hosts own source reads, submission and polling.
mod anisotropy_energy;
mod bsdf_coat_fresnel_energy_data;
mod bsdf_correlated_energy_data;
mod bsdf_energy_data;
mod bsdf_layer_diffuse_energy_data;
mod camera;
mod controlled_rough;
mod rough_lambert;
mod rough_pbr;
mod solid;
pub use camera::{CameraClipAdjustment, CameraSnapshot};
#[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
pub mod denoise_oidn;
pub mod environment_texture;
pub mod input;
pub mod input_layout;
pub mod interactive_scene;
pub mod job;
pub mod job_work;
mod managed_plan;
pub use managed_plan::{
    RendererManagedExclusion, RendererManagedInlineLayouts, RendererManagedKnownSubset,
    RendererManagedMissingBound, RendererManagedMissingBounds, RendererManagedPlan,
    StaticRecipeProfileEvidence,
};
pub mod material_input;
pub mod model_bridge;
pub mod model_stage;
pub mod normal_filter;
mod pipelines;
pub use pipelines::{TracePipelinePoolStats, TracePipelinePreparation};
pub mod prepare;
pub mod recipe_input;
pub mod recipe_lighting;
pub mod recipe_plan;
pub mod tracer;
pub use tracer::{TraceDiagnosticSummary, validate_scene_settings};

pub(super) const INTEGRATOR_SOURCE: &str = concat!(
    include_str!("../three_d/grounded_background.wgsl"),
    include_str!("shaders/normal_filter.wgsl"),
    include_str!("shaders/types.wgsl"),
    include_str!("shaders/bindings_compact4.wgsl"),
    include_str!("shaders/trace.wgsl"),
    include_str!("shaders/sampling.wgsl"),
    include_str!("shaders/bsdf.wgsl"),
    include_str!("../anisotropy.wgsl"),
    include_str!("../sheen/ltc_table.wgsl"),
    include_str!("../sheen/ltc.wgsl"),
    include_str!("shaders/sheen.wgsl"),
    include_str!("shaders/thin_transmission.wgsl"),
    include_str!("shaders/thin_bsdf.wgsl"),
    include_str!("shaders/thin_optical_paths.wgsl"),
    include_str!("shaders/clearcoat_rough_dot.wgsl"),
    include_str!("shaders/clearcoat_rough_pair.wgsl"),
    include_str!("shaders/clearcoat_lambert_rough.wgsl"),
    include_str!("shaders/clearcoat_pbr_rough.wgsl"),
    include_str!("shaders/solid_precision.wgsl"),
    include_str!("shaders/solid_bsdf.wgsl"),
    include_str!("shaders/clearcoat_smooth.wgsl"),
    include_str!("shaders/subsurface.wgsl"),
    include_str!("shaders/solid_integrate.wgsl"),
    include_str!("shaders/clearcoat_integrate.wgsl")
);

/// Reuse the canonical integrator while substituting only the interactive
/// geometry ABI. Static shader sources, pipeline keys and recipe bytes stay exact.
pub(super) fn interactive_integrator_source() -> &'static str {
    static SOURCE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SOURCE.get_or_init(|| {
        let compact = include_str!("shaders/bindings_compact4.wgsl");
        let (head, mut tail) = INTEGRATOR_SOURCE
            .split_once(compact)
            .expect("Compact4 integrator binds its canonical records");
        let record_loaders = &compact[compact
            .find("fn load_instance")
            .expect("compact record loaders")..];
        let mut shader = String::with_capacity(INTEGRATOR_SOURCE.len());
        shader.push_str(head);
        shader.push_str(include_str!("shaders/bindings_interactive_geometry.wgsl"));
        shader.push_str(record_loaders);
        while let Some((head, lookup)) = tail.split_once("triangles[") {
            shader.push_str(head);
            shader.push_str("load_triangle(");
            let mut depth = 1;
            let end = lookup
                .bytes()
                .position(|ch| {
                    match ch {
                        b'[' => depth += 1,
                        b']' => depth -= 1,
                        _ => {}
                    }
                    depth == 0
                })
                .expect("canonical triangle lookup has a closed index expression");
            shader.push_str(&lookup[..end]);
            shader.push(')');
            tail = &lookup[end + 1..];
        }
        shader.push_str(tail);
        shader
    })
}

pub(super) const EXTENDED_INTEGRATOR_SOURCE: &str = concat!(
    include_str!("../three_d/grounded_background.wgsl"),
    include_str!("shaders/normal_filter.wgsl"),
    include_str!("shaders/types.wgsl"),
    include_str!("shaders/bindings_extended8.wgsl"),
    include_str!("shaders/trace.wgsl"),
    include_str!("shaders/sampling.wgsl"),
    include_str!("shaders/bsdf.wgsl"),
    include_str!("../anisotropy.wgsl"),
    include_str!("../sheen/ltc_table.wgsl"),
    include_str!("../sheen/ltc.wgsl"),
    include_str!("shaders/sheen.wgsl"),
    include_str!("shaders/thin_transmission.wgsl"),
    include_str!("shaders/thin_bsdf.wgsl"),
    include_str!("shaders/thin_optical_paths.wgsl"),
    include_str!("shaders/clearcoat_rough_dot.wgsl"),
    include_str!("shaders/clearcoat_rough_pair.wgsl"),
    include_str!("shaders/clearcoat_lambert_rough.wgsl"),
    include_str!("shaders/clearcoat_pbr_rough.wgsl"),
    include_str!("shaders/solid_precision.wgsl"),
    include_str!("shaders/solid_bsdf.wgsl"),
    include_str!("shaders/clearcoat_smooth.wgsl"),
    include_str!("shaders/subsurface.wgsl"),
    include_str!("shaders/solid_integrate.wgsl"),
    include_str!("shaders/clearcoat_integrate.wgsl")
);

pub(super) const CONTROLLED_R1_COMPACT_SOURCE: &str = concat!(
    include_str!("../three_d/grounded_background.wgsl"),
    include_str!("shaders/normal_filter.wgsl"),
    include_str!("shaders/types.wgsl"),
    include_str!("shaders/bindings_compact4.wgsl"),
    include_str!("shaders/trace.wgsl"),
    include_str!("shaders/sampling.wgsl"),
    include_str!("shaders/bsdf.wgsl"),
    include_str!("../anisotropy.wgsl"),
    include_str!("../sheen/ltc_table.wgsl"),
    include_str!("../sheen/ltc.wgsl"),
    include_str!("shaders/sheen.wgsl"),
    include_str!("shaders/thin_transmission.wgsl"),
    include_str!("shaders/thin_bsdf.wgsl"),
    include_str!("shaders/thin_optical_paths.wgsl"),
    include_str!("shaders/clearcoat_rough_dot.wgsl"),
    include_str!("shaders/clearcoat_rough_pair.wgsl"),
    include_str!("shaders/clearcoat_lambert_rough.wgsl"),
    include_str!("shaders/clearcoat_pbr_rough.wgsl"),
    include_str!("shaders/solid_precision.wgsl"),
    include_str!("shaders/solid_bsdf.wgsl"),
    include_str!("shaders/clearcoat_smooth.wgsl"),
    include_str!("shaders/subsurface.wgsl"),
    include_str!("shaders/solid_integrate.wgsl"),
    include_str!("shaders/clearcoat_integrate.wgsl"),
    include_str!("shaders/clearcoat_controlled_r1.wgsl")
);
pub(super) const CONTROLLED_R1_EXTENDED_SOURCE: &str = concat!(
    include_str!("../three_d/grounded_background.wgsl"),
    include_str!("shaders/normal_filter.wgsl"),
    include_str!("shaders/types.wgsl"),
    include_str!("shaders/bindings_extended8.wgsl"),
    include_str!("shaders/trace.wgsl"),
    include_str!("shaders/sampling.wgsl"),
    include_str!("shaders/bsdf.wgsl"),
    include_str!("../anisotropy.wgsl"),
    include_str!("../sheen/ltc_table.wgsl"),
    include_str!("../sheen/ltc.wgsl"),
    include_str!("shaders/sheen.wgsl"),
    include_str!("shaders/thin_transmission.wgsl"),
    include_str!("shaders/thin_bsdf.wgsl"),
    include_str!("shaders/thin_optical_paths.wgsl"),
    include_str!("shaders/clearcoat_rough_dot.wgsl"),
    include_str!("shaders/clearcoat_rough_pair.wgsl"),
    include_str!("shaders/clearcoat_lambert_rough.wgsl"),
    include_str!("shaders/clearcoat_pbr_rough.wgsl"),
    include_str!("shaders/solid_precision.wgsl"),
    include_str!("shaders/solid_bsdf.wgsl"),
    include_str!("shaders/clearcoat_smooth.wgsl"),
    include_str!("shaders/subsurface.wgsl"),
    include_str!("shaders/solid_integrate.wgsl"),
    include_str!("shaders/clearcoat_integrate.wgsl"),
    include_str!("shaders/clearcoat_controlled_r1.wgsl")
);

pub(super) const PRESENTATION_PACK_SOURCE: &str = concat!(
    include_str!("shaders/presentation.wgsl"),
    include_str!("shaders/presentation_pack.wgsl")
);
pub(super) const VALIDATION_SOURCE: &str = include_str!("shaders/validation.wgsl");
pub(super) const RESOLVE_SOURCE: &str = concat!(
    include_str!("../shaders/display.wgsl"),
    include_str!("shaders/presentation.wgsl"),
    include_str!("shaders/resolve.wgsl")
);

/// Production shader text, also used by backend validation.
pub fn shader_sources() -> [(&'static str, &'static str); 2] {
    shader_sources_for_abi(TraceAbi::Compact4)
}
pub fn shader_sources_for_abi(abi: TraceAbi) -> [(&'static str, &'static str); 2] {
    let integrator = match abi {
        TraceAbi::Compact4 => INTEGRATOR_SOURCE,
        TraceAbi::Extended8 => EXTENDED_INTEGRATOR_SOURCE,
    };
    [
        ("render.pathtrace.integrator", integrator),
        ("render.pathtrace.resolve", RESOLVE_SOURCE),
    ]
}

/// The default remains Compact4; Extended8 is an explicit device-qualified request.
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
