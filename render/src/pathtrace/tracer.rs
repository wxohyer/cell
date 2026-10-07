//! Window-independent, bounded GPU path tracing. Hosts own encoders, submission and polling.
use super::{TraceAbi, input::TraceCamera, prepare::PreparedScene};
use crate::core::{
    device_resources::DeviceResources,
    frame_resources::{FrameResourceBudget, GpuReadbackSignal},
    resource_budget::{
        ConsumerBudgetLimits, ConsumerKind, ConsumerLease, FramePins, PhysicalKey, ResourceClass,
        ResourceInfo, ResourceLease,
    },
};
use bytemuck::{Pod, Zeroable};
use cell_3d::render_recipe::RecipeDisplayProfile;
use std::collections::BTreeMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use wgpu::util::DeviceExt;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TraceSettings {
    pub mask_filter: cell_3d::render_recipe::RecipeMaskFilter,
    pub normal_filter: cell_3d::render_recipe::RecipeNormalFilter,
    pub sampling: cell_3d::render_recipe::RecipeSampling,
    pub shadow_catcher: Option<cell_3d::render_recipe::ShadowCatcher>,
    pub grounded_background: Option<cell_3d::render_recipe::GroundedBackground>,
    pub seed: u32,
    pub max_bounces: u32,
    pub diffuse_bounces: u32,
    pub glossy_bounces: u32,
    pub roulette_start: u32,
    pub environment_rotation: f32,
    pub environment_intensity: f32,
    /// 0 beauty, 1 world shading normals, 2 scene-relative depth.
    pub debug_mode: u32,
    /// Camera background: 0 environment, 1 white, 2 linear 18% grey, 3 black, 4 transparent.
    pub background_mode: u32,
}
impl Default for TraceSettings {
    fn default() -> Self {
        Self {
            mask_filter: cell_3d::render_recipe::RecipeMaskFilter::default(),
            normal_filter: cell_3d::render_recipe::RecipeNormalFilter::default(),
            sampling: cell_3d::render_recipe::RecipeSampling::CounterHash,
            seed: 1,
            shadow_catcher: None,
            grounded_background: None,
            max_bounces: 6,
            diffuse_bounces: 4,
            glossy_bounces: 4,
            roulette_start: 3,
            environment_rotation: 0.0,
            environment_intensity: 1.0,
            debug_mode: 0,
            background_mode: 0,
        }
    }
}
/// A linear pixel interval. Each invocation adds exactly one sample to its own pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceTile {
    pub start: u32,
    pub count: u32,
}

/// Host-owned output view and its display attachment layout. Resolving only borrows the target.
pub struct TraceResolveTarget<'a> {
    pub view: &'a wgpu::TextureView,
    pub format: wgpu::TextureFormat,
    pub size: (u32, u32),
}

#[derive(Clone, Debug)]
pub struct TraceImage {
    pub width: u32,
    pub height: u32,
    /// Working-camera/settings epoch, retained by derived CPU image processing.
    pub epoch: u32,
    /// Linear HDR averages, before exposure or display mapping; w is camera coverage.
    pub pixels: Vec<[f32; 4]>,
    /// Actual beauty primary-sample box means, including zero for background.
    /// Albedo is linear [0,1]; shading normals are signed and NOT renormalized.
    pub albedo: Option<Vec<[f32; 3]>>,
    /// Means [unoccluded Lambert radiance luma, blocked Lambert radiance luma,
    /// receiver coverage]. U/D are Rec.709-weighted unit-albedo responses Y(E)/PI,
    /// averaged over all primary samples without dividing by receiver coverage.
    /// The ratio of the first two is a consistent finite-sample ratio estimator.
    pub shadow_catcher: Option<Vec<[f32; 3]>>,
    pub normals: Option<Vec<[f32; 3]>>,
    pub samples: Vec<u32>,
    /// Sum of per-pixel saturating eight-bit invalid-sample counters.
    pub invalid_samples: u64,
    pub debug_mode: u32,
    pub background_mode: u32,
}
impl TraceImage {
    /// Managed value and requested vector payloads, excluding allocator and Arc
    /// headers. This entry excludes the receiver; use the explicit variant below
    /// for enabled receiver snapshots. Admission precedes readback array creation.
    pub fn readback_layout_bytes(
        width: u32,
        height: u32,
        debug_mode: u32,
    ) -> Result<usize, String> {
        Self::readback_layout_bytes_with_catcher(width, height, debug_mode, false)
    }
    pub fn readback_layout_bytes_with_catcher(
        width: u32,
        height: u32,
        debug_mode: u32,
        shadow_catcher: bool,
    ) -> Result<usize, String> {
        let count = (width as usize)
            .checked_mul(height as usize)
            .filter(|n| *n > 0 && *n <= 16_777_216)
            .ok_or("invalid CPU readback dimensions")?;
        count
            .checked_mul(if debug_mode == 0 {
                44 + if shadow_catcher { 12 } else { 0 }
            } else {
                20
            })
            .and_then(|n| n.checked_add(std::mem::size_of::<Self>()))
            .ok_or("CPU image layout overflow".into())
    }
    /// Direct value and all vector capacities; immutable shared owners count once.
    pub fn retained_layout_bytes(&self) -> Result<usize, String> {
        self.layout_bytes(true)
    }
    /// Clone copies requested lengths, including any optional guide arrays.
    pub fn cloned_layout_bytes(&self) -> Result<usize, String> {
        self.layout_bytes(false)
    }
    fn layout_bytes(&self, retained: bool) -> Result<usize, String> {
        fn slots<T>(v: &Vec<T>, retained: bool) -> Result<usize, String> {
            (if retained { v.capacity() } else { v.len() })
                .checked_mul(std::mem::size_of::<T>())
                .ok_or("CPU image layout overflow".into())
        }
        let mut n = std::mem::size_of::<Self>();
        for bytes in [
            slots(&self.pixels, retained)?,
            slots(&self.samples, retained)?,
            self.shadow_catcher
                .as_ref()
                .map_or(Ok(0), |v| slots(v, retained))?,
            self.albedo.as_ref().map_or(Ok(0), |v| slots(v, retained))?,
            self.normals
                .as_ref()
                .map_or(Ok(0), |v| slots(v, retained))?,
        ] {
            n = n.checked_add(bytes).ok_or("CPU image layout overflow")?;
        }
        Ok(n)
    }
    pub fn min_spp(&self) -> u32 {
        self.samples.iter().copied().min().unwrap_or(0)
    }
    pub fn mean_spp(&self) -> f64 {
        if self.samples.is_empty() {
            0.0
        } else {
            self.samples.iter().map(|v| *v as f64).sum::<f64>() / self.samples.len() as f64
        }
    }
    /// Default Narkowicz fitted curve, followed by sRGB encoding for straight-alpha PNG.
    pub fn tone_mapped_rgba8(&self, exposure: f32) -> Vec<u8> {
        self.tone_mapped_rgba8_admitted(exposure, |_| Ok(()))
            .expect("tone map allocation")
            .0
    }
    /// Keep the returned Host guard alive through image encoding. Tuple field
    /// order drops the byte vector before its associated allocation allowance.
    pub fn tone_mapped_rgba8_admitted<G>(
        &self,
        exposure: f32,
        admit: impl FnOnce(usize) -> Result<G, String>,
    ) -> Result<(Vec<u8>, G), String> {
        self.tone_mapped_rgba8_profile_admitted(exposure, RecipeDisplayProfile::default(), admit)
    }
    /// Display policy changes never mutate the HDR, coverage or guide channels.
    pub fn tone_mapped_rgba8_profile_admitted<G>(
        &self,
        exposure: f32,
        profile: RecipeDisplayProfile,
        admit: impl FnOnce(usize) -> Result<G, String>,
    ) -> Result<(Vec<u8>, G), String> {
        let scale = crate::display::exposure_gain(exposure)?;
        if self.invalid_samples != 0 || self.pixels.iter().flatten().any(|v| !v.is_finite()) {
            return Err("invalid or non-finite HDR image".into());
        }
        if let Some(catcher) = &self.shadow_catcher {
            if catcher.len() != self.pixels.len() || self.background_mode == 0 {
                return Err("invalid shadow receiver image layout or background".into());
            }
            for (p, c) in self.pixels.iter().zip(catcher) {
                validate_catcher_mean(*c, p[3])?;
            }
        }
        let bytes = self
            .pixels
            .len()
            .checked_mul(4)
            .and_then(|n| n.checked_add(std::mem::size_of::<Vec<u8>>()))
            .ok_or("tone map layout overflow")?;
        let guard = admit(bytes)?;
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(self.pixels.len() * 4)
            .map_err(|_| "tone map allocation failed")?;
        for (index, p) in self.pixels.iter().enumerate() {
            let composite = self.debug_mode == 0 && self.background_mode != 0;
            let coverage = if composite { p[3].clamp(0.0, 1.0) } else { 1.0 };
            let shadow = if composite {
                self.shadow_catcher
                    .as_ref()
                    .map_or(0., |v| catcher_alpha(v[index]))
            } else {
                0.
            };
            let alpha = (coverage + shadow).min(1.);
            let background = match self.background_mode {
                1 => 1.0,
                2 => 0.18,
                _ => 0.0,
            };
            for value in &p[..3] {
                let foreground = if coverage > 0.0 {
                    value / coverage
                } else {
                    0.0
                };
                let x = (foreground * scale).max(0.0);
                let mut linear = if self.debug_mode == 0 {
                    crate::display::map_channel(x, profile)
                } else {
                    value.clamp(0.0, 1.0)
                };
                if composite && self.background_mode != 4 {
                    linear = coverage * linear + (1.0 - coverage - shadow).max(0.) * background;
                }
                if composite && self.background_mode == 4 && self.shadow_catcher.is_some() {
                    linear = if alpha > 0. {
                        coverage * linear / alpha
                    } else {
                        0.
                    };
                }
                let encoded = if linear <= 0.0031308 {
                    12.92 * linear
                } else {
                    1.055 * linear.powf(1.0 / 2.4) - 0.055
                };
                rgba.push((encoded * 255.0 + 0.5) as u8);
            }
            rgba.push(if composite && self.background_mode == 4 {
                (alpha * 255.0 + 0.5) as u8
            } else {
                255
            });
        }
        Ok((rgba, guard))
    }
}

/// Validate actual primary box-filtered guide means without normalizing away
/// subpixel mixing. A small tolerance covers independent floating summations.
pub(super) fn validate_guide_mean(
    albedo: [f32; 3],
    normal: [f32; 3],
    coverage: f32,
) -> Result<(), &'static str> {
    if !coverage.is_finite()
        || !(0. ..=1.000001).contains(&coverage)
        || albedo
            .iter()
            .any(|v| !v.is_finite() || *v < 0. || *v > coverage + 1e-6)
        || normal
            .iter()
            .any(|v| !v.is_finite() || v.abs() > coverage + 1e-6)
    {
        return Err("invalid primary guide mean or coverage");
    }
    Ok(())
}

/// Validate raw receiver means before upload, compositing, or capture.
pub fn validate_catcher_mean(c: [f32; 3], object_coverage: f32) -> Result<(), &'static str> {
    if c.iter().any(|v| !v.is_finite() || *v < 0.)
        || c[1] > c[0]
        || !object_coverage.is_finite()
        || !(0. ..=1.000001).contains(&object_coverage)
        || c[2] > (1. - object_coverage).max(0.) + 1e-6
    {
        return Err("invalid shadow receiver Lambert radiance luma or coverage");
    }
    Ok(())
}
fn catcher_alpha(c: [f32; 3]) -> f32 {
    if c[0] > 0. {
        c[2] * (c[1] / c[0]).clamp(0., 1.)
    } else {
        0.
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Pixel {
    sum: [f32; 4],
    count: [u32; 4],
    catcher: [f32; 4],
    albedo: [f32; 4],
    normal: [f32; 4],
}

pub struct ReadbackTicket {
    buffer: wgpu::Buffer,
    result: Arc<Mutex<Option<Result<(), String>>>>,
    signal: Arc<GpuReadbackSignal>,
    _lease: ResourceLease,
    width: u32,
    height: u32,
    consumed: bool,
    pub generation: u64,
    epoch: u32,
    debug_mode: u32,
    background_mode: u32,
    shadow_catcher: bool,
}
impl ReadbackTicket {
    pub fn signal(&self) -> Arc<GpuReadbackSignal> {
        self.signal.clone()
    }
    /// Never blocks; the caller/host must poll the device or process the browser event loop.
    pub fn poll(&mut self) -> Option<Result<TraceImage, String>> {
        self.poll_with_admission(|_| Ok(()))
            .map(|result| result.map(|(image, ())| image))
    }
    /// The reservation travels with the output until the Host registers/freezes it.
    /// Tuple order drops image arrays before their associated reservation.
    pub fn poll_with_admission<G>(
        &mut self,
        admit: impl FnOnce(usize) -> Result<G, String>,
    ) -> Option<Result<(TraceImage, G), String>> {
        if self.consumed {
            return None;
        }
        let result = self
            .result
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()?;
        self.consumed = true;
        if let Err(e) = result {
            return Some(Err(e));
        }
        let view = match self.buffer.slice(..).get_mapped_range() {
            Ok(view) => view,
            Err(error) => {
                self.buffer.unmap();
                return Some(Err(format!("trace readback range failed: {error}")));
            }
        };
        let decoded: Result<(TraceImage, G), String> = (|| {
            let layout = TraceImage::readback_layout_bytes_with_catcher(
                self.width,
                self.height,
                self.debug_mode,
                self.shadow_catcher,
            )?;
            let count = (self.width as usize) * self.height as usize;
            if view.len() != count * std::mem::size_of::<Pixel>() {
                return Err("CPU readback byte count mismatch".into());
            }
            let guard = admit(layout)?;
            fn allocate<T>(count: usize) -> Result<Vec<T>, String> {
                let mut v = Vec::new();
                v.try_reserve_exact(count)
                    .map_err(|_| "CPU readback allocation failed")?;
                Ok(v)
            }
            let mut pixels = allocate(count)?;
            let mut samples = allocate(count)?;
            let mut albedo = if self.debug_mode == 0 {
                Some(allocate(count)?)
            } else {
                None
            };
            let mut normals = if self.debug_mode == 0 {
                Some(allocate(count)?)
            } else {
                None
            };
            let mut shadow_catcher = if self.shadow_catcher && self.debug_mode == 0 {
                Some(allocate(count)?)
            } else {
                None
            };
            let mut invalid_samples = 0;
            for bytes in view.as_chunks::<{ std::mem::size_of::<Pixel>() }>().0 {
                let p = bytemuck::pod_read_unaligned::<Pixel>(bytes);
                let count = if p.count[1] == self.epoch {
                    p.count[0]
                } else {
                    0
                };
                let scale = if count > 0 { 1.0 / count as f32 } else { 0.0 };
                pixels.push([
                    p.sum[0] * scale,
                    p.sum[1] * scale,
                    p.sum[2] * scale,
                    p.sum[3] * scale,
                ]);
                samples.push(count);
                if let Some(catcher) = &mut shadow_catcher {
                    let mean = [
                        p.catcher[0] * scale,
                        p.catcher[1] * scale,
                        p.catcher[2] * scale,
                    ];
                    validate_catcher_mean(mean, p.sum[3] * scale)?;
                    catcher.push(mean);
                }
                if self.debug_mode == 0 {
                    let guide_albedo: [f32; 3] = p.albedo[..3].try_into().unwrap();
                    let guide_normal: [f32; 3] = p.normal[..3].try_into().unwrap();
                    let guide_albedo = guide_albedo.map(|v: f32| v * scale);
                    let guide_normal = guide_normal.map(|v: f32| v * scale);
                    let coverage = p.albedo[3] * scale;
                    validate_guide_mean(guide_albedo, guide_normal, coverage)?;
                    if self.background_mode != 0 && (coverage - p.sum[3] * scale).abs() > 1e-6 {
                        return Err("primary guide coverage differs from beauty".into());
                    }
                    albedo.as_mut().unwrap().push(guide_albedo);
                    normals.as_mut().unwrap().push(guide_normal);
                }
                if p.count[1] == self.epoch {
                    if p.count[2] > 255 {
                        return Err("invalid shader sample counter layout".into());
                    }
                    invalid_samples += p.count[2] as u64;
                }
            }
            Ok((
                TraceImage {
                    width: self.width,
                    height: self.height,
                    epoch: self.epoch,
                    pixels,
                    albedo,
                    shadow_catcher,
                    normals,
                    samples,
                    invalid_samples,
                    debug_mode: self.debug_mode,
                    background_mode: self.background_mode,
                },
                guard,
            ))
        })();
        drop(view);
        self.buffer.unmap();
        Some(decoded)
    }
    /// Old-epoch/reset readbacks need no CPU arrays. Retire mapping only once ready.
    pub fn retire_without_decode(&mut self) -> Option<Result<(), String>> {
        if self.consumed {
            return None;
        }
        let result = self
            .result
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()?;
        self.consumed = true;
        if result.is_ok() {
            self.buffer.unmap();
        }
        Some(result)
    }
}
struct MapGuard {
    result: Arc<Mutex<Option<Result<(), String>>>>,
    signal: Arc<GpuReadbackSignal>,
    finished: bool,
}
impl MapGuard {
    fn finish(mut self, result: Result<(), String>) {
        *self.result.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
        self.finished = true;
        self.signal.complete();
    }
}
impl Drop for MapGuard {
    fn drop(&mut self) {
        if !self.finished {
            *self.result.lock().unwrap_or_else(|e| e.into_inner()) = Some(Err(
                "Readback encoder was discarded before submission".into(),
            ));
            self.signal.complete();
        }
    }
}

static NEXT_RESOURCE: AtomicU64 = AtomicU64::new(1);
static NEXT_READBACK: AtomicU64 = AtomicU64::new(1);
fn lease(
    domain: &DeviceResources,
    consumer: &ConsumerLease,
    class: ResourceClass,
    bytes: u64,
) -> Result<ResourceLease, String> {
    let id = NEXT_RESOURCE.fetch_add(1, Ordering::Relaxed);
    let mut digest = [0; 32];
    digest[..8].copy_from_slice(&id.to_le_bytes());
    let mut representation = [0; 32];
    let tag = b"cell.arena.raytrace.v1";
    representation[..tag.len()].copy_from_slice(tag);
    domain
        .budget()
        .reserve(
            consumer,
            PhysicalKey {
                digest,
                representation,
            },
            ResourceInfo { class, bytes },
        )
        .and_then(|r| r.commit())
        .map_err(|e| e.to_string())
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TraceUniform {
    origin: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    forward: [f32; 4],
    image: [u32; 4],
    settings: [u32; 4],
    misc: [u32; 4],
    env: [u32; 4],
    environment: [f32; 4],
    state: [u32; 4],
    record_offsets: [u32; 4],
    grounded_dome: [f32; 4],
    grounded_center: [f32; 4],
    catcher: [f32; 4],
    light_power: [f32; 4],
    sampling: [u32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DisplayUniform {
    image: [u32; 4],
    display: [f32; 4],
    output: [u32; 4],
}
struct ManagedBuffer {
    buffer: wgpu::Buffer,
    lease: ResourceLease,
}
struct UploadReceipt {
    end: u64,
    state: Arc<std::sync::atomic::AtomicU8>,
}
#[derive(Clone, Copy)]
struct PresentationMetadata {
    width: u32,
    height: u32,
    epoch: u32,
    debug_mode: u32,
    background_mode: u32,
    camera: TraceCamera,
    settings: TraceSettings,
    host_view_tag: u64,
}
/// View that produced the GPU-completed front image. Hosts can render another
/// backend with this pose while a newer interactive epoch is still sampling.
#[derive(Clone, Copy, Debug)]
pub struct PresentedView {
    pub size: (u32, u32),
    pub epoch: u32,
    pub camera: TraceCamera,
    pub settings: TraceSettings,
    /// Host-defined transient source/material generation, never an author revision.
    pub host_view_tag: u64,
}
struct PublicationReceipt {
    metadata: PresentationMetadata,
    state: Arc<std::sync::atomic::AtomicU8>,
    cancelled: bool,
    denoise_serial: Option<u64>,
}
struct DenoiseUpload {
    image: Arc<TraceImage>,
    serial: u64,
    uploaded_pixels: usize,
}
struct DenoiseCopyReceipt {
    serial: u64,
    end_pixel: usize,
    state: Arc<std::sync::atomic::AtomicU8>,
}
struct MaterialPatchReceipt {
    patches: Vec<(usize, [f32; 4])>,
    state: Arc<std::sync::atomic::AtomicU8>,
}
struct UploadGuard(Arc<std::sync::atomic::AtomicU8>);
impl Drop for UploadGuard {
    fn drop(&mut self) {
        let _ = self
            .0
            .compare_exchange(0, 2, Ordering::Release, Ordering::Relaxed);
    }
}

/// Explicit four/eight storage ABI, no float atomics, texture arrays or ray queries.
pub struct PathTracer {
    domain: Arc<DeviceResources>,
    consumer: ConsumerLease,
    scene: Arc<PreparedScene>,
    actual_abi: TraceAbi,
    scene_buffers: Vec<ManagedBuffer>,
    accumulation: ManagedBuffer,
    presentation_front: ManagedBuffer,
    presentation_back: ManagedBuffer,
    presentation: Option<PresentationMetadata>,
    pending_publication: Option<PublicationReceipt>,
    pending_denoise: Option<DenoiseUpload>,
    denoise_copy_receipt: Option<DenoiseCopyReceipt>,
    next_denoise_serial: u64,
    pending_material_patches: BTreeMap<usize, [f32; 4]>,
    material_patch_receipt: Option<MaterialPatchReceipt>,
    trace_pipeline: wgpu::ComputePipeline,
    trace_layout: wgpu::BindGroupLayout,
    resolve_shader: wgpu::ShaderModule,
    resolve_layout: wgpu::BindGroupLayout,
    resolve_pipeline: Option<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    width: u32,
    height: u32,
    epoch: u32,
    configuration: Option<(TraceCamera, TraceSettings)>,
    host_view_tag: u64,
    uploaded: u64,
    upload_total: u64,
    pending_upload: Option<UploadReceipt>,
}
impl PathTracer {
    pub fn new(
        domain: Arc<DeviceResources>,
        scene: Arc<PreparedScene>,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        Self::new_with_abi(domain, scene, width, height, TraceAbi::Compact4)
    }
    /// Extended8 is an explicit request. It never silently falls back when the
    /// created device exposes fewer than eight compute storage bindings.
    pub fn new_with_abi(
        domain: Arc<DeviceResources>,
        scene: Arc<PreparedScene>,
        width: u32,
        height: u32,
        abi: TraceAbi,
    ) -> Result<Self, String> {
        let limits = domain.device().limits();
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err("Tracing dimensions must be 1–8192".into());
        }
        if abi == TraceAbi::Extended8 && limits.max_storage_buffers_per_shader_stage < 8 {
            return Err(format!(
                "Extended8 requires eight compute storage buffers; the actual device exposes {}",
                limits.max_storage_buffers_per_shader_stage
            ));
        }
        let capabilities = super::TraceCapabilities::from_device(domain.device());
        if !capabilities.supported {
            return Err(capabilities.reason.expect("unsupported reason"));
        }
        let pixel_bytes = (width as u64)
            .checked_mul(height as u64)
            .and_then(|v| v.checked_mul(std::mem::size_of::<Pixel>() as u64))
            .ok_or("Image size overflow")?;
        if pixel_bytes > limits.max_storage_buffer_binding_size {
            return Err(
                "Accumulation exceeds device storage binding limit; reduce resolution".into(),
            );
        }
        let consumer = domain
            .budget()
            .register_consumer(
                ConsumerKind::Other,
                ConsumerBudgetLimits {
                    max_working_set_bytes: 512 * 1024 * 1024,
                    max_resources: 256,
                },
            )
            .map_err(|e| e.to_string())?;
        let minimum_bytes: &[usize] = match abi {
            TraceAbi::Compact4 => &[288, 16, 16],
            // Triangle, nodes, instances, materials, lights, texture/HDR, BSDF.
            // Runtime arrays still require one full element when lights are empty.
            TraceAbi::Extended8 => &[288, 48, 160, 320, 80, 16, 16],
        };
        let mut scene_buffers = Vec::with_capacity(minimum_bytes.len());
        let mut upload_total = 0u64;
        for (i, &minimum) in minimum_bytes.iter().enumerate() {
            let bytes = scene.gpu_scene_bytes(abi, i);
            let size = bytes.len().max(minimum) as u64;
            if size > limits.max_storage_buffer_binding_size || size > limits.max_buffer_size {
                return Err(format!("Scene buffer {i} exceeds device limits"));
            }
            upload_total = upload_total
                .checked_add(bytes.len() as u64)
                .ok_or("Scene upload byte count overflow")?;
            scene_buffers.push(allocate_buffer(
                &domain,
                &consumer,
                size,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                ResourceClass::Geometry,
                "raytrace scene",
            )?);
        }
        let accumulation = allocate_buffer(
            &domain,
            &consumer,
            pixel_bytes,
            wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            ResourceClass::ViewTarget,
            "raytrace HDR accumulation",
        )?;
        let presentation_front = allocate_buffer(
            &domain,
            &consumer,
            std::mem::size_of::<Pixel>() as u64,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            ResourceClass::ViewTarget,
            "raytrace complete presentation front",
        )?;
        let presentation_back = allocate_buffer(
            &domain,
            &consumer,
            std::mem::size_of::<Pixel>() as u64,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            ResourceClass::ViewTarget,
            "raytrace complete presentation back",
        )?;
        let device = domain.device();
        let mut bindings = vec![buffer_layout(
            0,
            wgpu::ShaderStages::COMPUTE,
            wgpu::BufferBindingType::Uniform,
        )];
        let pixel_binding = scene_buffers.len() as u32 + 1;
        for i in 1..=pixel_binding {
            bindings.push(buffer_layout(
                i,
                wgpu::ShaderStages::COMPUTE,
                wgpu::BufferBindingType::Storage {
                    read_only: i != pixel_binding,
                },
            ));
        }
        let trace_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("raytrace trace layout"),
            entries: &bindings,
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("raytrace trace pipeline layout"),
            bind_group_layouts: &[Some(&trace_layout)],
            immediate_size: 0,
        });
        let [(_, trace_source), (_, resolve_source)] = super::shader_sources_for_abi(abi);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("raytrace integrator"),
            source: wgpu::ShaderSource::Wgsl(trace_source.into()),
        });
        let trace_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("raytrace trace"),
            layout: Some(&layout),
            module: &shader,
            entry_point: Some("trace_main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let resolve_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("raytrace display"),
            source: wgpu::ShaderSource::Wgsl(resolve_source.into()),
        });
        let resolve_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("raytrace display layout"),
            entries: &[
                buffer_layout(
                    0,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::BufferBindingType::Uniform,
                ),
                buffer_layout(
                    1,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::BufferBindingType::Storage { read_only: true },
                ),
            ],
        });
        Ok(Self {
            domain,
            consumer,
            scene,
            actual_abi: abi,
            scene_buffers,
            accumulation,
            presentation_front,
            presentation_back,
            presentation: None,
            pending_publication: None,
            pending_denoise: None,
            denoise_copy_receipt: None,
            next_denoise_serial: 1,
            pending_material_patches: BTreeMap::new(),
            material_patch_receipt: None,
            trace_pipeline,
            trace_layout,
            resolve_shader,
            resolve_layout,
            resolve_pipeline: None,
            width,
            height,
            epoch: 1,
            configuration: None,
            host_view_tag: 0,
            uploaded: 0,
            upload_total,
            pending_upload: None,
        })
    }
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
    pub fn actual_abi(&self) -> TraceAbi {
        self.actual_abi
    }
    /// Immutable scene storage allocations, excluding Pixel and presentation buffers.
    pub fn scene_buffer_count(&self) -> usize {
        self.scene_buffers.len()
    }
    /// Logical payload and requested GPU buffer bytes; excludes driver overhead.
    pub fn scene_buffer_sizes(&self, index: usize) -> Option<(u64, u64)> {
        self.scene_buffers.get(index).map(|buffer| {
            (
                self.scene.gpu_scene_bytes(self.actual_abi, index).len() as u64,
                buffer.buffer.size(),
            )
        })
    }
    /// Compute storage bindings: three/seven read-only scene buffers plus Pixel.
    pub fn storage_buffer_count(&self) -> usize {
        self.scene_buffers.len() + 1
    }
    pub fn epoch(&self) -> u32 {
        self.epoch
    }
    /// Opaque transient Host snapshot identity captured with each published sweep.
    /// Call with a queued reset/material change; it never edits an existing front
    /// and is neither an author revision nor a persistent resource identity.
    pub fn set_host_view_tag(&mut self, tag: u64) {
        self.host_view_tag = tag;
    }
    /// Reuses immutable scene buffers and pipelines. A smaller working image retains capacity.
    /// The previous completed front image stays visible until a new complete sweep is published.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), String> {
        if (width, height) == (self.width, self.height) {
            return Ok(());
        }
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err("Tracing dimensions must be 1–8192".into());
        }
        let bytes = width as u64 * height as u64 * std::mem::size_of::<Pixel>() as u64;
        if bytes
            > self
                .domain
                .device()
                .limits()
                .max_storage_buffer_binding_size
        {
            return Err(
                "Accumulation exceeds device storage binding limit; reduce resolution".into(),
            );
        }
        if bytes > self.accumulation.buffer.size() {
            let replacement = allocate_buffer(
                &self.domain,
                &self.consumer,
                bytes,
                wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_SRC
                    | wgpu::BufferUsages::COPY_DST,
                ResourceClass::ViewTarget,
                "raytrace resized HDR accumulation",
            )?;
            self.accumulation = replacement;
        }
        self.width = width;
        self.height = height;
        self.reset();
        Ok(())
    }
    pub fn has_presentation(&self) -> bool {
        self.presentation.is_some()
    }
    pub fn presentation_size(&self) -> Option<(u32, u32)> {
        self.presentation.map(|p| (p.width, p.height))
    }
    pub fn presented_view(&self) -> Option<PresentedView> {
        self.presentation.map(|p| PresentedView {
            size: (p.width, p.height),
            epoch: p.epoch,
            camera: p.camera,
            settings: p.settings,
            host_view_tag: p.host_view_tag,
        })
    }
    pub fn publication_pending(&self) -> bool {
        self.pending_publication.is_some()
    }
    /// Stops a queued publication from replacing the front image, while still draining its GPU
    /// completion. Working samples remain available for a requested readback or later resume.
    pub fn discard_pending_publication(&mut self) {
        self.pending_denoise = None;
        if let Some(receipt) = &mut self.pending_publication {
            receipt.cancelled = true;
        }
    }
    /// Publishes only GPU-completed whole sweeps. A stale/abandoned copy never changes the front.
    pub fn poll_publication(&mut self) -> bool {
        self.poll_denoise_copy();
        let Some(receipt) = &self.pending_publication else {
            return false;
        };
        let completion = receipt.state.load(Ordering::Acquire);
        if completion == 0 {
            return false;
        }
        let receipt = self.pending_publication.take().unwrap();
        if completion == 1
            && receipt.denoise_serial.is_some_and(|serial| {
                self.pending_denoise
                    .as_ref()
                    .is_some_and(|upload| upload.serial == serial)
            })
        {
            self.pending_denoise = None;
        }
        if completion != 1
            || receipt.cancelled
            || receipt.metadata.epoch != self.epoch
            || (receipt.metadata.width, receipt.metadata.height) != (self.width, self.height)
        {
            return false;
        }
        std::mem::swap(&mut self.presentation_front, &mut self.presentation_back);
        self.presentation = Some(receipt.metadata);
        true
    }
    /// Hosts call this only after encoding an entire sweep for one camera/settings/size epoch.
    /// Copy and sampling share queue order; the front swaps only after the actual copy completes.
    /// Returns false while an earlier publication is in flight, without discarding its receipt.
    pub fn encode_publish(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
    ) -> Result<bool, String> {
        // Explicit raw presentation wins over queued derived pixels. A prior GPU copy must
        // still finish/abandon before its shared back buffer can be reused.
        self.retire_denoise();
        if !self.poll_denoise_copy() {
            return Ok(false);
        }
        if self.pending_publication.is_some() {
            return Ok(false);
        }
        let Some((camera, settings)) = self.configuration else {
            return Ok(false);
        };
        if !pins.belongs_to(self.domain.budget()) {
            return Err("Raytrace frame belongs to another device".into());
        }
        let bytes = self.width as u64 * self.height as u64 * std::mem::size_of::<Pixel>() as u64;
        if self.presentation_back.buffer.size() < bytes {
            self.presentation_back = allocate_buffer(
                &self.domain,
                &self.consumer,
                bytes,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                ResourceClass::ViewTarget,
                "raytrace resized presentation back",
            )?;
        }
        pins.retain_resource(&self.accumulation.lease)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&self.presentation_back.lease)
            .map_err(|e| e.to_string())?;
        encoder.copy_buffer_to_buffer(
            &self.accumulation.buffer,
            0,
            &self.presentation_back.buffer,
            0,
            bytes,
        );
        let state = Arc::new(std::sync::atomic::AtomicU8::new(0));
        let guard = UploadGuard(state.clone());
        encoder.on_submitted_work_done(move || {
            guard.0.store(1, Ordering::Release);
        });
        self.pending_publication = Some(PublicationReceipt {
            metadata: PresentationMetadata {
                width: self.width,
                height: self.height,
                epoch: self.epoch,
                debug_mode: settings.debug_mode,
                background_mode: settings.background_mode,
                camera,
                settings,
                host_view_tag: self.host_view_tag,
            },
            state,
            cancelled: false,
            denoise_serial: None,
        });
        Ok(true)
    }
    /// Invalidates pixels lazily in the shader. A dropped encoder cannot lose a required clear.
    pub fn reset(&mut self) {
        self.retire_denoise();
        self.epoch = self.epoch.checked_add(1).expect("raytrace epoch exhausted");
        self.configuration = None;
    }
    pub fn preparation_progress(&self) -> (u64, u64) {
        (self.uploaded, self.upload_total)
    }
    fn retire_denoise(&mut self) {
        self.pending_denoise = None;
        if let Some(receipt) = &mut self.pending_publication
            && receipt.denoise_serial.is_some()
        {
            receipt.cancelled = true;
        }
    }
    /// The composition root additionally checks its scene generation and snapshot serial.
    /// Pixel validation/packing is deferred to bounded chunks, not a whole-image UI-thread pass.
    pub fn queue_denoised_image(&mut self, image: Arc<TraceImage>) -> Result<(), String> {
        let Some((_, settings)) = self.configuration else {
            return Err("No current tracing snapshot accepts a denoised image".into());
        };
        let count = self.width as usize * self.height as usize;
        if image.epoch != self.epoch
            || (image.width, image.height) != (self.width, self.height)
            || image.debug_mode != settings.debug_mode
            || image.debug_mode != 0
            || image.background_mode != settings.background_mode
            || image.shadow_catcher.is_some() != settings.shadow_catcher.is_some()
            || image
                .shadow_catcher
                .as_ref()
                .is_some_and(|v| v.len() != count)
            || image.albedo.as_ref().is_some_and(|v| v.len() != count)
            || image.normals.as_ref().is_some_and(|v| v.len() != count)
            || image.pixels.len() != count
            || image.samples.len() != count
            || image.invalid_samples != 0
        {
            return Err(
                "Denoised image is stale, incomplete, diagnostic, or belongs to another target"
                    .into(),
            );
        }
        let serial = self.next_denoise_serial;
        self.next_denoise_serial = serial
            .checked_add(1)
            .ok_or("Denoised image serial exhausted")?;
        self.retire_denoise();
        self.pending_denoise = Some(DenoiseUpload {
            image,
            serial,
            uploaded_pixels: 0,
        });
        Ok(())
    }
    pub fn has_pending_denoise(&self) -> bool {
        self.pending_denoise.is_some()
            || self.denoise_copy_receipt.is_some()
            || self
                .pending_publication
                .as_ref()
                .is_some_and(|p| p.denoise_serial.is_some())
    }
    fn poll_denoise_copy(&mut self) -> bool {
        let Some(receipt) = &self.denoise_copy_receipt else {
            return true;
        };
        let completion = receipt.state.load(Ordering::Acquire);
        if completion == 0 {
            return false;
        }
        let receipt = self.denoise_copy_receipt.take().unwrap();
        if completion == 1
            && let Some(upload) = &mut self.pending_denoise
            && upload.serial == receipt.serial
            && upload.image.epoch == self.epoch
        {
            upload.uploaded_pixels = receipt.end_pixel;
        }
        true
    }
    /// Uploads at most 4 MiB of derived HDR pixels to the unpublished back buffer. True means
    /// the final copy and publication receipt were encoded; only poll_publication swaps front.
    /// False may mean bounded progress or waiting for an earlier owned encoder to drain.
    pub fn encode_denoised_image(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
    ) -> Result<bool, String> {
        self.encode_denoised_image_with_admission(encoder, pins, budget, |_| Ok(()))
    }
    /// Admit the temporary Rust upload array before packing. The local guard
    /// outlives that array; staging/targets retain their existing GPU leases.
    pub fn encode_denoised_image_with_admission<G>(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
        admit: impl FnOnce(usize) -> Result<G, String>,
    ) -> Result<bool, String> {
        if !self.poll_denoise_copy() || self.pending_publication.is_some() {
            return Ok(false);
        }
        let Some(upload) = &self.pending_denoise else {
            return Ok(false);
        };
        if upload.image.epoch != self.epoch
            || (upload.image.width, upload.image.height) != (self.width, self.height)
        {
            self.retire_denoise();
            return Ok(false);
        }
        if !pins.belongs_to(self.domain.budget()) {
            return Err("Raytrace frame belongs to another device".into());
        }
        let total_pixels = upload.image.pixels.len();
        let first_pixel = upload.uploaded_pixels;
        let count = ((budget
            .upload_remaining()
            .min(budget.cpu_prepare_remaining())
            .min(4 * 1024 * 1024)
            / std::mem::size_of::<Pixel>() as u64) as usize)
            .min(total_pixels - first_pixel);
        if count == 0 {
            return Ok(false);
        }
        let image = upload.image.clone();
        let serial = upload.serial;
        let _admission = admit(
            count
                .checked_mul(std::mem::size_of::<Pixel>())
                .and_then(|n| n.checked_add(std::mem::size_of::<Vec<Pixel>>()))
                .ok_or("denoised upload layout overflow")?,
        )?;
        let mut packed = Vec::new();
        packed
            .try_reserve_exact(count)
            .map_err(|_| "denoised upload allocation failed")?;
        for index in first_pixel..first_pixel + count {
            let mean = image.pixels[index];
            let samples = image.samples[index];
            if samples == 0
                || samples > 16_777_216
                || mean.iter().any(|v| !v.is_finite() || *v < 0.0)
                || mean[3] > 1.000001
            {
                self.retire_denoise();
                return Err("Denoised HDR chunk contains invalid pixels or sample counts".into());
            }
            let sum = [
                mean[0] * samples as f32,
                mean[1] * samples as f32,
                mean[2] * samples as f32,
                mean[3].min(1.0) * samples as f32,
            ];
            if sum.iter().any(|v| !v.is_finite()) {
                self.retire_denoise();
                return Err("Denoised HDR accumulation overflow".into());
            }
            let catcher = image.shadow_catcher.as_ref().map_or([0.; 3], |v| v[index]);
            if let Err(error) = validate_catcher_mean(catcher, mean[3]) {
                self.retire_denoise();
                return Err(error.into());
            }
            let catcher = [
                catcher[0] * samples as f32,
                catcher[1] * samples as f32,
                catcher[2] * samples as f32,
                0.,
            ];
            if catcher.iter().any(|v| !v.is_finite()) {
                self.retire_denoise();
                return Err("shadow receiver accumulation overflow".into());
            }
            let albedo = image.albedo.as_ref().map_or([0.; 3], |v| v[index]);
            let normal = image.normals.as_ref().map_or([0.; 3], |v| v[index]);
            // Presentation uploads preserve raw guide means; the exact object-only
            // guide coverage remains in working accumulation, which owns readback.
            let guide_coverage = if image.background_mode == 0 {
                1.
            } else {
                mean[3].min(1.)
            };
            if let Err(error) = validate_guide_mean(albedo, normal, guide_coverage) {
                self.retire_denoise();
                return Err(error.into());
            }
            let albedo = [
                albedo[0] * samples as f32,
                albedo[1] * samples as f32,
                albedo[2] * samples as f32,
                guide_coverage * samples as f32,
            ];
            let normal = [
                normal[0] * samples as f32,
                normal[1] * samples as f32,
                normal[2] * samples as f32,
                0.,
            ];
            packed.push(Pixel {
                albedo,
                normal,
                catcher,
                sum,
                count: [samples, self.epoch, 0, 0],
            });
        }
        let total_bytes = total_pixels as u64 * std::mem::size_of::<Pixel>() as u64;
        if self.presentation_back.buffer.size() < total_bytes {
            self.presentation_back = allocate_buffer(
                &self.domain,
                &self.consumer,
                total_bytes,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                ResourceClass::ViewTarget,
                "raytrace denoised presentation back",
            )?;
        }
        let bytes = bytemuck::cast_slice(&packed);
        budget
            .reserve_dynamic_upload(bytes.len() as u64)
            .map_err(|e| e.to_string())?;
        budget
            .report_cpu_prepared(bytes.len() as u64)
            .map_err(|e| e.to_string())?;
        let allocation = lease(
            &self.domain,
            &self.consumer,
            ResourceClass::Upload,
            bytes.len() as u64,
        )?;
        let staging = self
            .domain
            .device()
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("raytrace denoised HDR chunk"),
                contents: bytes,
                usage: wgpu::BufferUsages::COPY_SRC,
            });
        pins.retain_resource(&allocation)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&self.presentation_back.lease)
            .map_err(|e| e.to_string())?;
        encoder.copy_buffer_to_buffer(
            &staging,
            0,
            &self.presentation_back.buffer,
            first_pixel as u64 * std::mem::size_of::<Pixel>() as u64,
            bytes.len() as u64,
        );
        let state = Arc::new(std::sync::atomic::AtomicU8::new(0));
        let guard = UploadGuard(state.clone());
        encoder.on_submitted_work_done(move || {
            guard.0.store(1, Ordering::Release);
        });
        let end_pixel = first_pixel + count;
        self.denoise_copy_receipt = Some(DenoiseCopyReceipt {
            serial,
            end_pixel,
            state: state.clone(),
        });
        let finished = end_pixel == total_pixels;
        if finished {
            let (camera, settings) = self
                .configuration
                .ok_or("No current denoised view configuration")?;
            self.pending_publication = Some(PublicationReceipt {
                metadata: PresentationMetadata {
                    width: image.width,
                    height: image.height,
                    epoch: image.epoch,
                    debug_mode: image.debug_mode,
                    background_mode: image.background_mode,
                    camera,
                    settings,
                    host_view_tag: self.host_view_tag,
                },
                state,
                cancelled: false,
                denoise_serial: Some(serial),
            });
        }
        Ok(finished)
    }
    /// Coalesces scratch preview MR edits. The host resets sampling once for its accepted draft.
    /// Normal scale, alpha cutoff, emission, geometry, BVH and immutable resources stay intact.
    pub fn queue_material_factors(&mut self, updates: &[(usize, f32, f32)]) -> Result<(), String> {
        for &(index, metallic, roughness) in updates {
            if index >= self.scene.materials.len()
                || !metallic.is_finite()
                || !roughness.is_finite()
                || !(0.0..=1.0).contains(&metallic)
                || !(0.0..=1.0).contains(&roughness)
            {
                return Err(
                    "Material preview factors require a valid index and finite 0–1 values".into(),
                );
            }
        }
        for &(index, metallic, roughness) in updates {
            let mut factors = self.scene.materials[index].factors;
            factors[0] = metallic;
            factors[1] = roughness;
            self.pending_material_patches.insert(index, factors);
        }
        Ok(())
    }
    fn encode_material_patches(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
    ) -> Result<bool, String> {
        if let Some(receipt) = &self.material_patch_receipt {
            match receipt.state.load(Ordering::Acquire) {
                0 => return Ok(false),
                1 => {
                    for (index, factors) in &receipt.patches {
                        // A queued newer slider value survives an older successful completion.
                        if self.pending_material_patches.get(index) == Some(factors) {
                            self.pending_material_patches.remove(index);
                        }
                    }
                }
                _ => {} // An abandoned encoder did not apply its copies; retain latest requests.
            }
            self.material_patch_receipt = None;
        }
        if self.pending_material_patches.is_empty() {
            return Ok(true);
        }
        let count = ((budget
            .upload_remaining()
            .min(budget.cpu_prepare_remaining())
            / 16) as usize)
            .min(self.pending_material_patches.len());
        if count == 0 {
            return Ok(false);
        }
        let patches: Vec<_> = self
            .pending_material_patches
            .iter()
            .take(count)
            .map(|(&index, &factors)| (index, factors))
            .collect();
        let values: Vec<_> = patches.iter().map(|(_, factors)| *factors).collect();
        let bytes = bytemuck::cast_slice(&values);
        budget
            .reserve_dynamic_upload(bytes.len() as u64)
            .map_err(|e| e.to_string())?;
        budget
            .report_cpu_prepared(bytes.len() as u64)
            .map_err(|e| e.to_string())?;
        let allocation = lease(
            &self.domain,
            &self.consumer,
            ResourceClass::Upload,
            bytes.len() as u64,
        )?;
        let staging = self
            .domain
            .device()
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("raytrace coalesced material factors"),
                contents: bytes,
                usage: wgpu::BufferUsages::COPY_SRC,
            });
        pins.retain_resource(&allocation)
            .map_err(|e| e.to_string())?;
        for (source, (index, _)) in patches.iter().enumerate() {
            let (buffer_index, destination) = match self.actual_abi {
                TraceAbi::Compact4 => (
                    1,
                    16 * (self.scene.record_offsets[2] as u64 + *index as u64 * 20 + 2),
                ),
                TraceAbi::Extended8 => (3, *index as u64 * 320 + 32),
            };
            encoder.copy_buffer_to_buffer(
                &staging,
                source as u64 * 16,
                &self.scene_buffers[buffer_index].buffer,
                destination,
                16,
            );
        }
        let state = Arc::new(std::sync::atomic::AtomicU8::new(0));
        let guard = UploadGuard(state.clone());
        encoder.on_submitted_work_done(move || {
            guard.0.store(1, Ordering::Release);
        });
        let all_encoded = count == self.pending_material_patches.len();
        self.material_patch_receipt = Some(MaterialPatchReceipt { patches, state });
        Ok(all_encoded)
    }
    pub fn device_resources(&self) -> &Arc<DeviceResources> {
        &self.domain
    }
    fn pin(&self, pins: &mut FramePins) -> Result<(), String> {
        if !pins.belongs_to(self.domain.budget()) {
            return Err("Raytrace frame belongs to another device".into());
        }
        for b in &self.scene_buffers {
            pins.retain_resource(&b.lease).map_err(|e| e.to_string())?;
        }
        pins.retain_resource(&self.accumulation.lease)
            .map_err(|e| e.to_string())
    }
    fn advance_upload(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
    ) -> Result<bool, String> {
        if let Some(receipt) = &self.pending_upload {
            match receipt.state.load(Ordering::Acquire) {
                0 => return Ok(false),
                1 => self.uploaded = receipt.end,
                _ => {}
            }
            self.pending_upload = None;
        }
        if self.uploaded == self.upload_total {
            return Ok(true);
        }
        let mut allowed = budget
            .upload_remaining()
            .min(budget.cpu_prepare_remaining())
            .min(4 * 1024 * 1024)
            & !3;
        if allowed == 0 {
            return Ok(false);
        }
        let mut offset = self.uploaded;
        let mut base = 0;
        for i in 0..self.scene_buffers.len() {
            let source = self.scene.gpu_scene_bytes(self.actual_abi, i);
            let size = source.len() as u64;
            if offset < base + size && allowed > 0 {
                let local = offset.saturating_sub(base);
                let count = (size - local).min(allowed) & !3;
                if count == 0 {
                    break;
                }
                budget
                    .reserve_dynamic_upload(count)
                    .map_err(|e| e.to_string())?;
                budget
                    .report_cpu_prepared(count)
                    .map_err(|e| e.to_string())?;
                let staging_lease =
                    lease(&self.domain, &self.consumer, ResourceClass::Upload, count)?;
                let staging =
                    self.domain
                        .device()
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("raytrace upload chunk"),
                            contents: &source[local as usize..(local + count) as usize],
                            usage: wgpu::BufferUsages::COPY_SRC,
                        });
                pins.retain_resource(&staging_lease)
                    .map_err(|e| e.to_string())?;
                encoder.copy_buffer_to_buffer(
                    &staging,
                    0,
                    &self.scene_buffers[i].buffer,
                    local,
                    count,
                );
                offset += count;
                allowed -= count;
            }
            base += size;
        }
        if offset > self.uploaded {
            let state = Arc::new(std::sync::atomic::AtomicU8::new(0));
            let guard = UploadGuard(state.clone());
            encoder.on_submitted_work_done(move || {
                guard.0.store(1, Ordering::Release);
            });
            self.pending_upload = Some(UploadReceipt { end: offset, state });
        }
        Ok(false)
    }
    /// Returns false when only upload preparation progressed. Hosts do not advance the tile then.
    pub fn encode_batch(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
        camera: TraceCamera,
        settings: TraceSettings,
        tile: TraceTile,
    ) -> Result<bool, String> {
        let effective_environment = self.scene.env_intensity * settings.environment_intensity;
        if !effective_environment.is_finite()
            || !(self.scene.env_radiance_max * effective_environment).is_finite()
        {
            return Err("Environment multiplier overflows effective HDR radiance".into());
        }
        let rot = self.scene.env_rotation + settings.environment_rotation;
        if !rot.is_finite() {
            return Err("Environment rotation sum is non-finite".into());
        }
        self.pin(pins)?;
        if !self.advance_upload(encoder, pins, budget)? {
            return Ok(false);
        }
        if !self.encode_material_patches(encoder, pins, budget)? {
            return Ok(false);
        }
        if tile.count == 0
            || tile.start >= self.width * self.height
            || tile.count > self.width * self.height - tile.start
            || tile.count > 1_048_576
        {
            return Err("Invalid or oversized trace tile".into());
        }
        if tile.count.div_ceil(64)
            > self
                .domain
                .device()
                .limits()
                .max_compute_workgroups_per_dimension
        {
            return Err("Trace tile exceeds dispatch limit".into());
        }
        if settings
            .shadow_catcher
            .is_some_and(|v| v.validate().is_err())
            || (settings.shadow_catcher.is_some() && settings.background_mode == 0)
            || settings
                .grounded_background
                .is_some_and(|d| d.validate().is_err())
            || settings.max_bounces == 0
            || settings.max_bounces > 32
            || settings.diffuse_bounces > 32
            || settings.glossy_bounces > 32
            || settings.roulette_start > 32
            || !settings.environment_rotation.is_finite()
            || !settings.environment_intensity.is_finite()
            || settings.environment_intensity < 0.0
            || settings.debug_mode > 2
            || settings.background_mode > 4
        {
            return Err("Invalid tracing settings".into());
        }
        let camera_frame = super::camera::frame(camera, self.width, self.height)?;
        if self.configuration != Some((camera, settings)) {
            if self.configuration.is_some() {
                self.reset();
            }
            self.configuration = Some((camera, settings));
        }
        let forward = camera_frame.forward;
        let right = camera_frame.right;
        let up = camera_frame.up;
        let extent = self
            .scene
            .bounds_max
            .iter()
            .zip(self.scene.bounds_min)
            .map(|(a, b)| (a - b).abs())
            .fold(0f32, f32::max);
        let uniform = TraceUniform {
            origin: [
                camera.position[0],
                camera.position[1],
                camera.position[2],
                f32::from(camera_frame.orthographic),
            ],
            right: [right[0], right[1], right[2], camera.near],
            up: [up[0], up[1], up[2], camera.far.unwrap_or(0.)],
            forward: [forward[0], forward[1], forward[2], extent.max(1e-6)],
            image: [self.width, self.height, tile.start, tile.count],
            settings: [
                settings.seed,
                settings.max_bounces,
                settings.diffuse_bounces,
                settings.glossy_bounces,
            ],
            misc: [
                settings.roulette_start,
                self.scene.tlas_root,
                self.scene.lights.len() as u32,
                self.scene.instances.len() as u32,
            ],
            env: [
                self.scene.env_offset,
                self.scene.env_width,
                self.scene.env_height,
                self.scene.bsdf_table_offset(self.actual_abi),
            ],
            environment: [
                rot.cos(),
                rot.sin(),
                effective_environment,
                // Scene-relative floor; a fixed metre epsilon would erase valid tiny scenes.
                (extent * 1e-6).max(1e-20),
            ],
            state: [
                self.epoch,
                self.scene
                    .lights
                    .iter()
                    .position(|light| light.meta[0] == 4)
                    .unwrap_or(self.scene.lights.len()) as u32,
                settings.debug_mode,
                settings.background_mode,
            ],
            record_offsets: self.scene.record_offsets,
            light_power: [
                self.scene.light_power[0],
                self.scene.light_power[1],
                settings.environment_intensity,
                0.,
            ],
            sampling: [
                match settings.sampling {
                    cell_3d::render_recipe::RecipeSampling::CounterHash => 0,
                    cell_3d::render_recipe::RecipeSampling::Sobol4 => 1,
                },
                match settings.normal_filter {
                    cell_3d::render_recipe::RecipeNormalFilter::Renormalize => 0,
                    cell_3d::render_recipe::RecipeNormalFilter::UnitMeanVmfGgx => 1,
                },
                match settings.mask_filter {
                    cell_3d::render_recipe::RecipeMaskFilter::MipThreshold => 0,
                    cell_3d::render_recipe::RecipeMaskFilter::PrimaryBase => 1,
                },
                0,
            ],
            catcher: settings
                .shadow_catcher
                .map_or([0.; 4], |v| [v.ground_height, 1., 0., 0.]),
            grounded_dome: settings
                .grounded_background
                .map_or([0.; 4], |d| d.uniforms()[0]),
            grounded_center: settings
                .grounded_background
                .map_or([0.; 4], |d| d.uniforms()[1]),
        };
        if budget.upload_remaining() < std::mem::size_of::<TraceUniform>() as u64 {
            return Ok(false);
        }
        let uniform = self.uniform(bytemuck::bytes_of(&uniform), pins, budget)?;
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }];
        for (i, b) in self.scene_buffers.iter().enumerate() {
            entries.push(wgpu::BindGroupEntry {
                binding: i as u32 + 1,
                resource: b.buffer.as_entire_binding(),
            });
        }
        entries.push(wgpu::BindGroupEntry {
            binding: self.scene_buffers.len() as u32 + 1,
            resource: self.accumulation.buffer.as_entire_binding(),
        });
        let group = self
            .domain
            .device()
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("raytrace dispatch"),
                layout: &self.trace_layout,
                entries: &entries,
            });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("raytrace tile"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.trace_pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(tile.count.div_ceil(64), 1, 1);
        Ok(true)
    }
    fn uniform(
        &self,
        bytes: &[u8],
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
    ) -> Result<wgpu::Buffer, String> {
        budget
            .reserve_dynamic_upload(bytes.len() as u64)
            .map_err(|e| e.to_string())?;
        let allocation = lease(
            &self.domain,
            &self.consumer,
            ResourceClass::Upload,
            bytes.len() as u64,
        )?;
        let buffer = self
            .domain
            .device()
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("raytrace immutable frame parameters"),
                contents: bytes,
                usage: wgpu::BufferUsages::UNIFORM,
            });
        pins.retain_resource(&allocation)
            .map_err(|e| e.to_string())?;
        Ok(buffer)
    }
    /// Resolves to a host-provided display target; no queue submission or surface access.
    pub fn encode_resolve(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
        target: TraceResolveTarget<'_>,
        exposure: f32,
    ) -> Result<(), String> {
        self.encode_resolve_profile(
            encoder,
            pins,
            budget,
            target,
            exposure,
            RecipeDisplayProfile::default(),
        )
    }
    /// Re-resolve the published HDR front using an output-only display policy.
    pub fn encode_resolve_profile(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
        target: TraceResolveTarget<'_>,
        exposure: f32,
        profile: RecipeDisplayProfile,
    ) -> Result<(), String> {
        let TraceResolveTarget {
            view: target,
            format,
            size: output_size,
        } = target;
        let gain = crate::display::exposure_gain(exposure)?;
        if output_size.0 == 0 || output_size.1 == 0 {
            return Err("Display target dimensions must be nonzero".into());
        }
        if !pins.belongs_to(self.domain.budget()) {
            return Err("Raytrace frame belongs to another device".into());
        }
        pins.retain_resource(&self.presentation_front.lease)
            .map_err(|e| e.to_string())?;
        let device = self.domain.device();
        if self.resolve_pipeline.as_ref().is_none_or(|p| p.0 != format) {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("raytrace resolve pipeline layout"),
                bind_group_layouts: &[Some(&self.resolve_layout)],
                immediate_size: 0,
            });
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("raytrace resolve"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &self.resolve_shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.resolve_shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            });
            self.resolve_pipeline = Some((format, pipeline));
        }
        let front = self.presentation.unwrap_or(PresentationMetadata {
            width: self.width,
            height: self.height,
            epoch: 0,
            debug_mode: 0,
            background_mode: 0,
            camera: TraceCamera::default(),
            settings: TraceSettings::default(),
            host_view_tag: 0,
        });
        let params = DisplayUniform {
            image: [
                front.width,
                front.height,
                front.epoch,
                u32::from(self.presentation.is_some()),
            ],
            display: [
                gain,
                front.debug_mode as f32,
                front.background_mode as f32,
                crate::display::profile_index(profile) as f32,
            ],
            output: [output_size.0, output_size.1, 0, 0],
        };
        let uniform = self.uniform(bytemuck::bytes_of(&params), pins, budget)?;
        let group = self
            .domain
            .device()
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("raytrace resolve bindings"),
                layout: &self.resolve_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: self.presentation_front.buffer.as_entire_binding(),
                    },
                ],
            });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("raytrace display"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.resolve_pipeline.as_ref().unwrap().1);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
        Ok(())
    }
    pub fn encode_readback(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
    ) -> Result<ReadbackTicket, String> {
        self.pin(pins)?;
        let size = self.width as u64 * self.height as u64 * std::mem::size_of::<Pixel>() as u64;
        let buffer = allocate_buffer(
            &self.domain,
            &self.consumer,
            size,
            wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            ResourceClass::Readback,
            "raytrace readback",
        )?;
        pins.retain_resource(&buffer.lease)
            .map_err(|e| e.to_string())?;
        let result = Arc::new(Mutex::new(None));
        let signal = GpuReadbackSignal::new();
        budget
            .register_readback(signal.clone())
            .map_err(|e| e.to_string())?;
        encoder.copy_buffer_to_buffer(&self.accumulation.buffer, 0, &buffer.buffer, 0, size);
        let guard = MapGuard {
            result: result.clone(),
            signal: signal.clone(),
            finished: false,
        };
        encoder.map_buffer_on_submit(&buffer.buffer, wgpu::MapMode::Read, .., move |r| {
            guard.finish(r.map_err(|e| e.to_string()))
        });
        Ok(ReadbackTicket {
            buffer: buffer.buffer,
            result,
            signal,
            _lease: buffer.lease,
            width: self.width,
            height: self.height,
            consumed: false,
            generation: NEXT_READBACK.fetch_add(1, Ordering::Relaxed),
            epoch: self.epoch,
            debug_mode: self.configuration.map_or(0, |(_, s)| s.debug_mode),
            background_mode: self.configuration.map_or(0, |(_, s)| s.background_mode),
            shadow_catcher: self
                .configuration
                .is_some_and(|(_, s)| s.shadow_catcher.is_some()),
        })
    }
}
fn allocate_buffer(
    domain: &DeviceResources,
    consumer: &ConsumerLease,
    size: u64,
    usage: wgpu::BufferUsages,
    class: ResourceClass,
    label: &str,
) -> Result<ManagedBuffer, String> {
    if size > domain.device().limits().max_buffer_size {
        return Err("GPU buffer exceeds device limit".into());
    }
    let allocation = lease(domain, consumer, class, size)?;
    let buffer = domain.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage,
        mapped_at_creation: false,
    });
    Ok(ManagedBuffer {
        buffer,
        lease: allocation,
    })
}
fn buffer_layout(
    binding: u32,
    visibility: wgpu::ShaderStages,
    ty: wgpu::BufferBindingType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}
