//! 3D 静态场景视图门面：定义相机、限额、统计与 StaticSceneView 状态，并拆分视图目标、编码入口、核心编码与管线子模块。

#[path = "transmission.rs"]
pub(super) mod transmission;
#[path = "view_graph.rs"]
mod view_graph;
use super::preview_lighting::LightSlice;
use crate::core::resource_budget::{
    ConsumerId, FramePins, PhysicalKey, Reservation, ResourceBudgetError, ResourceClass,
    ResourceInfo, ResourceLease,
};
use std::sync::atomic::{AtomicU64, Ordering};
use view_graph::{Features, Stage, ViewGraph};

pub(super) struct Charged<T> {
    value: T,
    lease: ResourceLease,
}
impl<T> std::ops::Deref for Charged<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}
fn view_key() -> PhysicalKey {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let mut digest = [0; 32];
    digest[..8].copy_from_slice(&NEXT.fetch_add(1, Ordering::Relaxed).to_le_bytes());
    let mut representation = [0; 32];
    representation[..19].copy_from_slice(b"cell.view.target.v1");
    PhysicalKey {
        digest,
        representation,
    }
}
fn charged<T>(
    value: T,
    mut reservation: Reservation,
) -> Result<Arc<Charged<T>>, StaticRenderError> {
    match reservation.try_commit() {
        Ok(lease) => Ok(Arc::new(Charged { value, lease })),
        Err(error) => {
            drop(value);
            drop(reservation);
            Err(error.into())
        }
    }
}
use super::lighting::{CAMERA_BYTES, Instance, camera_uniform};
use super::scene::{SkinVertex, Vertex};
use super::*;
use cell_3d::projection::GeometrySourceKey;
use std::{collections::BTreeMap, sync::Arc};
use wgpu::util::DeviceExt;

/// Column-major right-handed view/projection with WebGPU NDC depth 0..1. World positions are
/// made relative to `origin` in f64 before conversion. `forward` supplies transparent sort depth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StaticCamera {
    pub view_projection: [[f32; 4]; 4],
    pub origin: [f64; 3],
    pub forward: [f64; 3],
}
impl StaticCamera {
    fn validate(self) -> Result<(), StaticRenderError> {
        let len2: f64 = self.forward.iter().map(|v| v * v).sum();
        if !self.view_projection.iter().flatten().all(|v| v.is_finite())
            || !self.origin.iter().all(|v| v.is_finite())
            || !len2.is_finite()
            || (len2 - 1.).abs() > 1e-6
        {
            return Err(StaticRenderError::NonFinite);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct StaticViewLimits {
    pub max_instance_bytes: u64,
    pub max_depth_bytes: u64,
    pub max_hdr_bytes: u64,
    pub max_dimension: u32,
}
impl StaticViewLimits {
    /// Bounded square preview capacity for the complete view target set: main HDR/depth,
    /// selection mask/filter, opaque transmission mip chain, both transmission depths and
    /// the optional sampled opaque-depth snapshot.
    /// This only sets per-view caps. Actual allocations still require the device/consumer
    /// ledger reservations, including old targets retained by an unfinished GPU submission.
    pub fn for_preview(
        max_dimension: u32,
        max_instance_bytes: u64,
    ) -> Result<Self, StaticRenderError> {
        if max_dimension == 0 {
            return Err(StaticRenderError::Budget("preview dimension"));
        }
        let overflow = || StaticRenderError::Budget("preview target arithmetic");
        let pixels = u64::from(max_dimension)
            .checked_mul(u64::from(max_dimension))
            .ok_or_else(overflow)?;
        let mut mip_pixels = 0_u64;
        let mut edge = max_dimension;
        while edge != 0 {
            let level = u64::from(edge)
                .checked_mul(u64::from(edge))
                .ok_or_else(overflow)?;
            mip_pixels = mip_pixels.checked_add(level).ok_or_else(overflow)?;
            edge /= 2;
        }
        // Match encode admission: its HDR/postprocess cap also covers transmission's depth
        // bundle. The separate depth cap bounds all four depth images independently.
        let max_hdr_bytes = pixels
            .checked_mul(24)
            .and_then(|base| {
                mip_pixels
                    .checked_mul(8)
                    .and_then(|mips| base.checked_add(mips))
            })
            .ok_or_else(overflow)?;
        let max_depth_bytes = pixels.checked_mul(16).ok_or_else(overflow)?;
        Ok(Self {
            max_instance_bytes,
            max_depth_bytes,
            max_hdr_bytes,
            max_dimension,
        })
    }
}
impl Default for StaticViewLimits {
    fn default() -> Self {
        Self {
            max_instance_bytes: 16 * 1024 * 1024,
            max_depth_bytes: 128 * 1024 * 1024,
            max_hdr_bytes: 256 * 1024 * 1024,
            max_dimension: 8192,
        }
    }
}
/// Encoded work, not a submission, presentation or GPU timing receipt. Color target is owned/charged by its registry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StaticViewStats {
    pub target_size: (u32, u32),
    /// Policy selected for encoding. None for callers using only low-level switches.
    pub quality: Option<cell_3d::display::QualityProfile>,
    pub filters: RasterFilters,
    /// Environment bound for this lit view, not proof of nonzero incident radiance.
    pub studio_ibl: bool,
    pub instances: usize,
    pub draw_calls: usize,
    pub triangles: u64,
    /// Includes the per-page transform palettes for batched model previews.
    pub instance_bytes: u64,
    /// Extra geometry resident in this view, separate from shared scene resources.
    pub rigid_geometry_bytes: u64,
    /// First upload of newly packed geometry. Pose-only changes reuse it.
    pub rigid_upload_bytes: u64,
    /// Cached and newly recorded color-pass bundles in this encode.
    pub rigid_bundle_hits: usize,
    pub rigid_bundle_builds: usize,
    pub depth_bytes: u64,
    pub reused_frame_upload: bool,
    pub instance_upload_bytes: u64,
    pub camera_upload_bytes: u64,
    pub environment_draw_calls: usize,
    pub environment_upload_bytes: u64,
    pub gizmo_draw_calls: usize,
    pub gizmo_triangles: u64,
    pub gizmo_bytes: u64,
    pub gizmo_upload_bytes: u64,
    pub hdr_bytes: u64,
    /// Display-linear intermediate (High only); zero on the single-pass path.
    pub aa_bytes: u64,
    /// Extra view allocations, including the small optical uniforms.
    pub bloom_bytes: u64,
    pub heat_bytes: u64,
    pub bloom_budget_limited: bool,
    pub heat_budget_limited: bool,
    /// Includes both full-screen draws when tonemapping precedes edge AA.
    pub display_draw_calls: usize,
    /// Color mip chain plus frozen opaque and per-draw exit depth targets.
    pub transmission_bytes: u64,
    /// Backface plus frontface submissions; frontfaces are also included in draw_calls.
    pub transmission_draw_calls: usize,
    /// Fullscreen downsample submissions, excluding the two texture copies.
    pub transmission_mip_draw_calls: usize,
    pub highlight_draw_calls: usize,
    pub highlight_bytes: u64,
    /// Combined shadow maps, volume density atlas and their uniforms.
    pub shadow_bytes: u64,
    /// Ordinary point and spot lamps that participate in smoke scattering.
    pub volume_scene_lights: u32,
    pub volume_scene_lights_dropped: u32,
    pub volume_scene_shadow_lights: u32,
    /// Fire lights with geometry or smoke shadows, excluding authored lights.
    pub point_shadow_lights: u32,
    /// Depth resolution per face, zero for smoke-only shadows.
    pub point_shadow_resolution: u32,
    /// Independent smoke grids admitted for direct fire-light attenuation.
    pub smoke_shadow_volumes: u32,
    pub shadow_draw_calls: usize,
    pub shadow_upload_bytes: u64,
    pub constant_bytes: u64,
    /// Includes camera/instance/environment/gizmo and selection-filter staging, excludes shadow.
    pub dynamic_upload_bytes: u64,
}

/// Borrowed destination and camera inputs for one scene encoding.
pub struct StaticSceneFrame<'a> {
    pub target: &'a crate::ui::external_image::ExternalImageTarget,
    pub camera: StaticCamera,
    pub clear: [f64; 4],
}

type DepthTarget = (wgpu::Texture, wgpu::TextureView, (u32, u32));
type HdrTarget = (
    wgpu::Texture,
    wgpu::TextureView,
    wgpu::BindGroup,
    (u32, u32),
);

/// Substitute the appearance of a single model while preserving its transforms and skin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeshPreviewShading {
    Wireframe,
    Clay,
}

pub struct StaticSceneView {
    pub(crate) fluid: Option<crate::fluid_scene::PreparedFluid>,
    device: Arc<wgpu::Device>,
    owner: ConsumerId,
    limits: StaticViewLimits,
    pub(super) uniform: Arc<Charged<wgpu::Buffer>>,
    pub(super) bind_group: wgpu::BindGroup,
    environment_uniform: Arc<Charged<wgpu::Buffer>>,
    environment_binding: wgpu::BindGroup,
    instances: Option<Arc<Charged<wgpu::Buffer>>>,
    instance_capacity: u64,
    rigid_pages: Vec<rigid::Page>,
    uploads: Vec<upload::Slot>,
    gizmo_vertices: Option<Arc<Charged<wgpu::Buffer>>>,
    gizmo_capacity: u64,
    depth: Option<Arc<Charged<DepthTarget>>>,
    overlay_depth: Option<Arc<Charged<DepthTarget>>>,
    hdr: Option<Arc<Charged<HdrTarget>>>,
    aa_target: Option<Arc<Charged<HdrTarget>>>,
    bloom_enabled: bool,
    optics: FireOptics,
    pub(crate) heat_sources: Vec<cell_fire::library::scene_volume_renderer::HeatSource>,
    heat_target: Option<Arc<Charged<optics::Heat>>>,
    bloom_target: Option<Arc<Charged<optics::Bloom>>>,
    timing_pool: Vec<timing::TimingBuffers>,
    transmission: Option<Arc<Charged<transmission::Targets>>>,
    outline: Option<Arc<Charged<super::outline::OutlineTargets>>>,
    graph: Option<ViewGraph>,
    imported_target: Option<ResourceLease>,
    pub(super) pending_frame_leases: Vec<ResourceLease>,
    pub(super) frame_unpinned: bool,
    pub(super) shadow_settings: Option<DirectionalShadowSettings>,
    pub(super) volume_receivers: Vec<super::lighting_scattering::VolumeReceiver>,
    pub(super) smoke_volumes: Vec<super::shadow::SmokeVolume>,
    shadow_status: DirectionalShadowStatus,
    pub(super) shadow: Option<Arc<Charged<super::shadow::ShadowTargets>>>,
    shading: ShadingSettings,
    mesh_preview_shading: Option<(ResourceVersion, MeshPreviewShading)>,
    viewport_palette: Option<ViewportPalette>,
    preview_display: super::PreviewDisplay,
    studio_backdrop_intensity: Option<f32>,
    quality: Option<cell_3d::display::QualityProfile>,
    edge_antialiasing_override: Option<bool>,
    pub(super) scene_lights_enabled: bool,
    // Per-encoder additive light batches. They hold no projected entity identities.
    pub(crate) gpu_light_batches: Vec<GpuLightBatch>,
    transient_lights: Option<Vec<cell_3d::projection::ProjectedLight>>,
    preview_lights: Option<PreparedPreviewLights>,
    pub(super) studio: Option<StudioEnvironment>,
    pub(super) environment_image: Option<super::environment_image::EnvironmentImageBinding>,
    preview_light_intensity: f32,
    stats: StaticViewStats,
}

mod optics;
pub use optics::FireOptics;
mod encode_entry;
mod encode_internal;
mod pipelines;
mod rigid;
mod scene_view;
mod timing;
mod upload;

use pipelines::{CLAY_PIPELINE_BIT, WIREFRAME_PIPELINE_BIT, pipeline_index};
pub(super) use pipelines::{MASK_PIPELINE_BIT, pipeline_for, tonemap_pipeline};
use scene_view::{Batch, BatchKey};
