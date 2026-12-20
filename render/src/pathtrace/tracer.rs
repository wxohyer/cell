//! GPU 路径追踪器门面：定义追踪设置、图像/诊断结构与 PathTracer 状态，并聚合目标资源、回读、初始化与编码子模块。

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
/// Maximum bytes per pixel, with both guides and shadow catcher.
pub const SNAPSHOT_RECORD_BYTES: usize = 56;
pub const SNAPSHOT_CHUNK_BYTES: usize = 8 * 1024 * 1024;
/// Guaranteed single-chunk pixel count. Smaller layouts fit more pixels.
pub const SNAPSHOT_CHUNK_PIXELS: u32 = (SNAPSHOT_CHUNK_BYTES / SNAPSHOT_RECORD_BYTES) as u32;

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

/// Live preview curves do not extend the serialized recipe format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraceDisplayProfile {
    Recipe(RecipeDisplayProfile),
    Filmic,
}

impl From<RecipeDisplayProfile> for TraceDisplayProfile {
    fn from(profile: RecipeDisplayProfile) -> Self {
        Self::Recipe(profile)
    }
}

/// Display-only background override applied during HDR resolve without resampling.
/// Only takes effect when the traced view was rendered with a non-environment background
/// (`TraceSettings::background_mode != 0`), so primary coverage is available in alpha.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum TraceResolveBackground {
    /// Keep `TraceSettings::background_mode` unchanged.
    #[default]
    Default,
    /// Force transparent premultiplied RGBA output.
    Transparent,
    /// Composite over a solid linear RGB color.
    Solid([f32; 3]),
    /// Composite over a vertical linear RGB gradient with optional subtle radial vignette.
    StudioGradient {
        top: [f32; 3],
        bottom: [f32; 3],
        vignette: f32,
    },
}

/// Display-only filters. Sharpening applies to native-size GPU or CPU
/// denoised output, leaving raw, diagnostic and resampled views untouched.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TraceResolveFilters {
    pub denoise: GpuDenoiseMode,
    /// Contrast-limited detail strength in [0, 1]. Zero disables it.
    pub sharpness: f32,
    /// Optional zero-resample background override.
    pub background: TraceResolveBackground,
    /// Multiplier in [0, 1] applied to shadow-catcher attenuation at resolve time.
    pub shadow_opacity: f32,
}

impl Default for TraceResolveFilters {
    fn default() -> Self {
        Self {
            denoise: GpuDenoiseMode::Off,
            sharpness: 0.0,
            background: TraceResolveBackground::Default,
            shadow_opacity: 1.0,
        }
    }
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
            Self::Standard => [2.6, 72.0, 0.25, 0.92],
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
    /// First eligible scatter (zero-based). A value >= max_bounces disables roulette.
    pub roulette_start: u32,
    /// Use gentler surface roulette and keep mirror, transmission and medium events.
    /// Transient viewport policy only. Authored recipes use the original estimator.
    pub conservative_roulette: bool,
    /// Opt-in only for interactive presentation. Counts remain actual samples per pixel.
    pub adaptive_background: bool,
    pub environment_rotation: f32,
    pub environment_intensity: f32,
    /// 0 beauty, 1 world shading normals, 2 scene-relative depth.
    pub debug_mode: u32,
    /// Camera background: 0 environment, 1 white, 2 linear 18% grey, 3 black, 4 transparent.
    pub background_mode: u32,
    /// Exclude analytic softboxes from camera rays only. Lighting and reflections remain active.
    pub hide_rect_lights_from_camera: bool,
    /// Secondary glossy filter strength (`0.0..=1.0`). Sets the glossy PDF threshold
    /// and the roughness floor after diffuse scattering, capped at 0.5.
    /// Zero disables filtering unless the normal filter imposes a minimum.
    pub filter_glossy: f32,
    /// Visible lights and one-scatter contributions (`0.0` = no clamp).
    pub clamp_direct: f32,
    /// Contributions after two or more scatters (`0.0` = no clamp).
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
            conservative_roulette: false,
            adaptive_background: false,
            environment_rotation: 0.0,
            environment_intensity: 1.0,
            debug_mode: 0,
            background_mode: 0,
            hide_rect_lights_from_camera: false,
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
            .checked_mul(readback::snapshot_pixel_bytes(debug_mode, shadow_catcher))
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

/// A private destination until the last copy's tracked batch completes.
struct DenoisedUpload {
    image: Arc<TraceImage>,
    target: Option<ManagedTexture>,
    next_pixel: u32,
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
    denoised_target: Option<ManagedTexture>,
    gpu_denoise: Mutex<Option<GpuDenoiseWorkspace>>,
    trace_version: u64,
    pending_denoised: Option<DenoisedUpload>,
    pending_refit: Option<Arc<InstanceRefitCandidate>>,
    pending_material_patches: BTreeMap<usize, (f32, f32)>,

    epoch: u32,
    host_view_tag: u64,
    needs_gpu_clear: bool,
    presented: Option<PresentedView>,
    pending_publication: Option<(PresentedView, Arc<AtomicU8>)>,
}

mod encode_and_resolve;
mod gpu_targets;
mod readback;
mod setup_and_state;

use gpu_targets::{
    AccumulationTargets, DenoiseParamsGpu, GpuDenoiseWorkspace, ManagedBuffer, ManagedTexture,
    ResolveParamsGpu, TraceParamsGpu, UtilityParamsGpu,
};
pub use readback::ReadbackTicket;
use readback::{InflightChunk, MapGuard, ReadbackCompletionError};
