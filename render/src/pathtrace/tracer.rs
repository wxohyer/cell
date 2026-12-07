//! Window-independent progressive GPU path tracer, accumulation targets, real-time HDR resolve,
//! and chunked CPU snapshot readback (`TraceImage`).
use super::{
    TraceAbi,
    input::TraceCamera,
    job::StaticRecipeProfile,
    lut::SharedTraceLuts,
    pipelines::{PipelineCache, TracePipelinePreparation, TraceTransportSpecialization},
    prepare::{
        GPU_INSTANCE_VEC4_STRIDE, GPU_MATERIAL_VEC4_STRIDE, InstanceRefitCandidate, PreparedScene,
        assemble_mat_light_stream,
    },
};
use crate::core::{
    device_resources::DeviceResources,
    frame_resources::{FrameResourceBudget, GpuReadbackSignal},
    resource_budget::{
        ConsumerBudgetLimits, ConsumerKind, ConsumerLease, FramePins, PhysicalKey, ResourceClass,
        ResourceInfo, ResourceLease,
    },
};
use bytemuck::{Pod, Zeroable};
use cell_3d::render_recipe::{
    RecipeDisplayProfile, RecipeMaskFilter, RecipeNormalFilter, RecipeSampling,
};
use std::collections::BTreeMap;
use std::mem::size_of;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU8, AtomicU64, Ordering},
};
use wgpu::util::DeviceExt;

pub const HISTORICAL_PIXEL_BYTES: usize = 80;
pub const ACCUMULATION_PIXEL_BYTES: usize = 96;
pub const PRESENTATION_PIXEL_BYTES: usize = 32;
pub const SNAPSHOT_RECORD_BYTES: usize = 64;
pub const SNAPSHOT_CHUNK_PIXELS: u32 = 131_072; // 8 MiB per readback chunk max

static NEXT_RESOURCE: AtomicU64 = AtomicU64::new(1);
static NEXT_TRACER_IDENTITY: AtomicU64 = AtomicU64::new(1);

fn lease(
    domain: &DeviceResources,
    consumer: &ConsumerLease,
    class: ResourceClass,
    bytes: u64,
) -> Result<ResourceLease, String> {
    let id = NEXT_RESOURCE.fetch_add(1, Ordering::Relaxed);
    let mut digest = [0u8; 32];
    digest[..8].copy_from_slice(&id.to_le_bytes());
    let mut representation = [0u8; 32];
    let tag = b"cell.pathtrace.resource.v3";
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TraceDiagnosticSummary {
    observed_bits: u32,
}

impl TraceDiagnosticSummary {
    pub const QUERY: u32 = 1 << 0;
    pub const BSDF: u32 = 1 << 1;
    const KNOWN_MASK: u32 = Self::QUERY | Self::BSDF;

    pub fn bits(&self) -> u32 {
        self.observed_bits
    }

    pub fn known_bits(&self) -> u32 {
        self.observed_bits & Self::KNOWN_MASK
    }

    pub fn unknown_bits(&self) -> u32 {
        self.observed_bits & !Self::KNOWN_MASK
    }

    pub fn include_observed(&mut self, bits: u32) {
        self.observed_bits |= bits;
    }

    pub fn validate(&self, invalid_samples: u64) -> Result<(), String> {
        if self.unknown_bits() != 0 {
            return Err("Trace diagnostic summary contains unknown bit flags".into());
        }
        if invalid_samples != 0 {
            return Err(format!(
                "Trace image recorded {invalid_samples} invalid samples (flags=0x{:x})",
                self.observed_bits
            ));
        }
        Ok(())
    }
}

/// Real-time GPU guide-guided À-Trous wavelet denoiser strength.
/// Operates non-destructively on the accumulated HDR radiance, albedo, and normal guides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GpuDenoiseMode {
    #[default]
    Off,
    Light,
    Standard,
    Strong,
}

impl GpuDenoiseMode {
    fn steps(self) -> &'static [u32] {
        match self {
            Self::Off => &[],
            Self::Light => &[1, 2, 4],
            Self::Standard => &[1, 2, 4, 8],
            Self::Strong => &[1, 2, 4, 8, 16],
        }
    }

    /// `(sigma_luma, phi_normal, sigma_albedo, blend_strength)`
    fn weights(self) -> [f32; 4] {
        match self {
            Self::Off => [0.0, 64.0, 0.25, 0.0],
            Self::Light => [1.6, 96.0, 0.20, 0.78],
            Self::Standard => [2.6, 72.0, 0.25, 0.96],
            Self::Strong => [4.0, 48.0, 0.35, 1.0],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TraceSettings {
    pub mask_filter: RecipeMaskFilter,
    pub normal_filter: RecipeNormalFilter,
    pub sampling: RecipeSampling,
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
    /// Secondary-bounce glossy roughness regularization (`0.0` = off, `0.0..=1.0`), matching
    /// `three-gpu-pathtracer`'s `filterGlossyFactor` to suppress specular-diffuse-specular fireflies.
    pub filter_glossy: f32,
    /// Direct path contribution clamp (`0.0` = disabled), matching `three-gpu-pathtracer`'s `clampDirect`.
    pub clamp_direct: f32,
    /// Indirect path contribution clamp (`0.0` = disabled), matching `three-gpu-pathtracer`'s `clampIndirect`.
    pub clamp_indirect: f32,
}

impl Default for TraceSettings {
    fn default() -> Self {
        Self {
            mask_filter: RecipeMaskFilter::default(),
            normal_filter: RecipeNormalFilter::default(),
            sampling: RecipeSampling::CounterHash,
            shadow_catcher: None,
            grounded_background: None,
            seed: 1,
            max_bounces: 6,
            diffuse_bounces: 4,
            glossy_bounces: 4,
            roulette_start: 3,
            environment_rotation: 0.0,
            environment_intensity: 1.0,
            debug_mode: 0,
            background_mode: 0,
            filter_glossy: 0.5,
            clamp_direct: 0.0,
            clamp_indirect: 10.0,
        }
    }
}

pub(super) fn validate_settings(settings: TraceSettings) -> Result<(), String> {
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
        || !settings.filter_glossy.is_finite()
        || !(0.0..=1.0).contains(&settings.filter_glossy)
        || !settings.clamp_direct.is_finite()
        || settings.clamp_direct < 0.0
        || !settings.clamp_indirect.is_finite()
        || settings.clamp_indirect < 0.0
    {
        return Err("Invalid tracing settings".into());
    }
    Ok(())
}

/// Validates tracing settings against a prepared scene. The unified megakernel supports
/// all material closures (Clearcoat, Sheen, Transmission, Volume, Subsurface, Anisotropy, Alpha)
/// under arbitrary bounce budgets, diagnostic modes, grounded domes, and shadow catchers.
pub fn validate_scene_settings(
    _scene: &PreparedScene,
    settings: TraceSettings,
) -> Result<(), String> {
    validate_settings(settings)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceTile {
    pub start: u32,
    pub count: u32,
}

pub struct TraceResolveTarget<'a> {
    pub view: &'a wgpu::TextureView,
    pub format: wgpu::TextureFormat,
    pub size: (u32, u32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PresentedView {
    pub size: (u32, u32),
    pub epoch: u32,
    pub camera: TraceCamera,
    pub settings: TraceSettings,
    pub host_view_tag: u64,
}

#[derive(Clone, Debug)]
pub struct TraceImage {
    pub width: u32,
    pub height: u32,
    pub epoch: u32,
    pub pixels: Vec<[f32; 4]>,
    pub albedo: Option<Vec<[f32; 3]>>,
    pub shadow_catcher: Option<Vec<[f32; 3]>>,
    pub normals: Option<Vec<[f32; 3]>>,
    pub samples: Vec<u32>,
    pub invalid_samples: u64,
    pub diagnostics: TraceDiagnosticSummary,
    pub debug_mode: u32,
    pub background_mode: u32,
}

impl TraceImage {
    pub fn validate_diagnostics(&self) -> Result<(), String> {
        self.diagnostics.validate(self.invalid_samples)
    }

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
            .and_then(|n| n.checked_add(size_of::<Self>()))
            .ok_or("CPU image layout overflow".into())
    }

    pub fn retained_layout_bytes(&self) -> Result<usize, String> {
        self.layout_bytes(true)
    }

    pub fn cloned_layout_bytes(&self) -> Result<usize, String> {
        self.layout_bytes(false)
    }

    fn layout_bytes(&self, retained: bool) -> Result<usize, String> {
        fn slots<T>(v: &Vec<T>, retained: bool) -> Result<usize, String> {
            (if retained { v.capacity() } else { v.len() })
                .checked_mul(size_of::<T>())
                .ok_or("CPU image layout overflow".into())
        }
        let mut n = size_of::<Self>();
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

    pub fn tone_mapped_rgba8(&self, exposure: f32) -> Vec<u8> {
        self.tone_mapped_rgba8_admitted(exposure, |_| Ok(()))
            .expect("tone map allocation")
            .0
    }

    pub fn tone_mapped_rgba8_admitted<G>(
        &self,
        exposure: f32,
        admit: impl FnOnce(usize) -> Result<G, String>,
    ) -> Result<(Vec<u8>, G), String> {
        self.tone_mapped_rgba8_profile_admitted(exposure, RecipeDisplayProfile::default(), admit)
    }

    pub fn tone_mapped_rgba8_profile_admitted<G>(
        &self,
        exposure: f32,
        profile: RecipeDisplayProfile,
        admit: impl FnOnce(usize) -> Result<G, String>,
    ) -> Result<(Vec<u8>, G), String> {
        let scale = crate::display::exposure_gain(exposure)?;
        self.validate_diagnostics()?;
        if self.pixels.iter().flatten().any(|v| !v.is_finite()) {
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
            .and_then(|n| n.checked_add(size_of::<Vec<u8>>()))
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
                    .map_or(0.0, |v| catcher_alpha(v[index]))
            } else {
                0.0
            };
            let alpha = (coverage + shadow).min(1.0);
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
                    linear = coverage * linear + (1.0 - coverage - shadow).max(0.0) * background;
                }
                if composite && self.background_mode == 4 && self.shadow_catcher.is_some() {
                    linear = if alpha > 0.0 {
                        coverage * linear / alpha
                    } else {
                        0.0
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

pub fn validate_catcher_mean(c: [f32; 3], object_coverage: f32) -> Result<(), &'static str> {
    if c.iter().any(|v| !v.is_finite() || *v < 0.0)
        || c[1] > c[0]
        || !object_coverage.is_finite()
        || !(0.0..=1.000001).contains(&object_coverage)
        || c[2] > (1.0 - object_coverage).max(0.0) + 1e-6
    {
        return Err("invalid shadow receiver Lambert radiance luma or coverage");
    }
    Ok(())
}

fn catcher_alpha(c: [f32; 3]) -> f32 {
    if c[0] > 0.0 {
        c[2] * (c[1] / c[0]).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TraceParamsGpu {
    cam_pos_ortho: [f32; 4],
    cam_right_near: [f32; 4],
    cam_up_far: [f32; 4],
    cam_forward_clamp_dir: [f32; 4],
    dims_tile: [u32; 4],
    bounces: [u32; 4],
    sampling_flags: [u32; 4],
    env_and_clamp: [f32; 4],
    env_cdf_info: [u32; 4],
    light_offsets: [u32; 4],
    light_tree_info: [u32; 4],
    light_weights: [f32; 4],
    shadow_catcher: [f32; 4],
    dome_params: [f32; 4],
    dome_center: [f32; 4],
    pad: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct UtilityParamsGpu {
    dims: [u32; 4],
    chunk: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ResolveParamsGpu {
    sizes: [u32; 4],
    modes: [u32; 4],
    exposure: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DenoiseParamsGpu {
    dims_step: [u32; 4],
    weights: [f32; 4],
}

struct GpuDenoiseWorkspace {
    width: u32,
    height: u32,
    ping: ManagedTexture,
    pong: ManagedTexture,
    result_is_pong: bool,
    cached_key: Option<(u32, u64, GpuDenoiseMode, u32)>,
}

impl GpuDenoiseWorkspace {
    fn create(
        domain: &DeviceResources,
        consumer: &ConsumerLease,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        let bytes_each = u64::from(width)
            .checked_mul(u64::from(height))
            .and_then(|n| n.checked_mul(8))
            .ok_or("GPU denoise target byte overflow")?;
        let device = domain.device();
        let make = |label| -> Result<ManagedTexture, String> {
            let l = lease(domain, consumer, ResourceClass::ViewTarget, bytes_each)?;
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            Ok(ManagedTexture {
                texture,
                view,
                lease: l,
            })
        };
        Ok(Self {
            width,
            height,
            ping: make("render.pathtrace.denoise_ping")?,
            pong: make("render.pathtrace.denoise_pong")?,
            result_is_pong: false,
            cached_key: None,
        })
    }

    fn pin_frame(&self, pins: &mut FramePins) -> Result<(), String> {
        pins.retain_resource(&self.ping.lease)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&self.pong.lease)
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    fn result_view(&self) -> &wgpu::TextureView {
        if self.result_is_pong {
            &self.pong.view
        } else {
            &self.ping.view
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SnapshotPixelRecordGpu {
    rgba: [f32; 4],
    albedo_spp: [u32; 4],
    normal_pad: [f32; 4],
    catcher_pad: [f32; 4],
}

struct ManagedBuffer {
    buffer: wgpu::Buffer,
    lease: ResourceLease,
}

struct ManagedTexture {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    lease: ResourceLease,
}

struct AccumulationTargets {
    width: u32,
    height: u32,
    layers: u32,
    output_tex: ManagedTexture,
    sample_count_tex: ManagedTexture,
}

impl AccumulationTargets {
    fn required_layers(debug_mode: u32, shadow_catcher: bool) -> u32 {
        if debug_mode != 0 {
            4
        } else if shadow_catcher {
            13
        } else {
            10
        }
    }

    fn create(
        domain: &DeviceResources,
        consumer: &ConsumerLease,
        width: u32,
        height: u32,
        layers: u32,
    ) -> Result<Self, String> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err("Trace target dimensions must be in 1..=8192".into());
        }
        let device = domain.device();
        let output_bytes = u64::from(width)
            .checked_mul(u64::from(height))
            .and_then(|n| n.checked_mul(u64::from(layers) * 4))
            .ok_or("Trace output target byte overflow")?;
        let count_bytes = u64::from(width)
            .checked_mul(u64::from(height))
            .and_then(|n| n.checked_mul(4))
            .ok_or("Trace sample-count target byte overflow")?;

        let out_lease = lease(domain, consumer, ResourceClass::ViewTarget, output_bytes)?;
        let cnt_lease = lease(domain, consumer, ResourceClass::ViewTarget, count_bytes)?;

        let out_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.pathtrace.output_target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let out_view = out_tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });

        let cnt_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.pathtrace.sample_count_target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Uint,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let cnt_view = cnt_tex.create_view(&wgpu::TextureViewDescriptor::default());

        Ok(Self {
            width,
            height,
            layers,
            output_tex: ManagedTexture {
                texture: out_tex,
                view: out_view,
                lease: out_lease,
            },
            sample_count_tex: ManagedTexture {
                texture: cnt_tex,
                view: cnt_view,
                lease: cnt_lease,
            },
        })
    }

    fn pin_frame(&self, pins: &mut FramePins) -> Result<(), String> {
        pins.retain_resource(&self.output_tex.lease)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&self.sample_count_tex.lease)
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ReadbackCompletionError {
    Map(wgpu::BufferAsyncError),
    Discarded,
}

impl std::fmt::Display for ReadbackCompletionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Map(e) => std::fmt::Display::fmt(e, f),
            Self::Discarded => f.write_str("Readback encoder was discarded before submission"),
        }
    }
}

struct MapGuard {
    result: Arc<Mutex<Option<Result<(), ReadbackCompletionError>>>>,
    signal: Arc<GpuReadbackSignal>,
    finished: bool,
}

impl MapGuard {
    fn finish(mut self, res: Result<(), ReadbackCompletionError>) {
        *self.result.lock().unwrap_or_else(|e| e.into_inner()) = Some(res);
        self.finished = true;
        self.signal.complete();
    }
}

impl Drop for MapGuard {
    fn drop(&mut self) {
        if !self.finished {
            *self.result.lock().unwrap_or_else(|e| e.into_inner()) =
                Some(Err(ReadbackCompletionError::Discarded));
            self.signal.complete();
        }
    }
}

struct InflightChunk {
    staging: wgpu::Buffer,
    _lease: ResourceLease,
    result: Arc<Mutex<Option<Result<(), ReadbackCompletionError>>>>,
    pixel_offset: u32,
    pixel_count: u32,
    generation: u64,
}

struct PartialSnapshot {
    pixels: Vec<[f32; 4]>,
    samples: Vec<u32>,
    albedo: Option<Vec<[f32; 3]>>,
    normals: Option<Vec<[f32; 3]>>,
    shadow_catcher: Option<Vec<[f32; 3]>>,
    retained_bytes: u64,
    boxed_guard: Option<Box<dyn std::any::Any + Send + Sync>>,
}

pub struct ReadbackTicket {
    pub generation: u64,
    width: u32,
    height: u32,
    epoch: u32,
    camera: TraceCamera,
    settings: TraceSettings,
    total_pixels: u32,
    next_offset: u32,
    pack_storage: ManagedBuffer,
    inflight: Option<InflightChunk>,
    partial: Option<PartialSnapshot>,
    finished: bool,
}

impl ReadbackTicket {
    pub(super) fn retained_snapshot_bytes(&self) -> u64 {
        self.partial.as_ref().map_or(0, |p| p.retained_bytes)
    }

    pub(super) fn needs_snapshot_chunk(&self) -> bool {
        !self.finished && self.inflight.is_none() && self.next_offset < self.total_pixels
    }

    pub(super) fn encoded_identity(&self) -> super::job_work::EncodedReadbackWork {
        let count = self
            .inflight
            .as_ref()
            .map_or(0, |c| u64::from(c.pixel_count));
        super::job_work::EncodedReadbackWork {
            ticket_generation: self
                .inflight
                .as_ref()
                .map_or(self.generation, |c| c.generation),
            epoch: self.epoch,
            width: self.width,
            height: self.height,
            raw_bytes: count * SNAPSHOT_RECORD_BYTES as u64,
            requires_verified_sweep: false,
        }
    }

    pub(super) fn retire_without_decode(&mut self) -> Option<Result<(), String>> {
        if let Some(chunk) = &self.inflight {
            let outcome = chunk
                .result
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()?;
            chunk.staging.unmap();
            self.inflight = None;
            self.finished = true;
            self.partial = None;
            return Some(outcome.map_err(|e| e.to_string()));
        }
        self.finished = true;
        self.partial = None;
        Some(Ok(()))
    }

    fn consume_inflight_into_partial<G>(
        &mut self,
        admit: &mut impl FnMut(usize) -> Result<G, String>,
        box_guard: impl FnOnce(G) -> Option<Box<dyn std::any::Any + Send + Sync>>,
    ) -> Option<
        Result<
            Option<(
                TraceImage,
                Option<G>,
                Option<Box<dyn std::any::Any + Send + Sync>>,
            )>,
            String,
        >,
    > {
        if let Some(chunk) = &self.inflight {
            let outcome = chunk
                .result
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()?;
            if let Err(err) = outcome {
                self.inflight = None;
                self.finished = true;
                self.partial = None;
                return Some(Err(err.to_string()));
            }
        } else {
            return None;
        }

        let chunk = self.inflight.take().expect("checked inflight chunk");
        let has_guides = self.settings.debug_mode == 0;
        let has_catcher = self.settings.debug_mode == 0
            && self.settings.background_mode != 0
            && self.settings.shadow_catcher.is_some();

        let mut single_guard: Option<G> = None;
        if self.partial.is_none() {
            let layout_bytes = match TraceImage::readback_layout_bytes_with_catcher(
                self.width,
                self.height,
                self.settings.debug_mode,
                has_catcher,
            ) {
                Ok(b) => b,
                Err(e) => {
                    chunk.staging.unmap();
                    self.finished = true;
                    return Some(Err(e));
                }
            };
            let guard = match admit(layout_bytes) {
                Ok(g) => g,
                Err(e) => {
                    chunk.staging.unmap();
                    self.finished = true;
                    return Some(Err(e));
                }
            };
            let total = self.total_pixels as usize;
            let mut pixels = Vec::new();
            let mut samples = Vec::new();
            if pixels.try_reserve_exact(total).is_err() || samples.try_reserve_exact(total).is_err()
            {
                chunk.staging.unmap();
                self.finished = true;
                return Some(Err("Trace snapshot CPU allocation failed".into()));
            }
            let albedo = if has_guides {
                let mut v = Vec::new();
                if v.try_reserve_exact(total).is_err() {
                    chunk.staging.unmap();
                    self.finished = true;
                    return Some(Err("Trace snapshot albedo allocation failed".into()));
                }
                Some(v)
            } else {
                None
            };
            let normals = if has_guides {
                let mut v = Vec::new();
                if v.try_reserve_exact(total).is_err() {
                    chunk.staging.unmap();
                    self.finished = true;
                    return Some(Err("Trace snapshot normal allocation failed".into()));
                }
                Some(v)
            } else {
                None
            };
            let shadow_catcher = if has_catcher {
                let mut v = Vec::new();
                if v.try_reserve_exact(total).is_err() {
                    chunk.staging.unmap();
                    self.finished = true;
                    return Some(Err("Trace snapshot catcher allocation failed".into()));
                }
                Some(v)
            } else {
                None
            };

            let single_chunk = self.next_offset >= self.total_pixels;
            let boxed_guard = if single_chunk {
                single_guard = Some(guard);
                None
            } else {
                box_guard(guard)
            };
            self.partial = Some(PartialSnapshot {
                pixels,
                samples,
                albedo,
                normals,
                shadow_catcher,
                retained_bytes: layout_bytes as u64,
                boxed_guard,
            });
        }

        let mapped = match chunk.staging.slice(..).get_mapped_range() {
            Ok(r) => r,
            Err(e) => {
                self.finished = true;
                self.partial = None;
                return Some(Err(format!("Failed to read mapped snapshot buffer: {e}")));
            }
        };
        let records: &[SnapshotPixelRecordGpu] =
            bytemuck::cast_slice(&mapped[..chunk.pixel_count as usize * SNAPSHOT_RECORD_BYTES]);
        let part = self.partial.as_mut().expect("initialized partial snapshot");
        debug_assert_eq!(part.pixels.len(), chunk.pixel_offset as usize);
        for rec in records {
            let cov = rec.rgba[3].clamp(0.0, 1.0);
            part.pixels
                .push([rec.rgba[0], rec.rgba[1], rec.rgba[2], cov]);
            part.samples.push(rec.albedo_spp[3]);
            if let Some(alb) = &mut part.albedo {
                alb.push([
                    f32::from_bits(rec.albedo_spp[0]).clamp(0.0, cov),
                    f32::from_bits(rec.albedo_spp[1]).clamp(0.0, cov),
                    f32::from_bits(rec.albedo_spp[2]).clamp(0.0, cov),
                ]);
            }
            if let Some(nrm) = &mut part.normals {
                nrm.push([
                    rec.normal_pad[0].clamp(-cov, cov),
                    rec.normal_pad[1].clamp(-cov, cov),
                    rec.normal_pad[2].clamp(-cov, cov),
                ]);
            }
            if let Some(cat) = &mut part.shadow_catcher {
                let cu = rec.catcher_pad[0].max(0.0);
                let cb = rec.catcher_pad[1].clamp(0.0, cu);
                let cc = rec.catcher_pad[2].clamp(0.0, (1.0 - cov).max(0.0));
                cat.push([cu, cb, cc]);
            }
        }
        drop(mapped);
        chunk.staging.unmap();

        if self.next_offset < self.total_pixels {
            return Some(Ok(None));
        }

        self.finished = true;
        let part = self.partial.take().expect("complete snapshot");
        let image = TraceImage {
            width: self.width,
            height: self.height,
            epoch: self.epoch,
            pixels: part.pixels,
            albedo: part.albedo,
            shadow_catcher: part.shadow_catcher,
            normals: part.normals,
            samples: part.samples,
            invalid_samples: 0,
            diagnostics: TraceDiagnosticSummary::default(),
            debug_mode: self.settings.debug_mode,
            background_mode: self.settings.background_mode,
        };
        Some(Ok(Some((image, single_guard, part.boxed_guard))))
    }

    pub(super) fn poll_borrowed<G>(
        &mut self,
        admit: &mut impl FnMut(usize) -> Result<G, String>,
    ) -> Option<Result<(TraceImage, G), String>> {
        if self.total_pixels > SNAPSHOT_CHUNK_PIXELS {
            return Some(Err(
                "Images exceeding 131072 pixels require owned readback admission".into(),
            ));
        }
        match self.consume_inflight_into_partial(admit, |_| None)? {
            Ok(Some((image, Some(guard), _))) => Some(Ok((image, guard))),
            Ok(Some((_, None, _))) | Ok(None) => Some(Err("Unexpected multi-chunk state".into())),
            Err(e) => Some(Err(e)),
        }
    }

    pub(super) fn poll_owned_any<G: Send + Sync + 'static>(
        &mut self,
        admit: &mut impl FnMut(usize) -> Result<G, String>,
    ) -> Option<Result<(TraceImage, G), String>> {
        match self.consume_inflight_into_partial(admit, |g| Some(Box::new(g)))? {
            Ok(Some((image, Some(guard), _))) => Some(Ok((image, guard))),
            Ok(Some((image, None, Some(boxed)))) => match boxed.downcast::<G>() {
                Ok(g) => Some(Ok((image, *g))),
                Err(_) => Some(Err("Snapshot guard type mismatch across chunks".into())),
            },
            Ok(Some((_, None, None))) => Some(Err("Missing multi-chunk snapshot guard".into())),
            Ok(None) => None,
            Err(e) => Some(Err(e)),
        }
    }
}

pub struct PathTracer {
    domain: Arc<DeviceResources>,
    consumer: ConsumerLease,
    cache: Arc<PipelineCache>,
    luts: Arc<SharedTraceLuts>,
    scene: Arc<PreparedScene>,
    abi: TraceAbi,
    identity: Arc<AtomicU64>,
    static_profile: Option<Arc<StaticRecipeProfile>>,

    bvh_buffer: ManagedBuffer,
    bvh_byte_capacity: u64,
    geo_buffer: ManagedBuffer,
    mat_light_buffer: ManagedBuffer,
    mat_light_byte_capacity: u64,
    material_records: Vec<[u32; 4]>,
    tex_info_vec4_offset: u32,
    analytic_light_vec4_offset: u32,
    analytic_light_count: u32,
    analytic_light_weight: f32,
    emissive_tri_vec4_offset: u32,
    emissive_tri_count: u32,
    light_tree_vec4_offset: u32,
    light_tree_node_count: u32,
    emissive_total_power: f32,
    tlas_node_count: u32,

    atlas_tex: ManagedTexture,
    env_tex: ManagedTexture,
    env_cdf_tex: ManagedTexture,

    trace_uniform: ManagedBuffer,
    clear_uniform: ManagedBuffer,
    pack_uniform: ManagedBuffer,
    dummy_pack_storage: ManagedBuffer,
    initial_upload_reported: bool,
    initial_scene_bytes: u64,

    targets: AccumulationTargets,
    denoised_target: Option<AccumulationTargets>,
    gpu_denoise: Mutex<Option<GpuDenoiseWorkspace>>,
    trace_version: u64,
    pending_denoised: Option<Arc<TraceImage>>,
    pending_refit: Option<Arc<InstanceRefitCandidate>>,
    pending_material_patches: BTreeMap<usize, (f32, f32)>,

    epoch: u32,
    host_view_tag: u64,
    needs_gpu_clear: bool,
    presented: Option<PresentedView>,
    pending_publication: Option<(PresentedView, Arc<AtomicU8>)>,
}

impl PathTracer {
    pub fn prepare_pipeline(
        domain: Arc<DeviceResources>,
        scene: &PreparedScene,
        abi: TraceAbi,
    ) -> Result<TracePipelinePreparation, String> {
        let budget = domain.budget().clone();
        let cache = domain.shared(move || PipelineCache::new(budget));
        cache.prepare(
            &domain,
            TraceTransportSpecialization::for_prepared(scene, abi),
        )
    }

    pub fn pipeline_pool_stats(domain: &DeviceResources) -> super::TracePipelinePoolStats {
        let budget = domain.budget().clone();
        let cache = domain.shared(move || PipelineCache::new(budget));
        cache.stats()
    }

    pub fn interactive_geometry_busy(_error: &str) -> bool {
        false
    }

    pub fn new(
        domain: Arc<DeviceResources>,
        scene: Arc<PreparedScene>,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        Self::new_with_abi(domain, scene, width, height, TraceAbi::Compact4)
    }

    pub fn new_with_abi(
        domain: Arc<DeviceResources>,
        scene: Arc<PreparedScene>,
        width: u32,
        height: u32,
        abi: TraceAbi,
    ) -> Result<Self, String> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err("PathTracer dimensions must be in 1..=8192".into());
        }
        let limits = domain.device().limits();
        let required_slots = match abi {
            TraceAbi::Compact4 => 4,
            TraceAbi::Extended8 => 8,
        };
        if limits.max_storage_buffers_per_shader_stage < required_slots {
            return Err("Device does not satisfy requested storage buffer ABI".into());
        }
        if limits.max_storage_textures_per_shader_stage < 2 {
            return Err("Device does not support two storage textures per compute stage".into());
        }

        let consumer = domain
            .budget()
            .register_consumer(ConsumerKind::Workbench, ConsumerBudgetLimits::default())
            .map_err(|e| e.to_string())?;
        let budget = domain.budget().clone();
        let cache = domain.shared(move || PipelineCache::new(budget));
        let luts = SharedTraceLuts::acquire(&domain);
        let device = domain.device();
        let queue = domain.queue();

        // 1. BVH buffer (pad with extra TLAS headroom for dynamic refits).
        let bvh_bytes_raw: &[u8] = bytemuck::cast_slice(&scene.bvh_nodes);
        let bvh_cap = (bvh_bytes_raw.len() as u64).max(32);
        let bvh_lease = lease(&domain, &consumer, ResourceClass::Geometry, bvh_cap)?;
        let bvh_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.pathtrace.scene_bvh"),
            size: bvh_cap,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !bvh_bytes_raw.is_empty() {
            queue.write_buffer(&bvh_buf, 0, bvh_bytes_raw);
        }

        // 2. Geometry stream buffer (`instances | triangles | vertices`).
        let geo_bytes_raw: &[u8] = bytemuck::cast_slice(&scene.geo_stream);
        let geo_cap = (geo_bytes_raw.len() as u64).max(16);
        let geo_lease = lease(&domain, &consumer, ResourceClass::Geometry, geo_cap)?;
        let geo_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.pathtrace.scene_geo"),
            size: geo_cap,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !geo_bytes_raw.is_empty() {
            queue.write_buffer(&geo_buf, 0, geo_bytes_raw);
        }

        // 3. Material + TextureInfo + Light acceleration buffer.
        let ml_bytes_raw: &[u8] = bytemuck::cast_slice(&scene.mat_light_stream);
        let ml_cap = (ml_bytes_raw.len() as u64 + 4096).max(64);
        let ml_lease = lease(&domain, &consumer, ResourceClass::Material, ml_cap)?;
        let ml_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.pathtrace.scene_mat_light"),
            size: ml_cap,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !ml_bytes_raw.is_empty() {
            queue.write_buffer(&ml_buf, 0, ml_bytes_raw);
        }

        // 4. Skyline material texture atlas (`Rgba8Unorm`, `D2Array`).
        let aw = scene.atlas.width.max(1);
        let ah = scene.atlas.height.max(1);
        let al = scene.atlas.layers.max(1);
        let atlas_bytes = u64::from(aw) * u64::from(ah) * u64::from(al) * 4;
        let atlas_lease = lease(&domain, &consumer, ResourceClass::Texture, atlas_bytes)?;
        let atlas_t = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.pathtrace.atlas"),
            size: wgpu::Extent3d {
                width: aw,
                height: ah,
                depth_or_array_layers: al,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        if !scene.atlas.data.is_empty() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &atlas_t,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &scene.atlas.data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(aw * 4),
                    rows_per_image: Some(ah),
                },
                wgpu::Extent3d {
                    width: aw,
                    height: ah,
                    depth_or_array_layers: al,
                },
            );
        }
        let atlas_view = atlas_t.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });

        // 5. HDR environment texture (`Rgba32Float`) + 2D marginal/conditional CDF (`R32Float`).
        let ew = scene.env_cdf.env_width.max(1);
        let eh = scene.env_cdf.env_height.max(1);
        let env_bytes_raw: &[u8] = bytemuck::cast_slice(&scene.env_cdf.env_rgba32f);
        let env_lease = lease(
            &domain,
            &consumer,
            ResourceClass::Texture,
            u64::from(ew) * u64::from(eh) * 16,
        )?;
        let env_t = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.pathtrace.env_tex"),
            size: wgpu::Extent3d {
                width: ew,
                height: eh,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        if !env_bytes_raw.is_empty() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &env_t,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                env_bytes_raw,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(ew * 16),
                    rows_per_image: Some(eh),
                },
                wgpu::Extent3d {
                    width: ew,
                    height: eh,
                    depth_or_array_layers: 1,
                },
            );
        }
        let env_view = env_t.create_view(&wgpu::TextureViewDescriptor::default());

        let cw = scene.env_cdf.cdf_width.max(1);
        let ch = scene.env_cdf.cdf_height.max(1);
        let cdf_bytes_raw: &[u8] = bytemuck::cast_slice(&scene.env_cdf.cdf_r32f);
        let cdf_lease = lease(
            &domain,
            &consumer,
            ResourceClass::Texture,
            u64::from(cw) * u64::from(ch) * 4,
        )?;
        let cdf_t = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.pathtrace.env_cdf"),
            size: wgpu::Extent3d {
                width: cw,
                height: ch,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        if !cdf_bytes_raw.is_empty() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &cdf_t,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                cdf_bytes_raw,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(cw * 4),
                    rows_per_image: Some(ch),
                },
                wgpu::Extent3d {
                    width: cw,
                    height: ch,
                    depth_or_array_layers: 1,
                },
            );
        }
        let cdf_view = cdf_t.create_view(&wgpu::TextureViewDescriptor::default());

        // 6. Uniform buffers and dummy pack storage.
        let u_trace_sz = size_of::<TraceParamsGpu>() as u64;
        let u_util_sz = size_of::<UtilityParamsGpu>() as u64;
        let trace_uniform = ManagedBuffer {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("render.pathtrace.trace_uniform"),
                size: u_trace_sz,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            lease: lease(&domain, &consumer, ResourceClass::Other, u_trace_sz)?,
        };
        let clear_uniform = ManagedBuffer {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("render.pathtrace.clear_uniform"),
                size: u_util_sz,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            lease: lease(&domain, &consumer, ResourceClass::Other, u_util_sz)?,
        };
        let pack_uniform = ManagedBuffer {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("render.pathtrace.pack_uniform"),
                size: u_util_sz,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            lease: lease(&domain, &consumer, ResourceClass::Other, u_util_sz)?,
        };
        let dummy_pack_storage = ManagedBuffer {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("render.pathtrace.dummy_pack"),
                size: SNAPSHOT_RECORD_BYTES as u64,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            }),
            lease: lease(
                &domain,
                &consumer,
                ResourceClass::Other,
                SNAPSHOT_RECORD_BYTES as u64,
            )?,
        };

        let targets = AccumulationTargets::create(&domain, &consumer, width, height, 10)?;
        let initial_scene_bytes = (bvh_bytes_raw.len()
            + geo_bytes_raw.len()
            + ml_bytes_raw.len()
            + scene.atlas.data.len()
            + env_bytes_raw.len()
            + cdf_bytes_raw.len()) as u64;

        let material_records = scene.material_records.clone();
        let tex_info_vec4_offset = scene.tex_info_vec4_offset;
        let analytic_light_vec4_offset = scene.analytic_light_vec4_offset;
        let analytic_light_count = scene.analytic_light_count;
        let analytic_light_weight = scene.analytic_light_weight;
        let emissive_tri_vec4_offset = scene.emissive_tri_vec4_offset;
        let emissive_tri_count = scene.emissive_tri_count;
        let light_tree_vec4_offset = scene.light_tree_vec4_offset;
        let light_tree_node_count = scene.light_tree_node_count;
        let emissive_total_power = scene.emissive_total_power;
        let tlas_node_count = scene.tlas_node_count;

        Ok(Self {
            domain,
            consumer,
            cache,
            luts,
            scene,
            abi,
            identity: Arc::new(AtomicU64::new(
                NEXT_TRACER_IDENTITY.fetch_add(1, Ordering::Relaxed),
            )),
            static_profile: None,
            bvh_buffer: ManagedBuffer {
                buffer: bvh_buf,
                lease: bvh_lease,
            },
            bvh_byte_capacity: bvh_cap,
            geo_buffer: ManagedBuffer {
                buffer: geo_buf,
                lease: geo_lease,
            },
            mat_light_buffer: ManagedBuffer {
                buffer: ml_buf,
                lease: ml_lease,
            },
            mat_light_byte_capacity: ml_cap,
            material_records,
            tex_info_vec4_offset,
            analytic_light_vec4_offset,
            analytic_light_count,
            analytic_light_weight,
            emissive_tri_vec4_offset,
            emissive_tri_count,
            light_tree_vec4_offset,
            light_tree_node_count,
            emissive_total_power,
            tlas_node_count,
            atlas_tex: ManagedTexture {
                texture: atlas_t,
                view: atlas_view,
                lease: atlas_lease,
            },
            env_tex: ManagedTexture {
                texture: env_t,
                view: env_view,
                lease: env_lease,
            },
            env_cdf_tex: ManagedTexture {
                texture: cdf_t,
                view: cdf_view,
                lease: cdf_lease,
            },
            trace_uniform,
            clear_uniform,
            pack_uniform,
            dummy_pack_storage,
            initial_upload_reported: false,
            initial_scene_bytes,
            targets,
            denoised_target: None,
            gpu_denoise: Mutex::new(None),
            trace_version: 0,
            pending_denoised: None,
            pending_refit: None,
            pending_material_patches: BTreeMap::new(),
            epoch: 1,
            host_view_tag: 0,
            needs_gpu_clear: true,
            presented: None,
            pending_publication: None,
        })
    }

    pub fn actual_abi(&self) -> TraceAbi {
        self.abi
    }

    pub fn has_guide_layers(&self) -> bool {
        self.targets.layers >= 10
    }

    pub fn device_resources(&self) -> &Arc<DeviceResources> {
        &self.domain
    }

    pub fn epoch(&self) -> u32 {
        self.epoch
    }

    pub fn set_host_view_tag(&mut self, tag: u64) {
        self.host_view_tag = tag;
    }

    pub fn host_view_tag(&self) -> u64 {
        self.host_view_tag
    }

    pub fn presented_view(&self) -> Option<PresentedView> {
        self.presented
    }

    pub fn presentation_size(&self) -> Option<(u32, u32)> {
        self.presented.map(|v| v.size)
    }

    pub fn has_presentation(&self) -> bool {
        self.presented.is_some()
    }

    pub fn preparation_progress(&self) -> (u64, u64) {
        (1, 1)
    }

    pub fn publication_pending(&self) -> bool {
        self.pending_publication.is_some()
    }

    pub fn discard_pending_publication(&mut self) {
        self.pending_publication = None;
    }

    pub(super) fn poll_publication(&mut self) -> bool {
        let Some((view, state)) = &self.pending_publication else {
            return false;
        };
        match state.load(Ordering::Acquire) {
            1 => {
                let v = *view;
                self.pending_publication = None;
                self.presented = Some(v);
                true
            }
            2 => {
                self.pending_publication = None;
                true
            }
            _ => false,
        }
    }

    pub(super) fn retire_cancelled_publication(&mut self) -> bool {
        if self
            .pending_publication
            .as_ref()
            .is_some_and(|(_, s)| s.load(Ordering::Acquire) != 0)
        {
            self.pending_publication = None;
            true
        } else {
            false
        }
    }

    pub(super) fn static_recipe_identity(&self) -> Arc<AtomicU64> {
        self.identity.clone()
    }

    pub(super) fn validate_static_recipe_pristine(
        &self,
        config: &super::job::StaticRecipeConfig,
    ) -> Result<(), String> {
        if self.static_profile.is_some()
            || self.pending_refit.is_some()
            || !self.pending_material_patches.is_empty()
            || self.pending_denoised.is_some()
            || self.denoised_target.is_some()
            || self.epoch != config.epoch
            || (self.targets.width, self.targets.height) != config.size
        {
            return Err("Tracer is not in pristine state for static recipe qualification".into());
        }
        Ok(())
    }

    pub(super) fn attach_static_recipe_profile(&mut self, profile: Arc<StaticRecipeProfile>) {
        self.static_profile = Some(profile);
    }

    pub(super) fn matches_static_recipe_profile(&self, profile: &StaticRecipeProfile) -> bool {
        Arc::ptr_eq(&self.domain, &profile.domain)
            && Arc::ptr_eq(&self.identity, &profile.tracer_identity)
            && (self.targets.width, self.targets.height) == profile.config.size
    }

    pub(super) fn validate_requested_settings(
        &self,
        settings: TraceSettings,
    ) -> Result<(), String> {
        validate_scene_settings(&self.scene, settings)
    }

    fn ensure_target_layers(&mut self, settings: TraceSettings) -> Result<(), String> {
        let has_catcher = settings.debug_mode == 0
            && settings.background_mode != 0
            && settings.shadow_catcher.is_some();
        let needed = AccumulationTargets::required_layers(settings.debug_mode, has_catcher);
        if self.targets.layers < needed {
            self.targets = AccumulationTargets::create(
                &self.domain,
                &self.consumer,
                self.targets.width,
                self.targets.height,
                needed,
            )?;
        }
        Ok(())
    }

    pub fn resize(
        &mut self,
        width: u32,
        height: u32,
        settings: TraceSettings,
    ) -> Result<(), String> {
        let has_catcher = settings.debug_mode == 0
            && settings.background_mode != 0
            && settings.shadow_catcher.is_some();
        let layers = AccumulationTargets::required_layers(settings.debug_mode, has_catcher).max(10);
        self.targets =
            AccumulationTargets::create(&self.domain, &self.consumer, width, height, layers)?;
        self.denoised_target = None;
        self.pending_denoised = None;
        self.pending_publication = None;
        self.epoch = self.epoch.wrapping_add(1).max(1);
        self.trace_version = self.trace_version.wrapping_add(1);
        if let Ok(mut guard) = self.gpu_denoise.lock() {
            *guard = None;
        }
        self.needs_gpu_clear = true;
        Ok(())
    }

    pub fn reset(&mut self, settings: TraceSettings) -> Result<(), String> {
        self.ensure_target_layers(settings)?;
        self.denoised_target = None;
        self.pending_denoised = None;
        self.pending_publication = None;
        self.epoch = self.epoch.wrapping_add(1).max(1);
        self.trace_version = self.trace_version.wrapping_add(1);
        if let Ok(mut guard) = self.gpu_denoise.lock()
            && let Some(ws) = guard.as_mut()
        {
            ws.cached_key = None;
        }
        self.needs_gpu_clear = true;
        Ok(())
    }

    pub fn queue_instance_refit(
        &mut self,
        candidate: Arc<InstanceRefitCandidate>,
    ) -> Result<bool, String> {
        if candidate.instance_records.len()
            != self.scene.instance_count() * GPU_INSTANCE_VEC4_STRIDE
        {
            return Err("Instance refit candidate count does not match prepared scene".into());
        }
        self.pending_refit = Some(candidate);
        Ok(true)
    }

    pub(super) fn instance_refit_pending(&self) -> bool {
        self.pending_refit.is_some()
    }

    pub(super) fn encode_instance_refit_preparation(
        &mut self,
        _encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
        work: &mut super::job_work::EncodedJobWork,
    ) -> Result<(), String> {
        let Some(candidate) = self.pending_refit.take() else {
            return Ok(());
        };
        let queue = self.domain.queue();
        let device = self.domain.device();

        // Update TLAS prefix in `bvh_buffer` (keep static BLAS suffix intact).
        let mut new_bvh = Vec::with_capacity(
            candidate.tlas_nodes.len()
                + (self.scene.bvh_nodes.len() - self.scene.tlas_node_count as usize),
        );
        new_bvh.extend_from_slice(&candidate.tlas_nodes);
        let old_blas = &self.scene.bvh_nodes[self.scene.tlas_node_count as usize..];
        let delta = candidate.tlas_nodes.len() as i64 - self.scene.tlas_node_count as i64;
        for n in old_blas {
            let mut shifted = *n;
            if shifted.count == 0 {
                shifted.left_first = (shifted.left_first as i64 + delta) as u32;
            }
            new_bvh.push(shifted);
        }
        let mut inst_records = candidate.instance_records.clone();
        let tlas_cnt = candidate.tlas_nodes.len() as u32;
        for idx in 0..self.scene.instance_count() {
            let base = idx * GPU_INSTANCE_VEC4_STRIDE;
            // Recompute BLAS root for each instance from scene mesh BLAS offsets.
            let mesh_idx = self.scene.instance_meshes[idx].0;
            let blas_off: u32 = self.scene.meshes[..mesh_idx]
                .iter()
                .map(|m| m.bvh_nodes.len() as u32)
                .sum();
            inst_records[base + 9][0] = tlas_cnt + blas_off;
        }

        let bvh_bytes: &[u8] = bytemuck::cast_slice(&new_bvh);
        let inst_bytes: &[u8] = bytemuck::cast_slice(&inst_records);
        let (ml_stream, tex_off, ana_off, emi_off, tree_off) = assemble_mat_light_stream(
            &self.material_records,
            &self.scene.atlas.infos,
            &candidate.light_accel.analytic_lights,
            &candidate.light_accel.emissive_triangles,
            &candidate.light_accel.light_tree,
        );
        let ml_bytes: &[u8] = bytemuck::cast_slice(&ml_stream);

        let upload_total = (bvh_bytes.len() + inst_bytes.len() + ml_bytes.len()) as u64;
        budget
            .reserve_dynamic_upload(upload_total)
            .map_err(|e| e.to_string())?;

        if bvh_bytes.len() as u64 > self.bvh_byte_capacity {
            let cap = (bvh_bytes.len() as u64).max(32);
            let l = lease(&self.domain, &self.consumer, ResourceClass::Geometry, cap)?;
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("render.pathtrace.scene_bvh.refit"),
                size: cap,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.bvh_buffer = ManagedBuffer {
                buffer: buf,
                lease: l,
            };
            self.bvh_byte_capacity = cap;
        }
        queue.write_buffer(&self.bvh_buffer.buffer, 0, bvh_bytes);
        queue.write_buffer(&self.geo_buffer.buffer, 0, inst_bytes);

        if ml_bytes.len() as u64 > self.mat_light_byte_capacity {
            let cap = (ml_bytes.len() as u64 + 1024).max(64);
            let l = lease(&self.domain, &self.consumer, ResourceClass::Material, cap)?;
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("render.pathtrace.scene_mat_light.refit"),
                size: cap,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.mat_light_buffer = ManagedBuffer {
                buffer: buf,
                lease: l,
            };
            self.mat_light_byte_capacity = cap;
        }
        queue.write_buffer(&self.mat_light_buffer.buffer, 0, ml_bytes);

        self.tlas_node_count = tlas_cnt;
        self.tex_info_vec4_offset = tex_off;
        self.analytic_light_vec4_offset = ana_off;
        self.analytic_light_count = candidate.light_accel.analytic_lights.len() as u32;
        self.analytic_light_weight = candidate.light_accel.analytic_total_weight;
        self.emissive_tri_vec4_offset = emi_off;
        self.emissive_tri_count = candidate.light_accel.emissive_triangles.len() as u32;
        self.light_tree_vec4_offset = tree_off;
        self.light_tree_node_count = candidate.light_accel.light_tree.len() as u32;
        self.emissive_total_power = candidate.light_accel.emissive_total_power;
        self.needs_gpu_clear = true;
        work.unclassified_work_path = true;

        pins.retain_resource(&self.bvh_buffer.lease)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&self.geo_buffer.lease)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&self.mat_light_buffer.lease)
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn queue_material_factors(&mut self, updates: &[(usize, f32, f32)]) -> Result<(), String> {
        let mat_count = self.scene.material_count();
        for &(idx, metallic, roughness) in updates {
            if idx >= mat_count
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
        for &(idx, metallic, roughness) in updates {
            self.pending_material_patches
                .insert(idx, (metallic, roughness));
        }
        Ok(())
    }

    fn flush_material_patches(&mut self, budget: &mut FrameResourceBudget) -> Result<bool, String> {
        if self.pending_material_patches.is_empty() {
            return Ok(false);
        }
        let patch_bytes = (self.pending_material_patches.len() * 16) as u64;
        budget
            .reserve_dynamic_upload(patch_bytes)
            .map_err(|e| e.to_string())?;
        let queue = self.domain.queue();
        let patches = std::mem::take(&mut self.pending_material_patches);
        for (idx, (metallic, roughness)) in patches {
            let rec_off = idx * GPU_MATERIAL_VEC4_STRIDE + 1;
            self.material_records[rec_off][0] = metallic.to_bits();
            self.material_records[rec_off][1] = roughness.to_bits();
            let byte_off = (rec_off * 16) as u64;
            queue.write_buffer(
                &self.mat_light_buffer.buffer,
                byte_off,
                bytemuck::bytes_of(&self.material_records[rec_off]),
            );
        }
        self.needs_gpu_clear = true;
        Ok(true)
    }

    pub fn queue_denoised_image(&mut self, image: Arc<TraceImage>) -> Result<(), String> {
        image.validate_diagnostics()?;
        let count = (image.width as usize)
            .checked_mul(image.height as usize)
            .filter(|&n| n == image.pixels.len() && n > 0)
            .ok_or("Denoised image dimensions do not match pixel array")?;
        if let Some(cat) = &image.shadow_catcher
            && cat.len() != count
        {
            return Err("Denoised shadow catcher dimensions mismatch".into());
        }
        self.pending_denoised = Some(image);
        Ok(())
    }

    pub fn discard_denoised_image(&mut self) {
        self.pending_denoised = None;
        self.denoised_target = None;
    }

    pub(super) fn has_pending_denoise(&self) -> bool {
        self.pending_denoised.is_some()
    }

    pub(super) fn encode_denoised_image(
        &mut self,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
    ) -> Result<(), String> {
        let Some(image) = self.pending_denoised.take() else {
            return Ok(());
        };
        let w = image.width;
        let h = image.height;
        let has_catcher = image.shadow_catcher.is_some();
        let layers = if has_catcher { 13 } else { 4 };
        let upload_bytes =
            u64::from(w) * u64::from(h) * u64::from(if has_catcher { 7u32 } else { 4u32 }) * 4;
        budget
            .reserve_dynamic_upload(upload_bytes)
            .map_err(|e| e.to_string())?;

        let target = AccumulationTargets::create(&self.domain, &self.consumer, w, h, layers)?;
        let count = (w * h) as usize;
        let mut plane = vec![0.0f32; count];
        let queue = self.domain.queue();
        for ch in 0..4 {
            for (dst, px) in plane.iter_mut().zip(&image.pixels) {
                *dst = px[ch];
            }
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &target.output_tex.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: ch as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                bytemuck::cast_slice(&plane),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(w * 4),
                    rows_per_image: Some(h),
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
        }
        if let Some(cat) = &image.shadow_catcher {
            for ch in 0..3 {
                for (dst, c) in plane.iter_mut().zip(cat) {
                    *dst = c[ch];
                }
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &target.output_tex.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: 10 + ch as u32,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    bytemuck::cast_slice(&plane),
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(w * 4),
                        rows_per_image: Some(h),
                    },
                    wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
        target.pin_frame(pins)?;
        self.denoised_target = Some(target);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn encode_tile(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
        camera: TraceCamera,
        settings: TraceSettings,
        tile: TraceTile,
        write_guides: bool,
        publish_on_complete: bool,
        work: &mut super::job_work::EncodedJobWork,
    ) -> Result<(), String> {
        validate_scene_settings(&self.scene, settings)?;
        self.ensure_target_layers(settings)?;
        if self.flush_material_patches(budget)? {
            work.unclassified_work_path = true;
        }

        let spec = TraceTransportSpecialization::for_prepared(&self.scene, self.abi);
        let pipeline = self
            .cache
            .acquire_trace(self.domain.device(), &self.consumer, spec)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&pipeline.lease)
            .map_err(|e| e.to_string())?;

        let width = self.targets.width;
        let height = self.targets.height;
        let cam_frame = super::camera::frame(camera, width, height)?;

        let uniform_upload = size_of::<TraceParamsGpu>() as u64
            + if self.needs_gpu_clear {
                size_of::<UtilityParamsGpu>() as u64
            } else {
                0
            };
        budget
            .reserve_dynamic_upload(uniform_upload)
            .map_err(|e| e.to_string())?;

        if !self.initial_upload_reported {
            work.scene_upload_bytes = self.initial_scene_bytes;
            self.initial_upload_reported = true;
        }

        let queue = self.domain.queue();
        let device = self.domain.device();

        if self.needs_gpu_clear {
            let clear_u = UtilityParamsGpu {
                dims: [width, height, self.targets.layers, 0],
                chunk: [0, 0, self.epoch, 0],
            };
            queue.write_buffer(&self.clear_uniform.buffer, 0, bytemuck::bytes_of(&clear_u));
            let clear_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("render.pathtrace.clear_bg"),
                layout: &pipeline.resource.util_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.clear_uniform.buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&self.targets.output_tex.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(
                            &self.targets.sample_count_tex.view,
                        ),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: self.dummy_pack_storage.buffer.as_entire_binding(),
                    },
                ],
            });
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("render.pathtrace.clear_pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&pipeline.resource.clear_pipeline);
            pass.set_bind_group(0, &clear_bg, &[]);
            pass.dispatch_workgroups(width.div_ceil(8), height.div_ceil(8), 1);
            drop(pass);
            pins.retain_resource(&self.clear_uniform.lease)
                .map_err(|e| e.to_string())?;
            pins.retain_resource(&self.dummy_pack_storage.lease)
                .map_err(|e| e.to_string())?;
            self.needs_gpu_clear = false;
        }

        let sampling_mode = match settings.sampling {
            RecipeSampling::CounterHash => 0u32,
            RecipeSampling::Sobol4 => 1u32,
        };
        // Box subpixel filter preserves exact primary coverage and OIDN guide conditioning.
        let sampling_bits = sampling_mode | (1u32 << 2);
        let mode_bits = (settings.background_mode & 7) | ((settings.debug_mode & 7) << 3);
        let total_rot = self.scene.env_rotation + settings.environment_rotation;
        let (sin_rot, cos_rot) = total_rot.sin_cos();
        let env_gain = self.scene.env_intensity * settings.environment_intensity;
        let filter_glossy_floor = match settings.normal_filter {
            RecipeNormalFilter::Renormalize => 0.0f32,
            RecipeNormalFilter::UnitMeanVmfGgx => 0.35f32,
        };
        let filter_glossy = settings.filter_glossy.max(filter_glossy_floor);
        let catcher = if settings.debug_mode == 0 && settings.background_mode != 0 {
            settings
                .shadow_catcher
                .map_or([0.0; 4], |c| [c.ground_height, 0.0, 1e18, 1.0])
        } else {
            [0.0; 4]
        };
        let [dome_params, dome_center] = settings
            .grounded_background
            .map_or([[0.0; 4]; 2], |d| d.uniforms());

        let params_gpu = TraceParamsGpu {
            cam_pos_ortho: [
                camera.position[0],
                camera.position[1],
                camera.position[2],
                if cam_frame.orthographic { 1.0 } else { 0.0 },
            ],
            cam_right_near: [
                cam_frame.right[0],
                cam_frame.right[1],
                cam_frame.right[2],
                camera.near,
            ],
            cam_up_far: [
                cam_frame.up[0],
                cam_frame.up[1],
                cam_frame.up[2],
                camera.far.unwrap_or(0.0),
            ],
            cam_forward_clamp_dir: [
                cam_frame.forward[0],
                cam_frame.forward[1],
                cam_frame.forward[2],
                settings.clamp_direct,
            ],
            dims_tile: [width, height, tile.start, tile.count],
            bounces: [
                settings.max_bounces,
                settings.diffuse_bounces,
                settings.glossy_bounces,
                settings.roulette_start,
            ],
            sampling_flags: [
                settings.seed,
                sampling_bits,
                mode_bits,
                u32::from(write_guides && settings.debug_mode == 0),
            ],
            env_and_clamp: [env_gain, cos_rot, sin_rot, settings.clamp_indirect],
            env_cdf_info: [
                self.scene.env_cdf.env_width,
                self.scene.env_cdf.env_height,
                self.scene.env_cdf.cdf_width,
                self.scene.env_cdf.cdf_height,
            ],
            light_offsets: [
                self.tex_info_vec4_offset,
                self.analytic_light_vec4_offset,
                self.analytic_light_count,
                self.emissive_tri_vec4_offset,
            ],
            light_tree_info: [
                self.emissive_tri_count,
                self.light_tree_vec4_offset,
                self.light_tree_node_count,
                self.tlas_node_count,
            ],
            light_weights: [
                self.analytic_light_weight,
                self.emissive_total_power,
                self.scene.env_cdf.total_integral,
                filter_glossy,
            ],
            shadow_catcher: catcher,
            dome_params,
            dome_center,
            pad: [0; 4],
        };
        queue.write_buffer(
            &self.trace_uniform.buffer,
            0,
            bytemuck::bytes_of(&params_gpu),
        );

        let trace_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.pathtrace.trace_bg"),
            layout: &pipeline.resource.trace_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.trace_uniform.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.bvh_buffer.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.geo_buffer.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.mat_light_buffer.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&self.atlas_tex.view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&self.env_tex.view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(&self.env_cdf_tex.view),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(&self.luts.turquin_view),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: wgpu::BindingResource::TextureView(&self.luts.blue_noise_view),
                },
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: wgpu::BindingResource::Sampler(&self.luts.linear_clamp_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 10,
                    resource: wgpu::BindingResource::TextureView(&self.targets.output_tex.view),
                },
                wgpu::BindGroupEntry {
                    binding: 11,
                    resource: wgpu::BindingResource::TextureView(
                        &self.targets.sample_count_tex.view,
                    ),
                },
            ],
        });

        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("render.pathtrace.megakernel_pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&pipeline.resource.trace_pipeline);
            pass.set_bind_group(0, &trace_bg, &[]);
            pass.dispatch_workgroups(tile.count.div_ceil(64), 1, 1);
        }

        for r in [
            &self.trace_uniform.lease,
            &self.bvh_buffer.lease,
            &self.geo_buffer.lease,
            &self.mat_light_buffer.lease,
            &self.atlas_tex.lease,
            &self.env_tex.lease,
            &self.env_cdf_tex.lease,
        ] {
            pins.retain_resource(r).map_err(|e| e.to_string())?;
        }
        self.targets.pin_frame(pins)?;
        self.trace_version = self.trace_version.wrapping_add(1);

        work.sampling_tile = Some(tile);
        if publish_on_complete {
            let pub_state = Arc::new(AtomicU8::new(0));
            let state_cb = pub_state.clone();
            struct PubGuard(Arc<AtomicU8>);
            impl Drop for PubGuard {
                fn drop(&mut self) {
                    let _ = self
                        .0
                        .compare_exchange(0, 2, Ordering::Release, Ordering::Relaxed);
                }
            }
            let guard = PubGuard(state_cb);
            encoder.on_submitted_work_done(move || {
                guard.0.store(1, Ordering::Release);
            });
            self.pending_publication = Some((
                PresentedView {
                    size: (width, height),
                    epoch: self.epoch,
                    camera,
                    settings,
                    host_view_tag: self.host_view_tag,
                },
                pub_state,
            ));
        }
        Ok(())
    }

    pub(super) fn begin_snapshot_readback(
        &self,
        camera: TraceCamera,
        settings: TraceSettings,
        size: (u32, u32),
    ) -> Result<ReadbackTicket, String> {
        if (self.targets.width, self.targets.height) != size || self.needs_gpu_clear {
            return Err("Snapshot requested before current view targets were sampled".into());
        }
        let total_pixels = size
            .0
            .checked_mul(size.1)
            .filter(|&n| n > 0)
            .ok_or("Invalid snapshot dimensions")?;
        let chunk_cap = total_pixels.min(SNAPSHOT_CHUNK_PIXELS);
        let bytes = u64::from(chunk_cap) * SNAPSHOT_RECORD_BYTES as u64;
        let pack_lease = lease(&self.domain, &self.consumer, ResourceClass::Readback, bytes)?;
        let pack_buf = self.domain.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.pathtrace.snapshot_pack_storage"),
            size: bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let generation = crate::core::frame_resources::FrameDemand::allocate_readback_generation()
            .map_err(|e| e.to_string())?;
        Ok(ReadbackTicket {
            generation,
            width: size.0,
            height: size.1,
            epoch: self.epoch,
            camera,
            settings,
            total_pixels,
            next_offset: 0,
            pack_storage: ManagedBuffer {
                buffer: pack_buf,
                lease: pack_lease,
            },
            inflight: None,
            partial: None,
            finished: false,
        })
    }

    pub(super) fn validate_readback_origin(
        &self,
        ticket: &ReadbackTicket,
        camera: TraceCamera,
        settings: TraceSettings,
        size: (u32, u32),
    ) -> Result<(), String> {
        if ticket.epoch != self.epoch
            || ticket.camera != camera
            || ticket.settings != settings
            || (ticket.width, ticket.height) != size
        {
            return Err("Snapshot readback origin no longer matches active view".into());
        }
        Ok(())
    }

    pub(super) fn encode_snapshot_chunk(
        &self,
        ticket: &mut ReadbackTicket,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
    ) -> Result<(), String> {
        if !ticket.needs_snapshot_chunk() {
            return Err("Snapshot ticket has no pending chunk to encode".into());
        }
        let offset = ticket.next_offset;
        let count = (ticket.total_pixels - offset).min(SNAPSHOT_CHUNK_PIXELS);
        let byte_size = u64::from(count) * SNAPSHOT_RECORD_BYTES as u64;

        budget
            .reserve_dynamic_upload(size_of::<UtilityParamsGpu>() as u64)
            .map_err(|e| e.to_string())?;

        let spec = TraceTransportSpecialization::for_prepared(&self.scene, self.abi);
        let pipeline = self
            .cache
            .acquire_trace(self.domain.device(), &self.consumer, spec)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&pipeline.lease)
            .map_err(|e| e.to_string())?;

        let staging_lease = lease(
            &self.domain,
            &self.consumer,
            ResourceClass::Readback,
            byte_size,
        )?;
        let staging = self.domain.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.pathtrace.snapshot_staging"),
            size: byte_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let has_guides = ticket.settings.debug_mode == 0 && self.targets.layers >= 10;
        let has_catcher = ticket.settings.debug_mode == 0
            && ticket.settings.background_mode != 0
            && ticket.settings.shadow_catcher.is_some()
            && self.targets.layers >= 13;
        let flags = u32::from(has_guides) | (u32::from(has_catcher) << 1);
        let pack_u = UtilityParamsGpu {
            dims: [ticket.width, ticket.height, self.targets.layers, flags],
            chunk: [offset, count, ticket.epoch, 0],
        };
        self.domain
            .queue()
            .write_buffer(&self.pack_uniform.buffer, 0, bytemuck::bytes_of(&pack_u));

        let pack_bg = self
            .domain
            .device()
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("render.pathtrace.pack_bg"),
                layout: &pipeline.resource.util_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.pack_uniform.buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&self.targets.output_tex.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(
                            &self.targets.sample_count_tex.view,
                        ),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: ticket.pack_storage.buffer.as_entire_binding(),
                    },
                ],
            });

        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("render.pathtrace.pack_snapshot_pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&pipeline.resource.pack_pipeline);
            pass.set_bind_group(0, &pack_bg, &[]);
            pass.dispatch_workgroups(count.div_ceil(64), 1, 1);
        }

        encoder.copy_buffer_to_buffer(&ticket.pack_storage.buffer, 0, &staging, 0, byte_size);

        pins.retain_resource(&self.pack_uniform.lease)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&ticket.pack_storage.lease)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&staging_lease)
            .map_err(|e| e.to_string())?;
        self.targets.pin_frame(pins)?;

        let signal = budget.create_readback_signal().map_err(|e| e.to_string())?;
        budget
            .register_readback(signal.clone())
            .map_err(|e| e.to_string())?;
        let generation = crate::core::frame_resources::FrameDemand::allocate_readback_generation()
            .map_err(|e| e.to_string())?;
        let result = Arc::new(Mutex::new(None));
        let guard = MapGuard {
            result: result.clone(),
            signal,
            finished: false,
        };
        let staging_map = staging.clone();
        encoder.map_buffer_on_submit(&staging_map, wgpu::MapMode::Read, .., move |res| {
            guard.finish(res.map_err(ReadbackCompletionError::Map));
        });

        ticket.next_offset = offset + count;
        ticket.generation = generation;
        ticket.inflight = Some(InflightChunk {
            staging,
            _lease: staging_lease,
            result,
            pixel_offset: offset,
            pixel_count: count,
            generation,
        });
        Ok(())
    }

    pub fn encode_resolve(
        &self,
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

    pub fn encode_resolve_profile(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
        target: TraceResolveTarget<'_>,
        exposure: f32,
        profile: RecipeDisplayProfile,
    ) -> Result<(), String> {
        self.encode_resolve_profile_with_denoise(
            encoder,
            pins,
            budget,
            target,
            exposure,
            profile,
            GpuDenoiseMode::Off,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn encode_resolve_profile_with_denoise(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
        target: TraceResolveTarget<'_>,
        exposure: f32,
        profile: RecipeDisplayProfile,
        denoise: GpuDenoiseMode,
    ) -> Result<(), String> {
        if target.size.0 == 0 || target.size.1 == 0 {
            return Err("Resolve target dimensions must be non-zero".into());
        }
        let scale = crate::display::exposure_gain(exposure)?;
        let Some(presented) = self.presented else {
            return Err("Cannot resolve before first path-traced sweep is presented".into());
        };

        let u_bytes = size_of::<ResolveParamsGpu>() as u64;
        budget
            .reserve_dynamic_upload(u_bytes)
            .map_err(|e| e.to_string())?;

        let device = self.domain.device();
        let display = self
            .cache
            .acquire_display(device, &self.consumer)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&display.lease)
            .map_err(|e| e.to_string())?;

        let active_src = self.denoised_target.as_ref().unwrap_or(&self.targets);
        active_src.pin_frame(pins)?;

        let run_gpu_denoise = denoise != GpuDenoiseMode::Off
            && self.denoised_target.is_none()
            && presented.settings.debug_mode == 0
            && active_src.layers >= 10;

        let mut ws_guard = self.gpu_denoise.lock().unwrap_or_else(|e| e.into_inner());
        let mut use_denoised = false;
        if run_gpu_denoise {
            let need_alloc = ws_guard
                .as_ref()
                .is_none_or(|ws| ws.width != active_src.width || ws.height != active_src.height);
            if need_alloc {
                *ws_guard = Some(GpuDenoiseWorkspace::create(
                    &self.domain,
                    &self.consumer,
                    active_src.width,
                    active_src.height,
                )?);
            }
            if let Some(ws) = ws_guard.as_mut() {
                ws.pin_frame(pins)?;
                let cache_key = (
                    presented.epoch,
                    self.trace_version,
                    denoise,
                    presented.settings.background_mode,
                );
                if ws.cached_key != Some(cache_key) {
                    let steps = denoise.steps();
                    let pass_count = (steps.len() + 2) as u64;
                    let dn_u_bytes = size_of::<DenoiseParamsGpu>() as u64;
                    budget
                        .reserve_dynamic_upload(dn_u_bytes * pass_count)
                        .map_err(|e| e.to_string())?;

                    let premult = u32::from(presented.settings.background_mode != 0);
                    let dn_flags = premult | (1u32 << 1); // bit 1 = structure-aware firefly suppression
                    let weights = denoise.weights();
                    let gx = active_src.width.div_ceil(8);
                    let gy = active_src.height.div_ceil(8);

                    let dispatch_pass = |encoder: &mut wgpu::CommandEncoder,
                                         pins: &mut FramePins,
                                         pipeline: &wgpu::ComputePipeline,
                                         label: &str,
                                         step_size: u32,
                                         in_view: &wgpu::TextureView,
                                         out_view: &wgpu::TextureView|
                     -> Result<(), String> {
                        let params = DenoiseParamsGpu {
                            dims_step: [active_src.width, active_src.height, step_size, dn_flags],
                            weights,
                        };
                        let u_l = lease(
                            &self.domain,
                            &self.consumer,
                            ResourceClass::Upload,
                            dn_u_bytes,
                        )?;
                        let u_b = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some(label),
                            contents: bytemuck::bytes_of(&params),
                            usage: wgpu::BufferUsages::UNIFORM,
                        });
                        pins.retain_resource(&u_l).map_err(|e| e.to_string())?;
                        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some(label),
                            layout: &display.resource.denoise_layout,
                            entries: &[
                                wgpu::BindGroupEntry {
                                    binding: 0,
                                    resource: u_b.as_entire_binding(),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 1,
                                    resource: wgpu::BindingResource::TextureView(
                                        &active_src.output_tex.view,
                                    ),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 2,
                                    resource: wgpu::BindingResource::TextureView(
                                        &active_src.sample_count_tex.view,
                                    ),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 3,
                                    resource: wgpu::BindingResource::TextureView(in_view),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 4,
                                    resource: wgpu::BindingResource::TextureView(out_view),
                                },
                            ],
                        });
                        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                            label: Some(label),
                            timestamp_writes: None,
                        });
                        pass.set_pipeline(pipeline);
                        pass.set_bind_group(0, &bg, &[]);
                        pass.dispatch_workgroups(gx, gy, 1);
                        Ok(())
                    };

                    // Pass 0: prepare + firefly clamp + albedo demodulation -> ping
                    dispatch_pass(
                        encoder,
                        pins,
                        &display.resource.denoise_prepare_pipeline,
                        "render.pathtrace.denoise_prepare",
                        1,
                        &ws.pong.view,
                        &ws.ping.view,
                    )?;
                    let mut current_in_is_pong = false;

                    // Passes 1..N: multi-scale À-Trous wavelet steps
                    for &step in steps {
                        let (in_v, out_v) = if current_in_is_pong {
                            (&ws.pong.view, &ws.ping.view)
                        } else {
                            (&ws.ping.view, &ws.pong.view)
                        };
                        dispatch_pass(
                            encoder,
                            pins,
                            &display.resource.denoise_step_pipeline,
                            "render.pathtrace.denoise_step",
                            step,
                            in_v,
                            out_v,
                        )?;
                        current_in_is_pong = !current_in_is_pong;
                    }

                    // Final pass: albedo remodulation + coverage restore
                    let (in_v, out_v) = if current_in_is_pong {
                        (&ws.pong.view, &ws.ping.view)
                    } else {
                        (&ws.ping.view, &ws.pong.view)
                    };
                    dispatch_pass(
                        encoder,
                        pins,
                        &display.resource.denoise_remodulate_pipeline,
                        "render.pathtrace.denoise_remodulate",
                        1,
                        in_v,
                        out_v,
                    )?;
                    ws.result_is_pong = !current_in_is_pong;
                    ws.cached_key = Some(cache_key);
                }
                use_denoised = true;
            }
        }

        let profile_id = match profile {
            RecipeDisplayProfile::NarkowiczFit => 0u32,
            RecipeDisplayProfile::LinearClamp => 1u32,
        };
        let has_catcher = presented.settings.debug_mode == 0
            && presented.settings.background_mode != 0
            && presented.settings.shadow_catcher.is_some()
            && active_src.layers >= 13;
        let encode_srgb = !target.format.is_srgb()
            && matches!(
                target.format,
                wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm
            );
        let flags =
            u32::from(has_catcher) | (u32::from(encode_srgb) << 1) | (u32::from(use_denoised) << 2);

        let resolve_u = ResolveParamsGpu {
            sizes: [
                active_src.width,
                active_src.height,
                target.size.0,
                target.size.1,
            ],
            modes: [
                profile_id,
                presented.settings.background_mode,
                presented.settings.debug_mode,
                flags,
            ],
            exposure: [scale, 0.0, 0.0, 0.0],
        };
        let u_lease = lease(&self.domain, &self.consumer, ResourceClass::Upload, u_bytes)?;
        let u_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.pathtrace.resolve_uniform"),
            contents: bytemuck::bytes_of(&resolve_u),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        pins.retain_resource(&u_lease).map_err(|e| e.to_string())?;

        let denoised_view = if use_denoised {
            ws_guard
                .as_ref()
                .map_or(&display.resource.dummy_denoised_view, |ws| ws.result_view())
        } else {
            &display.resource.dummy_denoised_view
        };

        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.pathtrace.resolve_bg"),
            layout: &display.resource.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: u_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&active_src.output_tex.view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(denoised_view),
                },
            ],
        });
        drop(ws_guard);

        let render_pipeline = display.resource.render_pipeline_for(device, target.format);

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("render.pathtrace.resolve_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&render_pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.draw(0..3, 0..1);
        Ok(())
    }
}
