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
/// Submitted counts, not visibility or GPU timings. Color target is owned/charged by its registry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StaticViewStats {
    pub instances: usize,
    pub draw_calls: usize,
    pub triangles: u64,
    pub instance_bytes: u64,
    pub depth_bytes: u64,
    pub instance_upload_bytes: u64,
    pub camera_upload_bytes: u64,
    pub environment_draw_calls: usize,
    pub environment_upload_bytes: u64,
    pub gizmo_draw_calls: usize,
    pub gizmo_triangles: u64,
    pub gizmo_bytes: u64,
    pub gizmo_upload_bytes: u64,
    pub hdr_bytes: u64,
    pub display_draw_calls: usize,
    /// Color mip chain plus frozen opaque and per-draw exit depth targets.
    pub transmission_bytes: u64,
    /// Backface plus frontface submissions; frontfaces are also included in draw_calls.
    pub transmission_draw_calls: usize,
    /// Fullscreen downsample submissions, excluding the two texture copies.
    pub transmission_mip_draw_calls: usize,
    pub highlight_draw_calls: usize,
    pub highlight_bytes: u64,
    pub shadow_bytes: u64,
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
    device: Arc<wgpu::Device>,
    owner: ConsumerId,
    limits: StaticViewLimits,
    pub(super) uniform: Arc<Charged<wgpu::Buffer>>,
    pub(super) bind_group: wgpu::BindGroup,
    environment_uniform: Arc<Charged<wgpu::Buffer>>,
    environment_binding: wgpu::BindGroup,
    instances: Option<Arc<Charged<wgpu::Buffer>>>,
    instance_capacity: u64,
    gizmo_vertices: Option<Arc<Charged<wgpu::Buffer>>>,
    gizmo_capacity: u64,
    depth: Option<Arc<Charged<DepthTarget>>>,
    overlay_depth: Option<Arc<Charged<DepthTarget>>>,
    hdr: Option<Arc<Charged<HdrTarget>>>,
    transmission: Option<Arc<Charged<transmission::Targets>>>,
    outline: Option<Arc<Charged<super::outline::OutlineTargets>>>,
    graph: Option<ViewGraph>,
    imported_target: Option<ResourceLease>,
    pub(super) pending_frame_leases: Vec<ResourceLease>,
    pub(super) frame_unpinned: bool,
    shadow_settings: Option<DirectionalShadowSettings>,
    shadow_status: DirectionalShadowStatus,
    shadow: Option<Arc<Charged<super::shadow::ShadowTargets>>>,
    shading: ShadingSettings,
    mesh_preview_shading: Option<(ResourceVersion, MeshPreviewShading)>,
    preview_display: super::PreviewDisplay,
    edge_antialiasing: bool,
    pub(super) scene_lights_enabled: bool,
    transient_lights: Option<Vec<cell_3d::projection::ProjectedLight>>,
    preview_lights: Option<PreparedPreviewLights>,
    pub(super) studio: Option<StudioEnvironment>,
    pub(super) environment_image: Option<super::environment_image::EnvironmentImageBinding>,
    preview_light_intensity: f32,
    stats: StaticViewStats,
}
impl StaticSceneView {
    pub fn new(renderer: &StaticSceneRenderer, limits: StaticViewLimits) -> Self {
        Self::try_new(renderer, limits).expect("view constant-buffer admission")
    }
    pub fn try_new(
        renderer: &StaticSceneRenderer,
        limits: StaticViewLimits,
    ) -> Result<Self, StaticRenderError> {
        let transaction = renderer.resources.allocation_transaction();
        let camera_reservation = renderer.resources.budget().reserve(
            renderer.consumer(),
            view_key(),
            ResourceInfo {
                class: ResourceClass::Instance,
                bytes: CAMERA_BYTES,
            },
        )?;
        let environment_reservation = renderer.resources.budget().reserve(
            renderer.consumer(),
            view_key(),
            ResourceInfo {
                class: ResourceClass::Instance,
                bytes: super::environment::UNIFORM_BYTES,
            },
        )?;
        let device = Arc::clone(&renderer.device);
        let uniform = charged(
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("render.three_d.view.camera"),
                size: CAMERA_BYTES,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            camera_reservation,
        )?;
        let bind_group =
            renderer
                .builtins
                .black_studio
                .binding(&device, &renderer.view_layout, &uniform);
        let environment_uniform = charged(
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("render.three_d.view.environment"),
                size: super::environment::UNIFORM_BYTES,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            environment_reservation,
        )?;
        let environment_binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.three_d.view.environment-binding"),
            layout: &renderer.environment_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: environment_uniform.as_entire_binding(),
            }],
        });
        drop(transaction);
        Ok(Self {
            device,
            owner: renderer.consumer().id(),
            limits,
            uniform,
            bind_group,
            environment_uniform,
            environment_binding,
            instances: None,
            instance_capacity: 0,
            gizmo_vertices: None,
            gizmo_capacity: 0,
            depth: None,
            overlay_depth: None,
            hdr: None,
            transmission: None,
            outline: None,
            graph: None,
            imported_target: None,
            pending_frame_leases: vec![],
            frame_unpinned: false,
            shadow_settings: None,
            shadow_status: DirectionalShadowStatus::Disabled,
            shadow: None,
            shading: ShadingSettings::default(),
            mesh_preview_shading: None,
            preview_display: Default::default(),
            edge_antialiasing: false,
            scene_lights_enabled: true,
            transient_lights: None,
            preview_lights: None,
            studio: None,
            environment_image: None,
            preview_light_intensity: 1.,
            stats: StaticViewStats::default(),
        })
    }
    /// Smooth high-contrast edges during display mapping, after linear scene overlays.
    pub fn set_edge_antialiasing(&mut self, enabled: bool) {
        self.edge_antialiasing = enabled;
    }

    /// Call after every successful encode, before another encode/release on this view.
    /// Also retains targets retired by resize until the encoder's tracked submission completes.
    pub fn pin_frame(&mut self, pins: &mut FramePins) -> Result<(), ResourceBudgetError> {
        for lease in &self.pending_frame_leases {
            pins.retain_resource(lease)?;
        }
        for lease in [
            Some(&self.uniform.lease),
            Some(&self.environment_uniform.lease),
            self.instances.as_ref().map(|v| &v.lease),
            self.gizmo_vertices.as_ref().map(|v| &v.lease),
            self.hdr.as_ref().map(|v| &v.lease),
            self.transmission.as_ref().map(|v| &v.lease),
            self.depth.as_ref().map(|v| &v.lease),
            self.overlay_depth.as_ref().map(|v| &v.lease),
            self.outline.as_ref().map(|v| &v.lease),
            self.shadow.as_ref().map(|v| &v.lease),
            self.imported_target.as_ref(),
            self.environment_image.as_ref().map(|v| &v.lease),
        ]
        .into_iter()
        .flatten()
        {
            pins.retain_resource(lease)?;
        }
        self.pending_frame_leases.clear();
        self.frame_unpinned = false;
        Ok(())
    }
    /// Current fixed-buffer residency, including before the first encoded frame.
    pub fn constant_buffer_bytes(&self) -> u64 {
        self.uniform.lease.info().bytes + self.environment_uniform.lease.info().bytes
    }
    pub fn owner_consumer(&self) -> ConsumerId {
        self.owner
    }
    pub(super) fn validate_renderer(
        &self,
        renderer: &StaticSceneRenderer,
    ) -> Result<(), StaticRenderError> {
        if !Arc::ptr_eq(&self.device, &renderer.device) {
            return Err(StaticRenderError::WrongDevice);
        }
        if self.owner != renderer.consumer().id() {
            return Err(ResourceBudgetError::WrongDomain.into());
        }
        Ok(())
    }
    pub fn set_directional_shadows(
        &mut self,
        settings: Option<DirectionalShadowSettings>,
    ) -> Result<(), StaticRenderError> {
        if let Some(s) = settings {
            s.validate()?;
        }
        self.shadow_settings = settings;
        Ok(())
    }
    pub fn shadow_status(&self) -> DirectionalShadowStatus {
        self.shadow_status
    }
    pub fn graph_signature(&self) -> Option<crate::graph::GraphSignature> {
        self.graph.as_ref().map(|g| g.compiled.signature)
    }
    pub fn graph_pass_names(&self) -> Vec<&str> {
        self.graph.as_ref().map_or_else(Vec::new, |g| {
            g.compiled.passes.iter().map(|p| p.name.as_str()).collect()
        })
    }
    fn retain_retired_targets(&mut self) {
        if !self.frame_unpinned {
            return;
        }
        for lease in [
            Some(&self.uniform.lease),
            Some(&self.environment_uniform.lease),
            self.instances.as_ref().map(|v| &v.lease),
            self.gizmo_vertices.as_ref().map(|v| &v.lease),
            self.hdr.as_ref().map(|v| &v.lease),
            self.transmission.as_ref().map(|v| &v.lease),
            self.depth.as_ref().map(|v| &v.lease),
            self.overlay_depth.as_ref().map(|v| &v.lease),
            self.outline.as_ref().map(|v| &v.lease),
            self.shadow.as_ref().map(|v| &v.lease),
            self.imported_target.as_ref(),
            self.environment_image.as_ref().map(|v| &v.lease),
        ]
        .into_iter()
        .flatten()
        {
            self.pending_frame_leases.push(lease.clone());
        }
    }
    pub fn stats(&self) -> StaticViewStats {
        self.stats
    }
    pub fn set_shading(&mut self, settings: ShadingSettings) {
        self.shading = settings;
    }
    pub fn set_mesh_preview_shading(
        &mut self,
        shading: Option<(ResourceVersion, MeshPreviewShading)>,
    ) {
        self.mesh_preview_shading = shading;
    }

    pub fn set_preview_display(
        &mut self,
        display: super::PreviewDisplay,
    ) -> Result<(), StaticRenderError> {
        display.validate()?;
        self.preview_display = display;
        Ok(())
    }
    /// One frame's unpublished editor candidate; None restores the accepted renderer rig.
    pub fn set_transient_lights(
        &mut self,
        lights: Option<Vec<cell_3d::projection::ProjectedLight>>,
    ) -> Result<(), StaticRenderError> {
        if let Some(lights) = &lights {
            if lights.len() > super::area_lighting::MAX_RENDER_LIGHTS {
                return Err(StaticRenderError::Budget("lights"));
            }
            for light in lights {
                light.light.validate()?;
                if !light.world.is_finite() {
                    return Err(StaticRenderError::NonFinite);
                }
            }
        }
        self.transient_lights = lights;
        self.preview_lights = None;
        Ok(())
    }
    /// Replace only this view's temporary rig. None restores the accepted renderer lights.
    /// Prepared inputs are immutable and bounded; this operation does not upload or write a document.
    pub fn set_preview_lights(&mut self, lights: Option<PreparedPreviewLights>) {
        self.preview_lights = lights;
        self.transient_lights = None;
    }
    fn lights<'a>(&'a self, accepted: &'a [cell_3d::projection::ProjectedLight]) -> LightSlice<'a> {
        self.preview_lights.as_ref().map_or_else(
            || LightSlice::Author(self.transient_lights.as_deref().unwrap_or(accepted)),
            LightSlice::Preview,
        )
    }
    pub fn shading(&self) -> ShadingSettings {
        self.shading
    }
    pub fn studio_environment(&self) -> Option<StudioEnvironment> {
        self.studio
    }
    pub fn environment_image_digest(&self) -> Option<[u8; 32]> {
        self.environment_image
            .as_ref()
            .map(|v| v.resource.key().digest)
    }
    /// Scale only the MaterialPreview profile's fixed pair of lights; zero disables them.
    /// Scene-projected author lights remain unchanged.
    pub fn set_preview_light_intensity(&mut self, intensity: f32) -> Result<(), StaticRenderError> {
        if !intensity.is_finite() || !(0. ..=16.).contains(&intensity) {
            return Err(StaticRenderError::NonFinite);
        }
        self.preview_light_intensity = intensity;
        Ok(())
    }
    pub fn preview_light_intensity(&self) -> f32 {
        self.preview_light_intensity
    }
    /// Linear premultiplied Rgba16Float output before exposure/display, for diagnostics/readback.
    pub fn linear_color(&self) -> Option<&wgpu::Texture> {
        self.hdr.as_ref().map(|v| &v.0)
    }
    /// Release hidden-view targets and instances; the small camera binding remains reusable.
    pub fn release_targets(&mut self) {
        self.retain_retired_targets();
        self.imported_target = None;
        self.graph = None;
        self.shadow = None;
        self.shadow_status = DirectionalShadowStatus::Disabled;
        self.instances = None;
        self.instance_capacity = 0;
        self.gizmo_vertices = None;
        self.gizmo_capacity = 0;
        self.depth = None;
        self.overlay_depth = None;
        self.hdr = None;
        self.transmission = None;
        self.outline = None;
        self.stats = StaticViewStats::default();
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct BatchKey {
    cast_shadow: bool,
    geometry: GeometrySourceKey,
    material: super::scene::MaterialSourceKey,
    dynamic_material: Option<usize>,
    pipeline: usize,
    skin: usize,
    highlight: Option<SceneHighlight>,
}
struct Batch {
    key: BatchKey,
    start: u32,
    count: u32,
}

impl StaticSceneRenderer {
    fn material_bind_group_for_batch(&self, key: &BatchKey) -> &wgpu::BindGroup {
        key.dynamic_material
            .and_then(|idx| self.dynamic_ui_materials.get(idx))
            .map_or(&self.materials[&key.material].gpu.bind_group, |m| {
                &m.bind_group
            })
    }

    /// Explicitly opt a view into the built-in HDR studio. Validation precedes mutation; images
    /// are generated/uploaded once per device and shared by all its views. None restores the
    /// original ambient term and does not affect the separate editor grid/sky settings.
    pub fn set_studio_environment(
        &self,
        view: &mut StaticSceneView,
        settings: Option<StudioEnvironment>,
    ) -> Result<(), StaticRenderError> {
        self.set_studio_environment_inner(view, settings, None)
            .map(|_| ())
    }
    /// False defers the entire setting change without touching the view or creating GPU objects.
    pub fn set_studio_environment_with_budget(
        &self,
        view: &mut StaticSceneView,
        settings: Option<StudioEnvironment>,
        budget: &mut crate::core::frame_resources::FrameResourceBudget,
    ) -> Result<bool, StaticRenderError> {
        self.set_studio_environment_inner(view, settings, Some(budget))
    }
    pub(super) fn set_studio_environment_inner(
        &self,
        view: &mut StaticSceneView,
        settings: Option<StudioEnvironment>,
        budget: Option<&mut crate::core::frame_resources::FrameResourceBudget>,
    ) -> Result<bool, StaticRenderError> {
        view.validate_renderer(self)?;
        if let Some(settings) = settings {
            settings.validate()?;
        }
        super::auxiliary::initialization_fits(budget.as_deref(), 0)?;
        if view.studio == settings && view.environment_image.is_none() {
            return Ok(true);
        }
        if view.studio.is_some() != settings.is_some() || view.environment_image.is_some() {
            view.bind_group = if settings.is_some() {
                let Some(textures) = self.studio_textures(budget)? else {
                    return Ok(false);
                };
                textures.binding(&self.device, &self.view_layout, &view.uniform)
            } else {
                self.builtins
                    .black_studio
                    .binding(&self.device, &self.view_layout, &view.uniform)
            };
        }
        view.retire_environment_image();
        view.studio = settings;
        Ok(true)
    }
    /// Logical resident studio texels; excludes the always-bound 96-byte black fallback,
    /// driver allocation overhead and upload staging. CPU packed texels share one process cache.
    pub fn studio_environment_bytes(&self) -> u64 {
        if self
            .auxiliary
            .studio
            .peek(super::auxiliary::key(10, 0))
            .is_some()
        {
            super::studio_environment::IMAGE_BYTES
        } else {
            0
        }
    }
    /// Pure upper bound for this view's per-encode staging. Reserve it on the host's shared
    /// FrameResourceBudget BEFORE encode. External FX/Gaussian callbacks reserve their own data.
    /// Legacy encode entrypoints enforce device/consumer residency, not the host frame allowance.
    pub fn estimated_dynamic_upload_bytes(
        &self,
        view: &StaticSceneView,
        environment: Option<&StaticEnvironment>,
        overlay: Option<&StaticEditorOverlay<'_>>,
    ) -> Result<u64, StaticRenderError> {
        view.validate_renderer(self)?;
        let mut total = CAMERA_BYTES;
        let count = self.draws.len() as u64;
        let gizmo = overlay
            .and_then(|o| o.gizmo)
            .map_or(0, |g| g.vertices.len());
        if gizmo > MAX_GIZMO_VERTICES {
            return Err(StaticRenderError::Budget("gizmo vertices"));
        }
        for bytes in [
            count
                .checked_mul(std::mem::size_of::<Instance>() as u64)
                .ok_or(StaticRenderError::Budget("view upload estimate"))?,
            (gizmo as u64) * std::mem::size_of::<GizmoVertex>() as u64,
            self.lines
                .iter()
                .map(|line| line.segment_count() as u64)
                .sum::<u64>()
                * 6
                * std::mem::size_of::<super::lines::LineVertex>() as u64,
            environment.map_or(0, |_| super::environment::UNIFORM_BYTES),
            if overlay
                .and_then(|o| o.highlights)
                .is_some_and(|h| !h.is_empty())
            {
                16
            } else {
                0
            },
            if view.shadow_settings.is_some()
                && matches!(
                    view.shading.mode,
                    ShadingMode::Scene | ShadingMode::MaterialPreview
                )
            {
                CAMERA_BYTES + super::shadow::SHADOW_UNIFORM_BYTES
            } else {
                0
            },
        ] {
            total = total
                .checked_add(bytes)
                .ok_or(StaticRenderError::Budget("view upload estimate"))?;
        }
        Ok(total)
    }
    /// Encodes preview production before UI composition. Each encoded call copies its camera and
    /// instances in encoder order, so two views (or two calls on one view) cannot overwrite an
    /// earlier pass through queue writes. The caller submits this encoder on the context queue.
    pub fn encode(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        target: &crate::ui::external_image::ExternalImageTarget,
        camera: StaticCamera,
        clear: [f64; 4],
    ) -> Result<(), StaticRenderError> {
        self.encode_internal(
            view,
            encoder,
            StaticSceneFrame {
                target,
                camera,
                clear,
            },
            None,
            None,
            None::<fn(&mut wgpu::RenderPass<'_>)>,
            None::<fn(&mut wgpu::CommandEncoder, &wgpu::TextureView, &wgpu::TextureView)>,
        )
    }

    /// Editor sky and guide grid. Sky precedes opaque/masked models; reference lines then
    /// depth-test without writing depth, followed by the existing sorted transparent draws.
    /// The grid does not hide underground objects. Intersecting blended objects retain the
    /// static preview's approximate transparency ordering; this is not an OIT renderer.
    pub fn encode_with_environment(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        target: &crate::ui::external_image::ExternalImageTarget,
        camera: StaticCamera,
        clear: [f64; 4],
        environment: &StaticEnvironment,
    ) -> Result<(), StaticRenderError> {
        self.encode_internal(
            view,
            encoder,
            StaticSceneFrame {
                target,
                camera,
                clear,
            },
            Some(environment),
            None,
            None::<fn(&mut wgpu::RenderPass<'_>)>,
            None::<fn(&mut wgpu::CommandEncoder, &wgpu::TextureView, &wgpu::TextureView)>,
        )
    }

    /// Appends one host-owned linear-color pass after scene geometry and before display mapping.
    ///
    /// The callback receives a pass that loads the existing single-sample `Rgba16Float` color
    /// and reads, but cannot write, the existing `Depth32Float` depth. Its pipelines must match
    /// those formats and disable depth writes. Output is linear premultiplied color; transparent
    /// producers normally use premultiplied alpha blending and `LessEqual` depth comparison.
    /// Use the same camera and target size for producer preparation as this scene encoding.
    ///
    /// Finish fallible producer validation/preparation before calling this method. The callback
    /// runs exactly once after scene validation succeeds and must only encode prepared resources;
    /// it has no rollback contract. Existing blended meshes have already been drawn, so this
    /// supports opaque/masked mesh occlusion, not globally sorted intersecting transparency.
    /// Producer draws/resources are not included in `StaticViewStats` and remain host-owned.
    pub fn encode_with_linear_overlay(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        frame: StaticSceneFrame<'_>,
        environment: Option<&StaticEnvironment>,
        overlay: impl FnOnce(&mut wgpu::RenderPass<'_>),
    ) -> Result<(), StaticRenderError> {
        self.encode_internal(
            view,
            encoder,
            frame,
            environment,
            None,
            Some(overlay),
            None::<fn(&mut wgpu::CommandEncoder, &wgpu::TextureView, &wgpu::TextureView)>,
        )
    }

    /// Editor interaction feedback and a prepared linear effect overlay in the same scene frame.
    /// The effect pass shares opaque/masked depth and precedes display mapping; the existing
    /// editor outline/gizmo stages retain their normal order. Preparation must finish first.
    pub fn encode_with_editor_and_linear_overlay(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        frame: StaticSceneFrame<'_>,
        environment: &StaticEnvironment,
        editor: &StaticEditorOverlay<'_>,
        overlay: impl FnOnce(&mut wgpu::RenderPass<'_>),
    ) -> Result<(), StaticRenderError> {
        self.encode_internal(
            view,
            encoder,
            frame,
            Some(environment),
            Some(editor),
            Some(overlay),
            None::<fn(&mut wgpu::CommandEncoder, &wgpu::TextureView, &wgpu::TextureView)>,
        )
    }

    /// One-frame author-independent transform overrides and always-visible screen gizmos.
    /// Overrides affect model matrices, mirror winding and transparent sorting together.
    /// No resource snapshot/cache is changed; the next encode without overrides restores it.
    pub fn encode_with_editor_overlay(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        frame: StaticSceneFrame<'_>,
        environment: &StaticEnvironment,
        overlay: &StaticEditorOverlay<'_>,
    ) -> Result<(), StaticRenderError> {
        self.encode_internal(
            view,
            encoder,
            frame,
            Some(environment),
            Some(overlay),
            None::<fn(&mut wgpu::RenderPass<'_>)>,
            None::<fn(&mut wgpu::CommandEncoder, &wgpu::TextureView, &wgpu::TextureView)>,
        )
    }

    /// Appends prepared linear HDR effects with a separately allocated opaque-depth snapshot.
    /// The callback runs with no open pass, after geometry and before display mapping. It may
    /// create bounded producer bindings and encode on the same encoder, but must not submit.
    /// The depth is single-sample Depth32Float, captured before transmission/Blend, and supports
    /// sampling or read-only depth attachment in separate passes. A pass must never do both.
    /// View allocation admission and frame pins include the snapshot and resize overlap.
    pub fn encode_with_linear_depth_overlay(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        frame: StaticSceneFrame<'_>,
        environment: Option<&StaticEnvironment>,
        overlay: impl FnOnce(&mut wgpu::CommandEncoder, &wgpu::TextureView, &wgpu::TextureView),
    ) -> Result<(), StaticRenderError> {
        self.encode_internal(
            view,
            encoder,
            frame,
            environment,
            None,
            None::<fn(&mut wgpu::RenderPass<'_>)>,
            Some(overlay),
        )
    }

    /// Editor feedback plus the same sampled-depth producer contract.
    pub fn encode_with_editor_and_linear_depth_overlay(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        frame: StaticSceneFrame<'_>,
        environment: &StaticEnvironment,
        editor: &StaticEditorOverlay<'_>,
        overlay: impl FnOnce(&mut wgpu::CommandEncoder, &wgpu::TextureView, &wgpu::TextureView),
    ) -> Result<(), StaticRenderError> {
        self.encode_internal(
            view,
            encoder,
            frame,
            Some(environment),
            Some(editor),
            None::<fn(&mut wgpu::RenderPass<'_>)>,
            Some(overlay),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn encode_internal(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        frame: StaticSceneFrame<'_>,
        environment: Option<&StaticEnvironment>,
        overlay: Option<&StaticEditorOverlay<'_>>,
        linear_overlay: Option<impl FnOnce(&mut wgpu::RenderPass<'_>)>,
        depth_overlay: Option<
            impl FnOnce(&mut wgpu::CommandEncoder, &wgpu::TextureView, &wgpu::TextureView),
        >,
    ) -> Result<(), StaticRenderError> {
        let StaticSceneFrame {
            target,
            camera,
            clear,
        } = frame;
        view.validate_renderer(self)?;
        if !target.belongs_to(&self.device) {
            return Err(StaticRenderError::WrongDevice);
        }
        if target.format() != wgpu::TextureFormat::Rgba8UnormSrgb {
            return Err(StaticRenderError::TargetFormat);
        }
        if view.preview_display.content_size.is_some()
            && (overlay.is_some()
                || linear_overlay.is_some()
                || depth_overlay.is_some()
                || environment.is_some_and(|v| v.grid))
        {
            return Err(StaticRenderError::Unsupported(
                "fitted preview with editor/grid/effect overlay",
            ));
        }
        if view.preview_display.background.is_some() && clear[3] != 0. {
            return Err(StaticRenderError::Unsupported(
                "display background requires transparent HDR clear",
            ));
        }
        let required = match view.shading.mode {
            ShadingMode::FlatColor => cell_3d::display::ResourceDemand::FLAT,
            ShadingMode::BaseColor => cell_3d::display::ResourceDemand {
                pbr_maps: false,
                ..cell_3d::display::ResourceDemand::FULL
            },
            _ => cell_3d::display::ResourceDemand::FULL,
        };
        if !self.prepared_demand.covers(required) {
            return Err(StaticRenderError::Missing(
                "view requires unprepared visual payloads",
            ));
        }
        camera.validate()?;
        let mut camera_data = camera_uniform(
            camera,
            view.shading,
            if view.scene_lights_enabled {
                view.lights(&self.lights)
            } else {
                LightSlice::Author(&[])
            },
            view.studio,
            view.preview_light_intensity,
        )?;
        view.preview_display.validate()?;
        camera_data.apply_display_profile(view.preview_display.display_profile);
        let content_rect = view.preview_display.rect(target.size());
        camera_data.display_background = view.preview_display.background_uniform();
        let dome = view
            .preview_display
            .grounded_environment
            .map_or([[0.; 4]; 2], |d| d.uniforms());
        camera_data.grounded_dome = dome[0];
        camera_data.grounded_center = dome[1];
        camera_data.content_rect = content_rect.unwrap_or([0., 0., -1., -1.]);
        if !clear
            .iter()
            .all(|v| v.is_finite() && (0. ..=1.).contains(v))
        {
            return Err(StaticRenderError::NonFinite);
        }
        let (width, height) = target.size();
        let logical = environment
            .map(|e| [e.logical_size.x, e.logical_size.y])
            .unwrap_or([width as f32, height as f32]);
        let lines = super::lines::prepare(
            &self.lines,
            camera,
            (width, height),
            logical,
            overlay.and_then(|o| o.highlights),
        )?;
        let line_bytes =
            lines.len() as u64 * std::mem::size_of::<super::lines::LineVertex>() as u64;
        let line_pipeline = if line_bytes > 0 {
            Some(self.auxiliary_pipeline(13, 0)?)
        } else {
            None
        };
        let environment_data = environment
            .map(|settings| settings.prepare(camera, (width, height)))
            .transpose()?;
        let gizmo = overlay
            .and_then(|overlay| overlay.gizmo)
            .map(|mesh| {
                mesh.prepare(
                    environment
                        .expect("editor overlay requires environment")
                        .logical_size,
                )
            })
            .transpose()?
            .unwrap_or_default();
        let gizmo_bytes = gizmo.len() as u64 * std::mem::size_of::<GizmoVertex>() as u64;
        if gizmo_bytes > self.device.limits().max_buffer_size {
            return Err(StaticRenderError::Budget("gizmo buffer"));
        }
        if let Some(overlay) = overlay {
            if overlay.transforms.len() > self.draws.len() {
                return Err(StaticRenderError::Missing("editor transform draw identity"));
            }
            let mut remaining: std::collections::BTreeSet<_> = overlay.transforms.keys().collect();
            for (draw, _, _) in &self.draws {
                if let Some(id) = &draw.scene_id {
                    remaining.remove(id);
                }
            }
            if !remaining.is_empty() {
                return Err(StaticRenderError::Missing("editor transform draw identity"));
            }
            for world in overlay.transforms.values() {
                if !world.is_finite() || !world.determinant().is_finite() {
                    return Err(StaticRenderError::NonFinite);
                }
            }
        }
        let highlights = overlay.and_then(|o| o.highlights).filter(|h| !h.is_empty());
        if let Some(highlights) = highlights {
            if highlights.len() > self.draws.len() + self.lines.len() {
                return Err(StaticRenderError::Missing("highlight draw identity"));
            }
            let mut remaining: std::collections::BTreeSet<_> = highlights.keys().collect();
            for (draw, _, _) in &self.draws {
                if let Some(id) = &draw.scene_id {
                    remaining.remove(id);
                }
            }
            for line in &self.lines {
                remaining.remove(&line.draw.id);
            }
            if !remaining.is_empty() {
                return Err(StaticRenderError::Missing("highlight draw identity"));
            }
        }
        let depth_bytes = u64::from(width) * u64::from(height) * 4;
        let instance_bytes = self.draws.len() as u64 * std::mem::size_of::<Instance>() as u64;
        if width > view.limits.max_dimension
            || height > view.limits.max_dimension
            || depth_bytes > view.limits.max_depth_bytes
            || u64::from(width) * u64::from(height) * if highlights.is_some() { 16 } else { 8 }
                > view.limits.max_hdr_bytes
        {
            return Err(StaticRenderError::Budget("view depth"));
        }
        if instance_bytes > view.limits.max_instance_bytes
            || instance_bytes > self.device.limits().max_buffer_size
        {
            return Err(StaticRenderError::Budget("view instances"));
        }
        let mut opaque: BTreeMap<BatchKey, Vec<Instance>> = BTreeMap::new();
        let mut transparent = Vec::new();
        let mut transmitted = Vec::new();
        let mut palettes = BTreeMap::<usize, &super::scene::SkinPalette>::new();
        let mut palette_ids = BTreeMap::<usize, usize>::new();
        palettes.insert(0, &self.identity_skin);
        for (draw_index, (draw, material_key, skin)) in self.draws.iter().enumerate() {
            let material = &self.materials[material_key];
            let world = draw
                .scene_id
                .as_ref()
                .and_then(|id| overlay.and_then(|overlay| overlay.transforms.get(id)))
                .unwrap_or(&draw.world);
            let mut matrix = Instance::new(*world, camera.origin)?;
            matrix.set_section_plane(draw.section_plane, camera.origin)?;
            // normal0.w retains mirror handedness; normal1.w was padding. Keep the 16-attribute ABI.
            matrix.normal[1][3] = if draw.receive_shadows { 1. } else { 0. };
            let mirror = world.determinant() < 0.;
            let skin_id = if Arc::ptr_eq(skin, &self.identity_skin) {
                0
            } else {
                let next = palette_ids.len() + 1;
                let id = *palette_ids
                    .entry(Arc::as_ptr(skin) as usize)
                    .or_insert(next);
                palettes.entry(id).or_insert(skin.as_ref());
                id
            };
            let override_shading = view.mesh_preview_shading.and_then(|(model, shading)| {
                draw.geometry
                    .model()
                    .filter(|key| key.model == model)
                    .map(|_| shading)
            });
            let blend = override_shading.is_none() && material.blend;
            let is_transmission = override_shading.is_none()
                && material.transmission
                && matches!(
                    view.shading.mode,
                    ShadingMode::Scene | ShadingMode::MaterialPreview
                );
            let pipeline = match override_shading {
                Some(MeshPreviewShading::Wireframe) => {
                    if self.geometries[&draw.geometry].wire_indices.is_none() {
                        return Err(StaticRenderError::Missing("prepared mesh wire indices"));
                    }
                    WIREFRAME_PIPELINE_BIT
                }
                Some(MeshPreviewShading::Clay) => {
                    CLAY_PIPELINE_BIT | pipeline_index(false, false, true, mirror)
                }
                None => {
                    pipeline_index(blend, material.mask, material.double_sided, mirror)
                        | if is_transmission {
                            16 | if material.solid_transmission { 64 } else { 0 }
                        } else {
                            0
                        }
                }
            };
            let key = BatchKey {
                cast_shadow: override_shading.is_none()
                    && draw.cast_shadows
                    && !blend
                    && !is_transmission,
                geometry: draw.geometry.clone(),
                material: *material_key,
                dynamic_material: self.dynamic_ui_draw_map.get(&draw_index).copied(),
                pipeline,
                skin: skin_id,
                highlight: draw
                    .scene_id
                    .as_ref()
                    .and_then(|id| overlay.and_then(|o| o.highlights).and_then(|h| h.get(id)))
                    .copied(),
            };
            if blend || is_transmission {
                // Rebase translation before adding the local center, matching GPU conversion.
                // At a huge world origin, (translation + local) - origin loses local precision.
                let center = world.transform_vector(self.geometries[&draw.geometry].center);
                let translation = world.columns()[3];
                let depth: f64 = (0..3)
                    .map(|i| (center[i] + (translation[i] - camera.origin[i])) * camera.forward[i])
                    .sum();
                if !depth.is_finite() {
                    return Err(StaticRenderError::NonFinite);
                }
                if is_transmission {
                    transmitted.push((depth, key, matrix));
                } else {
                    transparent.push((depth, key, matrix));
                }
            } else {
                opaque.entry(key).or_default().push(matrix);
            }
        }
        // Stable far-to-near order. Intersecting transparent geometry needs a later OIT profile.
        transparent.sort_by(|a, b| b.0.total_cmp(&a.0));
        transmitted.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut matrices = Vec::with_capacity(self.draws.len());
        let mut batches = Vec::new();
        for (key, instances) in opaque {
            batches.push(Batch {
                key,
                start: matrices.len() as u32,
                count: instances.len() as u32,
            });
            matrices.extend(instances);
        }
        let opaque_batches = batches.len();
        for (_, key, matrix) in transmitted {
            batches.push(Batch {
                key,
                start: matrices.len() as u32,
                count: 1,
            });
            matrices.push(matrix);
        }
        let transmission_end = batches.len();
        for (_, key, matrix) in transparent {
            batches.push(Batch {
                key,
                start: matrices.len() as u32,
                count: 1,
            });
            matrices.push(matrix);
        }
        // A stale or culled selection does not need mask/filter/composition pipelines.
        let highlights =
            highlights.filter(|_| batches.iter().any(|batch| batch.key.highlight.is_some()));
        let (mut shadow_plan, mut shadow_status) = match view.shadow_settings {
            None => (None, DirectionalShadowStatus::Disabled),
            Some(settings) => match super::shadow::prepare(
                self,
                view.lights(&self.lights),
                camera,
                settings,
                super::shadow::ShadowLighting {
                    mode: view.shading.mode,
                    scene_lights: view.scene_lights_enabled,
                    studio_intensity: view.preview_light_intensity,
                },
                overlay.map(|o| o.transforms),
            ) {
                Ok(plan) => (
                    Some(plan),
                    DirectionalShadowStatus::Active {
                        resolution: settings.resolution,
                    },
                ),
                Err(status) => (None, status),
            },
        };
        let shadow_shared = if shadow_plan.is_some() {
            match self.shadow_shared() {
                Ok(v) => Some(v),
                Err(StaticRenderError::ResourceBudget(_)) => {
                    shadow_plan = None;
                    shadow_status = DirectionalShadowStatus::Budget;
                    None
                }
                Err(e) => return Err(e),
            }
        } else {
            None
        };
        // All fallible input checks precede changes to view resources or encoder contents.
        let tonemap = self.auxiliary_pipeline(5, usize::from(view.edge_antialiasing))?;
        let studio_background = view
            .studio
            .is_some_and(|v| v.background)
            .then(|| self.auxiliary_pipeline(7, 0))
            .transpose()?;
        let sky_pipeline = (studio_background.is_none() && environment.is_some_and(|v| v.sky))
            .then(|| self.auxiliary_pipeline(6, 0))
            .transpose()?;
        let grid_pipeline = environment
            .is_some_and(|v| v.grid)
            .then(|| self.auxiliary_pipeline(6, 1))
            .transpose()?;
        let gizmo_pipeline = (gizmo_bytes > 0)
            .then(|| self.auxiliary_pipeline(8, 0))
            .transpose()?;
        let outline_renderer = highlights
            .is_some()
            .then(|| self.outline_renderer())
            .transpose()?;
        let transmission_shared = (transmission_end > opaque_batches)
            .then(|| self.transmission_shared())
            .transpose()?;
        let mut pipelines = std::collections::BTreeMap::new();
        for batch in &batches {
            let index = batch.key.pipeline;
            if let std::collections::btree_map::Entry::Vacant(slot) = pipelines.entry((2, index)) {
                slot.insert(self.auxiliary_pipeline(2, index)?);
            }
            if index & 16 != 0 {
                pipelines
                    .entry((2, index | 32))
                    .or_insert(self.auxiliary_pipeline(2, index | 32)?);
            }
            if let Some(highlight) = batch.key.highlight {
                let family = match highlight {
                    SceneHighlight::Selected => 3,
                    SceneHighlight::Hovered => 4,
                };
                if let std::collections::btree_map::Entry::Vacant(slot) =
                    pipelines.entry((family, index))
                {
                    slot.insert(self.auxiliary_pipeline(family, index)?);
                }
            }
        }
        if shadow_plan.is_some() {
            for batch in &batches {
                if batch.key.pipeline & 16 != 0 {
                    continue;
                }
                let index = batch.key.pipeline;
                if let std::collections::btree_map::Entry::Vacant(slot) =
                    pipelines.entry((2, index | 8))
                {
                    match self.auxiliary_pipeline(2, index | 8) {
                        Ok(p) => {
                            slot.insert(p);
                        }
                        Err(StaticRenderError::ResourceBudget(_)) => {
                            shadow_plan = None;
                            shadow_status = DirectionalShadowStatus::Budget;
                            break;
                        }
                        Err(e) => return Err(e),
                    }
                }
                if batch.key.cast_shadow
                    && let std::collections::btree_map::Entry::Vacant(slot) =
                        pipelines.entry((12, index))
                {
                    match self.auxiliary_pipeline(12, index) {
                        Ok(p) => {
                            slot.insert(p);
                        }
                        Err(StaticRenderError::ResourceBudget(_)) => {
                            shadow_plan = None;
                            shadow_status = DirectionalShadowStatus::Budget;
                            break;
                        }
                        Err(e) => return Err(e),
                    }
                }
            }
        }
        let mut features = Features {
            size: (width, height),
            shadow_resolution: shadow_plan.as_ref().map(|p| p.settings.resolution),
            background: studio_background.is_some() || sky_pipeline.is_some(),
            opaque: opaque_batches > 0,
            grid: grid_pipeline.is_some(),
            transmission_count: transmission_end - opaque_batches,
            transparent: batches.len() > transmission_end,
            linear: linear_overlay.is_some() || line_bytes > 0,
            depth_overlay: depth_overlay.is_some(),
            selection: highlights.is_some(),
            gizmo: gizmo_bytes > 0,
        };
        let mut graph_candidate = if view.graph.as_ref().is_none_or(|g| g.features != features) {
            Some(
                ViewGraph::compile(features)
                    .map_err(|_| StaticRenderError::Unsupported("invalid static render graph"))?,
            )
        } else {
            None
        };
        let plan = graph_candidate.as_ref().or(view.graph.as_ref()).unwrap();
        let target_bytes = plan.target_bytes();
        // Admission includes all mip texels and both additional depth targets.
        if target_bytes[0] + target_bytes[2] + target_bytes[3] > view.limits.max_hdr_bytes
            || target_bytes[1]
                + target_bytes[4]
                + if features.transmission_count > 0 {
                    depth_bytes * 2
                } else {
                    0
                }
                > view.limits.max_depth_bytes
        {
            return Err(StaticRenderError::Budget("view transmission targets"));
        }
        let replace_transmission = features.transmission_count > 0
            && view
                .transmission
                .as_ref()
                .is_none_or(|v| v.size != (width, height));
        // Imported output is charged to this scene without creating a second physical allocation.
        let imported = target.bind_consumer(&self.resources, self.consumer())?;
        let replace_hdr = view.hdr.as_ref().is_none_or(|v| v.3 != (width, height));
        let replace_depth = view.depth.as_ref().is_none_or(|v| v.2 != (width, height));
        let replace_overlay_depth = features.depth_overlay
            && view
                .overlay_depth
                .as_ref()
                .is_none_or(|v| v.2 != (width, height));
        let replace_outline = target_bytes[2] > 0
            && view
                .outline
                .as_ref()
                .is_none_or(|v| v.size != (width, height));
        // Reserve every candidate before creating a target. Old accepted targets remain intact
        // on any admission failure, including a resize that exceeds the simultaneous peak.
        let transaction = self.resources.allocation_transaction();
        let mut reservations = Vec::new();
        for (needed, bytes) in [
            (replace_hdr, target_bytes[0]),
            (replace_depth, target_bytes[1]),
            (replace_outline, target_bytes[2] + 16),
            (replace_transmission, target_bytes[3]),
            (replace_overlay_depth, target_bytes[4]),
        ] {
            if needed {
                reservations.push(self.resources.budget().reserve(
                    self.consumer(),
                    view_key(),
                    ResourceInfo {
                        class: ResourceClass::ViewTarget,
                        bytes,
                    },
                )?);
            }
        }
        let instance_reservation = if instance_bytes > view.instance_capacity {
            Some(self.resources.budget().reserve(
                self.consumer(),
                view_key(),
                ResourceInfo {
                    class: ResourceClass::Instance,
                    bytes: instance_bytes,
                },
            )?)
        } else {
            None
        };
        let gizmo_reservation = if gizmo_bytes > view.gizmo_capacity {
            Some(self.resources.budget().reserve(
                self.consumer(),
                view_key(),
                ResourceInfo {
                    class: ResourceClass::Instance,
                    bytes: gizmo_bytes,
                },
            )?)
        } else {
            None
        };
        let environment_bytes = environment_data
            .as_ref()
            .map_or(0, |_| super::environment::UNIFORM_BYTES);
        let base_upload_bytes =
            CAMERA_BYTES + line_bytes + gizmo_bytes + environment_bytes + instance_bytes;
        let dynamic_upload_bytes = base_upload_bytes + if features.selection { 16 } else { 0 };
        if base_upload_bytes > self.device.limits().max_buffer_size {
            return Err(StaticRenderError::Budget("view staging buffer"));
        }
        let upload_reservation = self.resources.budget().reserve(
            self.consumer(),
            view_key(),
            ResourceInfo {
                class: ResourceClass::Upload,
                bytes: dynamic_upload_bytes,
            },
        )?;
        let mut shadow_reservation = None;
        let mut shadow_upload_reservation = None;
        if let Some(plan) = &shadow_plan {
            let reserve = || -> Result<(Option<Reservation>, Reservation), ResourceBudgetError> {
                let target = if view
                    .shadow
                    .as_ref()
                    .is_none_or(|t| t.resolution != plan.settings.resolution)
                {
                    Some(self.resources.budget().reserve(
                        self.consumer(),
                        view_key(),
                        ResourceInfo {
                            class: ResourceClass::ViewTarget,
                            bytes: u64::from(plan.settings.resolution).pow(2) * 4
                                + CAMERA_BYTES
                                + super::shadow::SHADOW_UNIFORM_BYTES,
                        },
                    )?)
                } else {
                    None
                };
                let upload = self.resources.budget().reserve(
                    self.consumer(),
                    view_key(),
                    ResourceInfo {
                        class: ResourceClass::Upload,
                        bytes: CAMERA_BYTES + super::shadow::SHADOW_UNIFORM_BYTES,
                    },
                )?;
                Ok((target, upload))
            };
            match reserve() {
                Ok((target, upload)) => {
                    shadow_reservation = target;
                    shadow_upload_reservation = Some(upload);
                }
                Err(ResourceBudgetError::DeviceLost) => {
                    return Err(ResourceBudgetError::DeviceLost.into());
                }
                Err(_) => {
                    shadow_plan = None;
                    shadow_status = DirectionalShadowStatus::Budget;
                    features.shadow_resolution = None;
                    graph_candidate = Some(ViewGraph::compile(features).map_err(|_| {
                        StaticRenderError::Unsupported("invalid shadow fallback graph")
                    })?);
                }
            }
        }
        let mut reservations = reservations.into_iter();
        let new_hdr = if replace_hdr {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("render.three_d.linear-hdr"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let hdr_view = texture.create_view(&Default::default());
            let binding = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("render.three_d.hdr.binding"),
                layout: &self.hdr_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&hdr_view),
                }],
            });
            Some(charged(
                (texture, hdr_view, binding, (width, height)),
                reservations.next().unwrap(),
            )?)
        } else {
            None
        };
        let new_depth = if replace_depth {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("render.three_d.view.depth"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let depth_view = texture.create_view(&Default::default());
            Some(charged(
                (texture, depth_view, (width, height)),
                reservations.next().unwrap(),
            )?)
        } else {
            None
        };
        let new_outline = if replace_outline {
            Some(charged(
                outline_renderer
                    .as_ref()
                    .unwrap()
                    .targets(&self.device, (width, height)),
                reservations.next().unwrap(),
            )?)
        } else {
            None
        };
        let new_transmission = if replace_transmission {
            Some(charged(
                transmission_shared
                    .as_ref()
                    .unwrap()
                    .targets(&self.device, (width, height)),
                reservations.next().unwrap(),
            )?)
        } else {
            None
        };
        let new_overlay_depth = if replace_overlay_depth {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("render.three_d.opaque-depth-overlay"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let sampled = texture.create_view(&Default::default());
            Some(charged(
                (texture, sampled, (width, height)),
                reservations.next().unwrap(),
            )?)
        } else {
            None
        };
        let new_shadow = if let Some(reservation) = shadow_reservation {
            Some(charged(
                super::shadow::ShadowTargets::new(
                    self,
                    shadow_shared.as_ref().unwrap(),
                    shadow_plan.as_ref().unwrap().settings.resolution,
                ),
                reservation,
            )?)
        } else {
            None
        };
        let shadow_upload = if let Some(plan) = &shadow_plan {
            let shadow_camera = camera_uniform(
                StaticCamera {
                    view_projection: plan.uniform.matrix,
                    origin: camera.origin,
                    forward: plan.direction,
                },
                view.shading,
                LightSlice::Author(&[]),
                None,
                0.,
            )?;
            let mut bytes = bytemuck::bytes_of(&shadow_camera).to_vec();
            bytes.extend_from_slice(bytemuck::bytes_of(&plan.uniform));
            Some(charged(
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("shadow.frame.upload"),
                        contents: &bytes,
                        usage: wgpu::BufferUsages::COPY_SRC,
                    }),
                shadow_upload_reservation.unwrap(),
            )?)
        } else {
            None
        };
        let new_instances = if let Some(reservation) = instance_reservation {
            Some(charged(
                self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("render.three_d.view.instances"),
                    size: instance_bytes,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                reservation,
            )?)
        } else {
            None
        };
        let new_gizmo = if let Some(reservation) = gizmo_reservation {
            Some(charged(
                self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("render.three_d.gizmo.vertices"),
                    size: gizmo_bytes,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                reservation,
            )?)
        } else {
            None
        };
        let mut packed = Vec::with_capacity(base_upload_bytes as usize);
        packed.extend_from_slice(bytemuck::bytes_of(&camera_data));
        packed.extend_from_slice(bytemuck::cast_slice(&lines));
        packed.extend_from_slice(bytemuck::cast_slice(&gizmo));
        if let Some(data) = &environment_data {
            packed.extend_from_slice(bytemuck::bytes_of(data));
        }
        packed.extend_from_slice(bytemuck::cast_slice(&matrices));
        debug_assert_eq!(packed.len() as u64, base_upload_bytes);
        // The same admission also covers OutlineRenderer::filter's fixed 16-byte scale upload.
        let upload = charged(
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("render.three_d.view.frame-upload"),
                    contents: &packed,
                    usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::VERTEX,
                }),
            upload_reservation,
        )?;
        drop(transaction);
        view.retain_retired_targets();
        if let Some(instances) = new_instances {
            view.instances = Some(instances);
            view.instance_capacity = instance_bytes;
        }
        if let Some(gizmo) = new_gizmo {
            view.gizmo_vertices = Some(gizmo);
            view.gizmo_capacity = gizmo_bytes;
        }
        view.pending_frame_leases.push(upload.lease.clone());

        if let Some(shadow) = new_shadow {
            view.shadow = Some(shadow);
        }
        if shadow_plan.is_none() {
            view.shadow = None;
        }
        view.shadow_status = shadow_status;

        if let Some(hdr) = new_hdr {
            view.hdr = Some(hdr);
        }
        if let Some(depth) = new_depth {
            view.depth = Some(depth);
        }
        if let Some(depth) = new_overlay_depth {
            view.overlay_depth = Some(depth);
        }
        if !features.depth_overlay {
            view.overlay_depth = None;
        }
        if let Some(outline) = new_outline {
            view.outline = Some(outline);
        }
        if target_bytes[2] == 0 {
            view.outline = None;
        }
        if let Some(transmission) = new_transmission {
            view.transmission = Some(transmission);
        }
        if features.transmission_count == 0 {
            view.transmission = None;
        }
        view.imported_target = Some(imported);
        if let Some(graph) = graph_candidate {
            view.graph = Some(graph);
        }
        if let Some(upload) = &shadow_upload {
            let target = view.shadow.as_ref().unwrap();
            encoder.copy_buffer_to_buffer(&upload.value, 0, &target.camera, 0, CAMERA_BYTES);
            encoder.copy_buffer_to_buffer(
                &upload.value,
                CAMERA_BYTES,
                &target.uniform,
                0,
                super::shadow::SHADOW_UNIFORM_BYTES,
            );
            view.pending_frame_leases.push(upload.lease.clone());
        }
        encoder.copy_buffer_to_buffer(&upload.value, 0, &view.uniform.value, 0, CAMERA_BYTES);
        if gizmo_bytes > 0 {
            encoder.copy_buffer_to_buffer(
                &upload.value,
                CAMERA_BYTES + line_bytes,
                &view.gizmo_vertices.as_ref().unwrap().value,
                0,
                gizmo_bytes,
            );
        }
        if environment_bytes > 0 {
            encoder.copy_buffer_to_buffer(
                &upload.value,
                CAMERA_BYTES + line_bytes + gizmo_bytes,
                &view.environment_uniform.value,
                0,
                environment_bytes,
            );
        }
        if instance_bytes > 0 {
            encoder.copy_buffer_to_buffer(
                &upload.value,
                CAMERA_BYTES + line_bytes + gizmo_bytes + environment_bytes,
                &view.instances.as_ref().unwrap().value,
                0,
                instance_bytes,
            );
        }
        let mut stats = StaticViewStats {
            instances: matrices.len(),
            draw_calls: batches.len(),
            instance_bytes: view.instance_capacity,
            depth_bytes: depth_bytes + target_bytes[4],
            instance_upload_bytes: instance_bytes,
            camera_upload_bytes: CAMERA_BYTES,
            hdr_bytes: u64::from(width) * u64::from(height) * 8,
            display_draw_calls: 1,
            transmission_bytes: target_bytes[3],
            environment_upload_bytes: environment_bytes,
            constant_bytes: CAMERA_BYTES + super::environment::UNIFORM_BYTES,
            dynamic_upload_bytes,
            gizmo_bytes: view.gizmo_capacity,
            gizmo_upload_bytes: gizmo_bytes,
            shadow_bytes: view.shadow.as_ref().map_or(0, |s| s.lease.info().bytes),
            shadow_upload_bytes: shadow_upload.as_ref().map_or(0, |s| s.lease.info().bytes),
            ..Default::default()
        };
        let mut linear_overlay = linear_overlay;
        let mut depth_overlay = depth_overlay;
        let stages: Vec<_> = view.graph.as_ref().unwrap().stages().collect();
        for stage in stages {
            match stage {
                Stage::DepthSnapshot => {
                    encoder.copy_texture_to_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &view.depth.as_ref().unwrap().0,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::DepthOnly,
                        },
                        wgpu::TexelCopyTextureInfo {
                            texture: &view.overlay_depth.as_ref().unwrap().0,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::DepthOnly,
                        },
                        wgpu::Extent3d {
                            width,
                            height,
                            depth_or_array_layers: 1,
                        },
                    );
                }
                Stage::DepthOverlay => {
                    if let Some(overlay) = depth_overlay.take() {
                        overlay(
                            encoder,
                            &view.hdr.as_ref().unwrap().1,
                            &view.overlay_depth.as_ref().unwrap().1,
                        );
                    }
                }
                Stage::ShadowDepth => {
                    let shadow = view.shadow.as_ref().unwrap();
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("graph.directional-shadow"),
                        color_attachments: &[],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &shadow.view,
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Clear(1.),
                                store: wgpu::StoreOp::Store,
                            }),
                            stencil_ops: None,
                        }),
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    pass.set_vertex_buffer(1, view.instances.as_ref().unwrap().slice(..));
                    for batch in batches.iter().filter(|b| b.key.cast_shadow) {
                        let geometry = &self.geometries[&batch.key.geometry];
                        pass.set_pipeline(&pipelines[&(12, batch.key.pipeline)].0);
                        pass.set_bind_group(0, &shadow.camera_binding, &[]);
                        pass.set_bind_group(1, self.material_bind_group_for_batch(&batch.key), &[]);
                        pass.set_bind_group(2, &palettes[&batch.key.skin].bind_group, &[]);
                        pass.set_vertex_buffer(0, geometry.vertices.slice(..));
                        pass.set_vertex_buffer(2, geometry.skin_vertices.slice(..));
                        pass.set_index_buffer(
                            geometry.indices.slice(..),
                            wgpu::IndexFormat::Uint32,
                        );
                        pass.draw_indexed(
                            0..geometry.index_count,
                            0,
                            batch.start..batch.start + batch.count,
                        );
                        stats.shadow_draw_calls += 1;
                    }
                }
                Stage::Clear
                | Stage::Background
                | Stage::Opaque
                | Stage::Grid
                | Stage::Transparent
                | Stage::LinearOverlay => {
                    let clear_stage = stage == Stage::Clear;
                    let writes_depth = matches!(stage, Stage::Clear | Stage::Opaque);
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some(match stage {
                            Stage::Clear => "graph.clear",
                            Stage::Background => "graph.background",
                            Stage::Opaque => "graph.opaque",
                            Stage::Grid => "graph.grid",
                            Stage::Transparent => "graph.transparent",
                            _ => "graph.linear-overlay",
                        }),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &view.hdr.as_ref().unwrap().1,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: if clear_stage {
                                    wgpu::LoadOp::Clear(wgpu::Color {
                                        r: clear[0] * clear[3],
                                        g: clear[1] * clear[3],
                                        b: clear[2] * clear[3],
                                        a: clear[3],
                                    })
                                } else {
                                    wgpu::LoadOp::Load
                                },
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &view.depth.as_ref().unwrap().1,
                            depth_ops: writes_depth.then_some(wgpu::Operations {
                                load: if clear_stage {
                                    wgpu::LoadOp::Clear(1.)
                                } else {
                                    wgpu::LoadOp::Load
                                },
                                store: wgpu::StoreOp::Store,
                            }),
                            stencil_ops: None,
                        }),
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    match stage {
                        Stage::Background => {
                            if let Some([x, y, width, height]) = content_rect {
                                pass.set_viewport(x, y, width, height, 0., 1.);
                            }
                            if let Some(pipeline) = &studio_background {
                                pass.set_pipeline(&pipeline.0);
                                pass.set_bind_group(0, &view.bind_group, &[]);
                            } else {
                                pass.set_pipeline(&sky_pipeline.as_ref().unwrap().0);
                                pass.set_bind_group(0, &view.environment_binding, &[]);
                            }
                            pass.draw(0..3, 0..1);
                            stats.environment_draw_calls += 1;
                        }
                        Stage::Grid => {
                            pass.set_pipeline(&grid_pipeline.as_ref().unwrap().0);
                            pass.set_bind_group(0, &view.environment_binding, &[]);
                            pass.draw(0..3, 0..1);
                            stats.environment_draw_calls += 1;
                        }
                        Stage::Opaque | Stage::Transparent => {
                            if let Some([x, y, width, height]) = content_rect {
                                pass.set_viewport(x, y, width, height, 0., 1.);
                            }
                            pass.set_vertex_buffer(1, view.instances.as_ref().unwrap().slice(..));
                            let range = if stage == Stage::Opaque {
                                0..opaque_batches
                            } else {
                                transmission_end..batches.len()
                            };
                            for batch in &batches[range] {
                                let geometry = &self.geometries[&batch.key.geometry];
                                pass.set_pipeline(
                                    &pipelines[&(
                                        2,
                                        batch.key.pipeline
                                            | if shadow_plan.is_some() { 8 } else { 0 },
                                    )]
                                        .0,
                                );
                                if let Some(shadow) = &view.shadow {
                                    pass.set_bind_group(3, &shadow.binding, &[]);
                                }
                                pass.set_bind_group(0, &view.bind_group, &[]);
                                pass.set_bind_group(
                                    1,
                                    self.material_bind_group_for_batch(&batch.key),
                                    &[],
                                );
                                pass.set_bind_group(2, &palettes[&batch.key.skin].bind_group, &[]);
                                pass.set_vertex_buffer(0, geometry.vertices.slice(..));
                                let (indices, count) =
                                    if batch.key.pipeline & WIREFRAME_PIPELINE_BIT != 0 {
                                        (
                                            geometry
                                                .wire_indices
                                                .as_ref()
                                                .expect("validated wire indices"),
                                            geometry.index_count * 2,
                                        )
                                    } else {
                                        stats.triangles += u64::from(geometry.index_count / 3)
                                            * u64::from(batch.count);
                                        (&geometry.indices, geometry.index_count)
                                    };
                                pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                                pass.set_vertex_buffer(2, geometry.skin_vertices.slice(..));
                                pass.draw_indexed(
                                    0..count,
                                    0,
                                    batch.start..batch.start + batch.count,
                                );
                            }
                        }
                        Stage::LinearOverlay => {
                            if let Some(pipeline) = &line_pipeline {
                                pass.set_pipeline(&pipeline.0);
                                pass.set_vertex_buffer(
                                    0,
                                    upload.value.slice(CAMERA_BYTES..CAMERA_BYTES + line_bytes),
                                );
                                pass.draw(0..lines.len() as u32, 0..1);
                                stats.draw_calls += 1;
                            }
                            if let Some(overlay) = linear_overlay.take() {
                                overlay(&mut pass);
                            }
                        }
                        _ => {}
                    }
                }
                Stage::OpaqueSnapshot => {
                    transmission_shared.as_ref().unwrap().snapshot(
                        encoder,
                        view.transmission.as_ref().unwrap(),
                        &view.hdr.as_ref().unwrap().0,
                        &view.depth.as_ref().unwrap().0,
                    );
                    stats.transmission_mip_draw_calls =
                        (31 - width.max(height).leading_zeros()) as usize;
                }
                Stage::Transmission(index) | Stage::TransmissionBackface(index) => {
                    let target = view.transmission.as_ref().unwrap();
                    let batch = &batches[opaque_batches + index];
                    {
                        let geometry = &self.geometries[&batch.key.geometry];
                        // One exit map per draw: neighboring/nested objects can never supply its thickness.
                        {
                            let backface = matches!(stage, Stage::TransmissionBackface(_));
                            let colors = [Some(wgpu::RenderPassColorAttachment {
                                view: &view.hdr.as_ref().unwrap().1,
                                depth_slice: None,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Load,
                                    store: wgpu::StoreOp::Store,
                                },
                            })];
                            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                label: Some(if backface {
                                    "static.transmission.exit-depth"
                                } else {
                                    "static.transmission.front"
                                }),
                                color_attachments: if backface { &[] } else { &colors },
                                depth_stencil_attachment: Some(
                                    wgpu::RenderPassDepthStencilAttachment {
                                        view: if backface {
                                            &target.back_view
                                        } else {
                                            &view.depth.as_ref().unwrap().1
                                        },
                                        depth_ops: Some(wgpu::Operations {
                                            load: if backface {
                                                wgpu::LoadOp::Clear(1.)
                                            } else {
                                                wgpu::LoadOp::Load
                                            },
                                            store: wgpu::StoreOp::Store,
                                        }),
                                        stencil_ops: None,
                                    },
                                ),
                                timestamp_writes: None,
                                occlusion_query_set: None,
                                multiview_mask: None,
                            });
                            if let Some([x, y, w, h]) = content_rect {
                                pass.set_viewport(x, y, w, h, 0., 1.);
                            }
                            pass.set_pipeline(
                                &pipelines
                                    [&(2, batch.key.pipeline | if backface { 32 } else { 0 })]
                                    .0,
                            );
                            pass.set_bind_group(0, &view.bind_group, &[]);
                            pass.set_bind_group(
                                1,
                                self.material_bind_group_for_batch(&batch.key),
                                &[],
                            );
                            pass.set_bind_group(2, &palettes[&batch.key.skin].bind_group, &[]);
                            if !backface {
                                pass.set_bind_group(3, &target.binding, &[]);
                            }
                            pass.set_vertex_buffer(0, geometry.vertices.slice(..));
                            pass.set_vertex_buffer(1, view.instances.as_ref().unwrap().slice(..));
                            pass.set_vertex_buffer(2, geometry.skin_vertices.slice(..));
                            pass.set_index_buffer(
                                geometry.indices.slice(..),
                                wgpu::IndexFormat::Uint32,
                            );
                            pass.draw_indexed(
                                0..geometry.index_count,
                                0,
                                batch.start..batch.start + batch.count,
                            );
                            stats.transmission_draw_calls += 1;
                        }
                        if matches!(stage, Stage::Transmission(_)) {
                            stats.triangles +=
                                u64::from(geometry.index_count / 3) * u64::from(batch.count);
                        }
                    }
                }
                Stage::SelectionMask => {
                    let outline = view.outline.as_ref().unwrap();
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("scene.outline.geometry-mask"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &outline.mask,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &view.depth.as_ref().unwrap().1,
                            depth_ops: None,
                            stencil_ops: None,
                        }),
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    pass.set_vertex_buffer(1, view.instances.as_ref().unwrap().slice(..));
                    for batch in &batches {
                        let family = match batch.key.highlight {
                            Some(SceneHighlight::Selected) => 3,
                            Some(SceneHighlight::Hovered) => 4,
                            None => continue,
                        };
                        let geometry = &self.geometries[&batch.key.geometry];
                        pass.set_pipeline(&pipelines[&(family, batch.key.pipeline)].0);
                        pass.set_bind_group(0, &view.bind_group, &[]);
                        pass.set_bind_group(1, self.material_bind_group_for_batch(&batch.key), &[]);
                        pass.set_bind_group(2, &palettes[&batch.key.skin].bind_group, &[]);
                        pass.set_vertex_buffer(0, geometry.vertices.slice(..));
                        pass.set_vertex_buffer(2, geometry.skin_vertices.slice(..));
                        pass.set_index_buffer(
                            geometry.indices.slice(..),
                            wgpu::IndexFormat::Uint32,
                        );
                        pass.draw_indexed(
                            0..geometry.index_count,
                            0,
                            batch.start..batch.start + batch.count,
                        );
                        stats.highlight_draw_calls += 1;
                    }
                    drop(pass);
                }
                Stage::SelectionFilter => {
                    outline_renderer.as_ref().unwrap().filter(
                        &self.device,
                        encoder,
                        view.outline.as_ref().unwrap(),
                        environment.unwrap().logical_size,
                    );
                    stats.highlight_draw_calls += 1;
                }
                Stage::Display | Stage::SelectionComposite | Stage::Gizmo => {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some(match stage {
                            Stage::Display => "graph.display",
                            Stage::SelectionComposite => "graph.selection-composite",
                            _ => "graph.gizmo",
                        }),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: target.view(),
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: if stage == Stage::Display {
                                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                                } else {
                                    wgpu::LoadOp::Load
                                },
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    match stage {
                        Stage::Display => {
                            pass.set_pipeline(&tonemap.0);
                            pass.set_bind_group(0, &view.bind_group, &[]);
                            pass.set_bind_group(1, &view.hdr.as_ref().unwrap().2, &[]);
                            pass.draw(0..3, 0..1);
                        }
                        Stage::SelectionComposite => {
                            outline_renderer
                                .as_ref()
                                .unwrap()
                                .composite(view.outline.as_ref().unwrap(), &mut pass);
                            stats.highlight_draw_calls += 1;
                        }
                        Stage::Gizmo => {
                            pass.set_pipeline(&gizmo_pipeline.as_ref().unwrap().0);
                            pass.set_vertex_buffer(
                                0,
                                view.gizmo_vertices.as_ref().unwrap().slice(..gizmo_bytes),
                            );
                            pass.draw(0..gizmo.len() as u32, 0..1);
                            stats.gizmo_draw_calls = 1;
                            stats.gizmo_triangles = gizmo.len() as u64 / 3;
                        }
                        _ => {}
                    }
                }
            }
        }
        stats.highlight_bytes = view
            .outline
            .as_ref()
            .map_or(0, |o| u64::from(o.size.0) * u64::from(o.size.1) * 8);
        view.stats = stats;
        view.frame_unpinned = true;
        Ok(())
    }
}
pub(super) const MASK_PIPELINE_BIT: usize = 128;
const WIREFRAME_PIPELINE_BIT: usize = 256;
const CLAY_PIPELINE_BIT: usize = 512;
fn pipeline_index(blend: bool, mask: bool, double_sided: bool, mirror: bool) -> usize {
    usize::from(blend) * 4
        + usize::from(double_sided) * 2
        + usize::from(mirror)
        + usize::from(mask) * MASK_PIPELINE_BIT
}
pub(super) fn tonemap_pipeline(
    device: &wgpu::Device,
    camera: &wgpu::BindGroupLayout,
    hdr: &wgpu::BindGroupLayout,
    edge_antialiasing: bool,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("render.three_d.tonemap.shader"),
        source: wgpu::ShaderSource::Wgsl(super::tonemap_shader_source().into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("render.three_d.tonemap.layout"),
        bind_group_layouts: &[Some(camera), Some(hdr)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("render.three_d.tonemap"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some(if edge_antialiasing {
                "fs_antialiased"
            } else {
                "fs_main"
            }),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
pub(super) fn pipeline_for(
    device: &wgpu::Device,
    layouts: [&wgpu::BindGroupLayout; 3],
    highlight: Option<SceneHighlight>,
    index: usize,
    shadow_layout: Option<&wgpu::BindGroupLayout>,
    shadow_cast: bool,
) -> wgpu::RenderPipeline {
    let [view, material, skin] = layouts;
    let transmission = index & 16 != 0;
    let backface = index & 32 != 0;
    let shadow_cast = shadow_cast || backface;
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("render.three_d.static-preview.shader"),
        source: wgpu::ShaderSource::Wgsl(if transmission && !backface {
            super::shader_source::static_preview_transmission_shader_source().into()
        } else {
            static_preview_shader_source(shadow_layout.is_some()).into()
        }),
    });
    let mut layouts = vec![Some(view), Some(material), Some(skin)];
    if let Some(shadow) = shadow_layout {
        layouts.push(Some(shadow));
    }
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("render.three_d.static-preview.layout"),
        bind_group_layouts: &layouts,
        immediate_size: 0,
    });

    let blend = index & 4 != 0;
    let mask = index & MASK_PIPELINE_BIT != 0 && highlight.is_none() && !shadow_cast;
    let wireframe = index & WIREFRAME_PIPELINE_BIT != 0;
    let clay = index & CLAY_PIPELINE_BIT != 0;
    let double_sided = wireframe || index & 2 != 0;
    let mirror = index & 1 != 0;
    let buffers = [
        Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4, 2 => Float32x2, 3 => Float32x2, 4 => Float32x2, 5 => Float32x2, 10 => Float32x3, 11 => Float32x4],
        }),
        Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Instance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![6 => Float32x4, 7 => Float32x4, 8 => Float32x4, 9 => Float32x4, 12 => Float32x4, 13 => Float32x4, 14 => Float32x4],
        }),
        Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SkinVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![15 => Uint32x4],
        }),
    ];
    let targets = [Some(wgpu::ColorTargetState {
        format: if highlight.is_some() {
            wgpu::TextureFormat::Rgba8Unorm
        } else {
            wgpu::TextureFormat::Rgba16Float
        },
        blend: if highlight.is_some() {
            let max = wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Max,
            };
            Some(wgpu::BlendState {
                color: max,
                alpha: max,
            })
        } else {
            (blend || mask).then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING)
        },
        write_mask: wgpu::ColorWrites::ALL,
    })];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("render.three_d.static-preview.pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &buffers,
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some(if shadow_cast {
                "fs_shadow"
            } else {
                match highlight {
                    Some(SceneHighlight::Selected) => "fs_selected",
                    Some(SceneHighlight::Hovered) => "fs_hovered",
                    None if wireframe => "fs_wire",
                    None if clay => "fs_clay",
                    None if mask => "fs_mask",
                    None => "fs_main",
                }
            }),
            compilation_options: Default::default(),
            targets: if shadow_cast { &[] } else { &targets },
        }),
        primitive: wgpu::PrimitiveState {
            topology: if wireframe {
                wgpu::PrimitiveTopology::LineList
            } else {
                wgpu::PrimitiveTopology::TriangleList
            },
            front_face: if mirror {
                wgpu::FrontFace::Cw
            } else {
                wgpu::FrontFace::Ccw
            },
            cull_mode: if backface {
                Some(wgpu::Face::Front)
            } else if transmission && index & 64 != 0 {
                Some(wgpu::Face::Back)
            } else {
                (!double_sided).then_some(wgpu::Face::Back)
            },
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(shadow_cast || (highlight.is_none() && !blend)),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: if shadow_cast && !backface {
                wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 2.0,
                    clamp: 0.0,
                }
            } else {
                Default::default()
            },
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod preview_budget_tests {
    use super::*;
    #[test]
    fn mask_pipeline_key_preserves_opaque_order_and_existing_variant_bits() {
        assert_eq!(MASK_PIPELINE_BIT & 127, 0);
        for double_sided in [false, true] {
            for mirror in [false, true] {
                let opaque = pipeline_index(false, false, double_sided, mirror);
                let mask = pipeline_index(false, true, double_sided, mirror);
                let blend = pipeline_index(true, false, double_sided, mirror);
                assert_eq!(mask, opaque | MASK_PIPELINE_BIT);
                assert_eq!(mask & 4, 0, "Mask remains an opaque depth-writing batch");
                assert_eq!(blend, opaque | 4);
                assert_eq!(blend & MASK_PIPELINE_BIT, 0);
                for feature_bits in [8, 16, 16 | 32, 16 | 64] {
                    assert_eq!(
                        (mask | feature_bits) & !MASK_PIPELINE_BIT,
                        opaque | feature_bits
                    );
                }
            }
        }
    }
    #[test]
    fn preview_limits_cover_exact_full_graph_at_host_sizes() {
        for edge in [1, 3, 192, 512, 2048] {
            let limits = StaticViewLimits::for_preview(edge, 1024 * 1024).unwrap();
            let graph = ViewGraph::compile(Features {
                size: (edge, edge),
                shadow_resolution: None,
                background: false,
                opaque: true,
                grid: false,
                transmission_count: 1,
                transparent: false,
                linear: false,
                depth_overlay: true,
                selection: true,
                gizmo: false,
            })
            .unwrap();
            let bytes = graph.target_bytes();
            assert_eq!(limits.max_hdr_bytes, bytes[0] + bytes[2] + bytes[3]);
            assert_eq!(
                limits.max_depth_bytes,
                u64::from(edge) * u64::from(edge) * 16
            );
            assert_eq!(limits.max_dimension, edge);
            assert_eq!(limits.max_instance_bytes, 1024 * 1024);
        }
        let full = StaticViewLimits::for_preview(2048, 4 * 1024 * 1024).unwrap();
        assert_eq!(full.max_hdr_bytes, 145_402_536);
        assert_eq!(full.max_depth_bytes, 67_108_864);
    }
    #[test]
    fn preview_limits_reject_zero_and_checked_byte_overflow() {
        assert!(matches!(
            StaticViewLimits::for_preview(0, 1024),
            Err(StaticRenderError::Budget("preview dimension"))
        ));
        assert!(matches!(
            StaticViewLimits::for_preview(u32::MAX, 1024),
            Err(StaticRenderError::Budget("preview target arithmetic"))
        ));
    }
}
