//! Window-independent, bounded GPU path tracing. Hosts own encoders, submission and polling.
use super::{
    TraceAbi,
    input::TraceCamera,
    job::{StaticRecipeConfig, StaticRecipeProfile},
    prepare::PreparedScene,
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
use cell_3d::render_recipe::RecipeDisplayProfile;
use std::collections::BTreeMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use wgpu::util::DeviceExt;
mod cpu_metadata;
mod diagnostics;
mod validation;
pub use diagnostics::TraceDiagnosticSummary;
use diagnostics::{PublicationValidation, ReadbackOrigin, SnapshotStamp, VerifiedSweepProof};
mod instance_refit;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod thin_interval_legacy_raw_tests;

#[cfg(test)]
mod dynamic_admission_tests;
#[cfg(test)]
mod presentation_tests;

/// Validate the complete batch before touching an existing pending queue.
/// Anisotropic energy tables are frozen by (roughness, strength) at prepare;
/// patching their factors cannot preserve that qualification or the metal domain.
fn queue_material_factor_updates(
    scene: &PreparedScene,
    pending: &mut BTreeMap<usize, [f32; 4]>,
    updates: &[(usize, f32, f32)],
) -> Result<(), String> {
    for &(index, metallic, roughness) in updates {
        let Some(material) = scene.materials.get(index) else {
            return Err(
                "Material preview factors require a valid index and finite 0–1 values".into(),
            );
        };
        if !metallic.is_finite()
            || !roughness.is_finite()
            || !(0.0..=1.0).contains(&metallic)
            || !(0.0..=1.0).contains(&roughness)
        {
            return Err(
                "Material preview factors require a valid index and finite 0–1 values".into(),
            );
        }
        if material.emission[3] > 0. {
            return Err(
                "Anisotropic material changes require a fresh qualified scene and energy table"
                    .into(),
            );
        }
    }
    for &(index, metallic, roughness) in updates {
        let mut factors = scene.materials[index].factors;
        factors[0] = metallic;
        factors[1] = roughness;
        pending.insert(index, factors);
    }
    Ok(())
}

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
    {
        return Err("Invalid tracing settings".into());
    }
    Ok(())
}

/// Borrowed capability check against the actual prepared scene. Never changes
/// authored quality or creates an alternate scene/Host capability authority.
pub fn validate_scene_settings(
    scene: &PreparedScene,
    settings: TraceSettings,
) -> Result<(), String> {
    validate_settings(settings)?;
    if scene.has_solid()
        && (settings.debug_mode != 0
            || settings.shadow_catcher.is_some()
            || settings.grounded_background.is_some()
            || settings.diffuse_bounces < settings.max_bounces
            || settings.glossy_bounces < settings.max_bounces)
    {
        return Err(
            "Solid glass requires Beauty with full D/G depth and no catcher/grounded background"
                .into(),
        );
    }
    if scene.has_thin_transmission() {
        validate_thin_settings(settings)?;
    }
    if scene.has_clearcoat() && scene.controlled_r1.is_none() {
        validate_ordinary_coat_settings(settings)?;
    }
    Ok(())
}
pub(super) fn validate_ordinary_coat_settings(settings: TraceSettings) -> Result<(), String> {
    validate_settings(settings)?;
    if settings.diffuse_bounces < settings.max_bounces
        || settings.glossy_bounces < settings.max_bounces
        || settings.roulette_start < settings.max_bounces
        || settings.debug_mode != 0
        || settings.shadow_catcher.is_some()
        || settings.grounded_background.is_some()
    {
        return Err("Clearcoat requires D/G/RR >= max bounces and Beauty without catcher or grounded background; author value retained".into());
    }
    Ok(())
}
fn validate_thin_settings(settings: TraceSettings) -> Result<(), String> {
    if settings.diffuse_bounces < settings.max_bounces
        || settings.glossy_bounces < settings.max_bounces
        || settings.roulette_start < settings.max_bounces
        || settings.debug_mode != 0
        || settings.background_mode != 0
        || settings.shadow_catcher.is_some()
        || settings.grounded_background.is_some()
    {
        return Err("Thin transmission requires D/G/RR >= max bounces and raw HDR without debug, catcher or grounded background".into());
    }
    Ok(())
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
    pub diagnostics: TraceDiagnosticSummary,
    pub debug_mode: u32,
    pub background_mode: u32,
}
impl TraceImage {
    pub fn validate_diagnostics(&self) -> Result<(), String> {
        self.diagnostics.validate(self.invalid_samples)
    }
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

fn accumulate_diagnostics(
    epoch: u32,
    counts: [u32; 4],
    invalid_samples: &mut u64,
    diagnostics: &mut TraceDiagnosticSummary,
) -> Result<(), String> {
    if counts[1] != epoch {
        return Ok(());
    }
    if counts[2] > 255 {
        return Err("invalid shader sample counter layout".into());
    }
    *invalid_samples = invalid_samples
        .checked_add(u64::from(counts[2]))
        .ok_or("invalid sample summary overflow")?;
    diagnostics.include_observed(counts[3]);
    Ok(())
}

/// Historical semantic record projection, retained at its original field offsets.
pub const HISTORICAL_PIXEL_BYTES: usize = 80;
/// Actual working accumulation and raw snapshot stride, including guides and diagnostics.
pub const ACCUMULATION_PIXEL_BYTES: usize = 96;
/// Published HDR means and receiver statistics; never used for raw snapshots or guides.
pub const PRESENTATION_PIXEL_BYTES: usize = 32;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Pixel {
    sum: [f32; 4],
    count: [u32; 4],
    catcher: [f32; 4],
    albedo: [f32; 4],
    normal: [f32; 4],
    compensation: [f32; 4],
}
const _: () = {
    assert!(std::mem::size_of::<Pixel>() == ACCUMULATION_PIXEL_BYTES);
    assert!(std::mem::offset_of!(Pixel, count) == 16);
    assert!(std::mem::offset_of!(Pixel, catcher) == 32);
    assert!(std::mem::offset_of!(Pixel, albedo) == 48);
    assert!(std::mem::offset_of!(Pixel, normal) == 64);
    assert!(std::mem::offset_of!(Pixel, compensation) == HISTORICAL_PIXEL_BYTES);
};

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct PresentationPixel {
    mean: [f32; 4],
    catcher: [f32; 4],
}
const _: () = {
    assert!(std::mem::size_of::<PresentationPixel>() == PRESENTATION_PIXEL_BYTES);
    assert!(std::mem::offset_of!(PresentationPixel, catcher) == 16);
};

/// Retained callback outcome has no owned diagnostic heap. Keep the original
/// wgpu error so its Display/source remains available at the Host boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
enum ReadbackCompletionError {
    Map(wgpu::BufferAsyncError),
    Discarded,
}
impl std::fmt::Display for ReadbackCompletionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Map(error) => std::fmt::Display::fmt(error, f),
            Self::Discarded => f.write_str("Readback encoder was discarded before submission"),
        }
    }
}
impl std::error::Error for ReadbackCompletionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Map(error) => Some(error),
            Self::Discarded => None,
        }
    }
}
type ReadbackCompletionResult = Result<(), ReadbackCompletionError>;

pub struct ReadbackTicket {
    buffer: wgpu::Buffer,
    result: Arc<Mutex<Option<ReadbackCompletionResult>>>,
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
    validation_origin: Option<ReadbackOrigin>,
    summary_spp: Option<u32>,
}
impl ReadbackTicket {
    /// Scalar identity of the real encoded copy. Mapping and acceptance are later events.
    pub fn encoded_identity(&self) -> super::job_work::EncodedReadbackWork {
        super::job_work::EncodedReadbackWork {
            ticket_generation: self.generation,
            epoch: self.epoch,
            width: self.width,
            height: self.height,
            raw_bytes: if self.is_validation_summary() {
                validation::SUMMARY_BYTES
            } else {
                self.width as u64 * self.height as u64 * std::mem::size_of::<Pixel>() as u64
            },
            requires_verified_sweep: self.validation_origin.is_some(),
        }
    }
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
        if let Err(error) = result {
            // Formatting belongs to the existing Host failure path, never to
            // the driver callback or the retained ticket result allocation.
            return Some(Err(error.to_string()));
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
            let mut diagnostics = TraceDiagnosticSummary::default();
            for bytes in view.as_chunks::<{ std::mem::size_of::<Pixel>() }>().0 {
                let p = bytemuck::pod_read_unaligned::<Pixel>(bytes);
                if p.compensation.iter().any(|v| !v.is_finite()) {
                    return Err("CPU readback contains nonfinite compensation".into());
                }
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
                accumulate_diagnostics(
                    self.epoch,
                    p.count,
                    &mut invalid_samples,
                    &mut diagnostics,
                )?;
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
                    diagnostics,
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
    pub(in crate::pathtrace) fn requires_verified_sweep(&self) -> bool {
        self.validation_origin.is_some()
    }
    /// Private proof comes only from this ticket's actual mapped bytes. The
    /// ordinary public poll API intentionally returns no publication authority.
    pub(in crate::pathtrace) fn poll_verified_with_admission<G>(
        &mut self,
        expected_spp: u32,
        admit: impl FnOnce(usize) -> Result<G, String>,
    ) -> Option<Result<(TraceImage, G, VerifiedSweepProof), String>> {
        let result = self.poll_with_admission(admit)?;
        Some(result.and_then(|(image, guard)| {
            image.validate_diagnostics()?;
            if image.pixels.iter().flatten().any(|v| !v.is_finite()) {
                return Err("Validated snapshot contains nonfinite radiance".into());
            }
            if expected_spp == 0 || image.samples.iter().any(|spp| *spp != expected_spp) {
                return Err("Thin readback is not the requested completed whole sweep".into());
            }
            let origin = self
                .validation_origin
                .as_ref()
                .ok_or("Readback has no thin snapshot origin")?;
            Ok((image, guard, origin.verified(expected_spp)))
        }))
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
        Some(result.map_err(|error| error.to_string()))
    }
}
struct MapGuard {
    result: Arc<Mutex<Option<ReadbackCompletionResult>>>,
    signal: Arc<GpuReadbackSignal>,
    finished: bool,
}
impl MapGuard {
    fn finish(mut self, result: ReadbackCompletionResult) {
        *self.result.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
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
fn map_completion(guard: MapGuard) -> impl FnOnce(Result<(), wgpu::BufferAsyncError>) + 'static {
    move |result| guard.finish(result.map_err(ReadbackCompletionError::Map))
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
fn scene_minimum_bytes(abi: TraceAbi) -> &'static [usize] {
    match abi {
        TraceAbi::Compact4 => &[288, 16, 16],
        // Triangle, nodes, instances, materials, lights, texture/HDR, BSDF.
        // Runtime arrays still require one full element when lights are empty.
        TraceAbi::Extended8 => &[288, 48, 160, super::prepare::MATERIAL_BYTES, 80, 16, 16],
    }
}
fn scene_buffer_count(abi: TraceAbi) -> usize {
    scene_minimum_bytes(abi).len()
}
fn reserve_scene_buffers(count: usize) -> Result<Vec<ManagedBuffer>, String> {
    let mut buffers = Vec::new();
    buffers
        .try_reserve_exact(count)
        .map_err(|_| "Cannot allocate scene buffer metadata")?;
    if buffers.capacity() != count {
        return Err("Scene buffer metadata capacity exceeds declared layout".into());
    }
    Ok(buffers)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DispatchSource {
    Uniform,
    Scene(usize),
    Accumulation,
}
fn dispatch_source(scene_count: usize, slot: usize) -> DispatchSource {
    if slot == 0 || slot > scene_count + 1 {
        DispatchSource::Uniform
    } else if slot == scene_count + 1 {
        DispatchSource::Accumulation
    } else {
        DispatchSource::Scene(slot - 1)
    }
}
struct TraceDispatchBindings<'a> {
    entries: [wgpu::BindGroupEntry<'a>; 9],
    len: usize,
}
impl<'a> TraceDispatchBindings<'a> {
    fn new(
        abi: TraceAbi,
        uniform: &'a wgpu::Buffer,
        scene: &'a [ManagedBuffer],
        accumulation: &'a wgpu::Buffer,
    ) -> Result<Self, String> {
        let count = scene_buffer_count(abi);
        if scene.len() != count {
            return Err("Scene buffer count differs from tracing ABI".into());
        }
        Ok(Self {
            entries: std::array::from_fn(|slot| {
                let buffer = match dispatch_source(count, slot) {
                    DispatchSource::Uniform => uniform,
                    DispatchSource::Scene(index) => &scene[index].buffer,
                    DispatchSource::Accumulation => accumulation,
                };
                wgpu::BindGroupEntry {
                    binding: slot as u32,
                    resource: buffer.as_entire_binding(),
                }
            }),
            len: count + 2,
        })
    }
    fn as_slice(&self) -> &[wgpu::BindGroupEntry<'a>] {
        &self.entries[..self.len]
    }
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
    validated_stamp: Option<SnapshotStamp>,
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
impl PublicationReceipt {
    /// Cancellation withdraws publication, not ownership of an in-flight copy.
    /// Retire only its real completion/abandonment; never advance the front.
    fn retire_cancelled(pending: &mut Option<Self>) -> bool {
        if pending
            .as_ref()
            .is_some_and(|receipt| receipt.cancelled && receipt.state.load(Ordering::Acquire) != 0)
        {
            *pending = None;
            true
        } else {
            false
        }
    }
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
fn upload_completion(guard: UploadGuard) -> impl FnOnce() + Send + 'static {
    move || {
        guard.0.store(1, Ordering::Release);
    }
}

#[cfg(test)]
mod cancelled_publication_tests {
    use super::*;

    #[test]
    fn cancelled_copy_waits_for_real_callback_and_never_retires_live_publication() {
        for cancelled in [false, true] {
            for completed in [false, true] {
                let state = Arc::new(std::sync::atomic::AtomicU8::new(0));
                let mut pending = Some(PublicationReceipt {
                    metadata: PresentationMetadata {
                        width: 1,
                        height: 1,
                        epoch: 1,
                        debug_mode: 0,
                        background_mode: 0,
                        camera: TraceCamera::default(),
                        settings: TraceSettings::default(),
                        host_view_tag: 0,
                        validated_stamp: None,
                    },
                    state: state.clone(),
                    cancelled,
                    denoise_serial: None,
                });
                let callback = upload_completion(UploadGuard(state.clone()));
                assert!(!PublicationReceipt::retire_cancelled(&mut pending));
                assert!(
                    pending.is_some(),
                    "an in-flight copy must retain its receipt"
                );
                if completed {
                    callback();
                } else {
                    drop(callback);
                }
                assert_eq!(state.load(Ordering::Acquire), if completed { 1 } else { 2 });
                assert_eq!(
                    PublicationReceipt::retire_cancelled(&mut pending),
                    cancelled
                );
                if !cancelled {
                    assert!(
                        pending.is_some(),
                        "normal publication must keep its own completion path"
                    );
                    pending.as_mut().unwrap().cancelled = true;
                    assert!(PublicationReceipt::retire_cancelled(&mut pending));
                }
                assert!(pending.is_none());
                assert_eq!(Arc::strong_count(&state), 1);
                assert!(!PublicationReceipt::retire_cancelled(&mut pending));
            }
        }
    }
}

fn static_tracer_restrictions_clear(
    refit_pristine: bool,
    queued: [bool; 7],
    denoise_serial: u64,
    host_view_tag: u64,
) -> bool {
    refit_pristine && !queued.into_iter().any(|v| v) && denoise_serial == 1 && host_view_tag == 0
}
#[cfg(test)]
mod static_profile_tests {
    use super::*;
    #[test]
    fn every_private_queue_and_retained_presentation_rejects_static_profile() {
        assert!(static_tracer_restrictions_clear(true, [false; 7], 1, 0));
        for index in 0..7 {
            let mut queued = [false; 7];
            queued[index] = true;
            assert!(!static_tracer_restrictions_clear(true, queued, 1, 0));
        }
        assert!(!static_tracer_restrictions_clear(false, [false; 7], 1, 0));
        assert!(!static_tracer_restrictions_clear(true, [false; 7], 2, 0));
        assert!(!static_tracer_restrictions_clear(true, [false; 7], 1, 1));
        // Base-upload receipts and scene-use callback counts are legal progress,
        // so this ongoing restriction predicate intentionally does not accept them.
    }
}

/// Read-only compiled transport identity derived from the actual prepared source.
/// This is not authoring state or permission to render an unqualified source.
/// Its fields are private: callers cannot supply a bare bool or arbitrary override.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceTransportSpecialization {
    thin: bool,
    coat: bool,
    controlled_r1: bool,
    rough_lambert: bool,
    rough_pbr: bool,
    solid: bool,
    advanced_surface: bool,
}
impl TraceTransportSpecialization {
    pub fn for_prepared(scene: &PreparedScene) -> Self {
        Self {
            thin: scene.has_thin_transmission(),
            coat: scene.has_clearcoat(),
            controlled_r1: scene.controlled_r1.is_some(),
            rough_lambert: scene.has_rough_lambert(),
            rough_pbr: scene.has_rough_pbr(),
            solid: scene.has_solid(),
            advanced_surface: scene.has_advanced_surface(),
        }
    }
    pub fn is_solid(self) -> bool {
        self.solid
    }
    pub fn is_thin(self) -> bool {
        self.thin
    }
    pub fn is_coated(self) -> bool {
        self.coat
    }
    pub fn is_rough_lambert(self) -> bool {
        self.rough_lambert
    }
    pub fn is_rough_pbr(self) -> bool {
        self.rough_pbr
    }
    /// Immutable closure capability selected from the checked prepared owner.
    pub fn has_advanced_surface(self) -> bool {
        self.advanced_surface
    }
    pub(in crate::pathtrace) fn key_index(self, abi: TraceAbi) -> usize {
        self.transport_key_index(abi) + if self.advanced_surface { 10 } else { 0 }
    }
    fn transport_key_index(self, abi: TraceAbi) -> usize {
        if self.solid {
            return if abi == TraceAbi::Compact4 { 8 } else { 9 };
        }
        if self.controlled_r1 {
            return match abi {
                TraceAbi::Compact4 => 6,
                TraceAbi::Extended8 => 7,
            };
        }
        let base = match abi {
            TraceAbi::Compact4 => 0,
            TraceAbi::Extended8 => 3,
        };
        base + if self.coat { 2 } else { usize::from(self.thin) }
    }
    pub(in crate::pathtrace) fn source(self, abi: TraceAbi) -> &'static str {
        if self.controlled_r1 {
            match abi {
                TraceAbi::Compact4 => super::CONTROLLED_R1_COMPACT_SOURCE,
                TraceAbi::Extended8 => super::CONTROLLED_R1_EXTENDED_SOURCE,
            }
        } else {
            super::shader_sources_for_abi(abi)[0].1
        }
    }
    pub(in crate::pathtrace) fn entry(self) -> &'static str {
        if self.controlled_r1 {
            "controlled_r1_trace_main"
        } else {
            "trace_main"
        }
    }
    pub(in crate::pathtrace) fn constants(self) -> &'static [(&'static str, f64)] {
        const OPAQUE: [[(&str, f64); 3]; 2] = [
            [
                ("CELL_THIN_TRANSPORT", 0.0),
                ("CELL_COAT_TRANSPORT", 0.0),
                ("CELL_ADVANCED_SURFACE", 0.0),
            ],
            [
                ("CELL_THIN_TRANSPORT", 0.0),
                ("CELL_COAT_TRANSPORT", 0.0),
                ("CELL_ADVANCED_SURFACE", 1.0),
            ],
        ];
        const THIN: [[(&str, f64); 3]; 2] = [
            [
                ("CELL_THIN_TRANSPORT", 1.0),
                ("CELL_COAT_TRANSPORT", 0.0),
                ("CELL_ADVANCED_SURFACE", 0.0),
            ],
            [
                ("CELL_THIN_TRANSPORT", 1.0),
                ("CELL_COAT_TRANSPORT", 0.0),
                ("CELL_ADVANCED_SURFACE", 1.0),
            ],
        ];
        const COAT: [[(&str, f64); 3]; 2] = [
            [
                ("CELL_THIN_TRANSPORT", 0.0),
                ("CELL_COAT_TRANSPORT", 1.0),
                ("CELL_ADVANCED_SURFACE", 0.0),
            ],
            [
                ("CELL_THIN_TRANSPORT", 0.0),
                ("CELL_COAT_TRANSPORT", 1.0),
                ("CELL_ADVANCED_SURFACE", 1.0),
            ],
        ];
        const SOLID: [[(&str, f64); 4]; 2] = [
            [
                ("CELL_THIN_TRANSPORT", 0.0),
                ("CELL_COAT_TRANSPORT", 0.0),
                ("CELL_SOLID_TRANSPORT", 1.0),
                ("CELL_ADVANCED_SURFACE", 0.0),
            ],
            [
                ("CELL_THIN_TRANSPORT", 0.0),
                ("CELL_COAT_TRANSPORT", 0.0),
                ("CELL_SOLID_TRANSPORT", 1.0),
                ("CELL_ADVANCED_SURFACE", 1.0),
            ],
        ];
        let capability = usize::from(self.advanced_surface);
        if self.solid {
            &SOLID[capability]
        } else if self.controlled_r1 {
            &OPAQUE[capability]
        } else if self.coat {
            &COAT[capability]
        } else if self.thin {
            &THIN[capability]
        } else {
            &OPAQUE[capability]
        }
    }
}

/// Explicit four/eight storage ABI, no float atomics, texture arrays or ray queries.
pub struct PathTracer {
    domain: Arc<DeviceResources>,
    consumer: ConsumerLease,
    scene: Arc<PreparedScene>,
    instance_refit: instance_refit::InstanceRefitState,
    scene_uses: Arc<AtomicU64>,
    actual_abi: TraceAbi,
    scene_buffers: Vec<ManagedBuffer>,
    accumulation: ManagedBuffer,
    /// One already admitted trace uniform, reused by publication without another upload.
    publication_uniform: Option<ManagedBuffer>,
    presentation_front: ManagedBuffer,
    presentation_back: ManagedBuffer,
    presentation: Option<PresentationMetadata>,
    pending_publication: Option<PublicationReceipt>,
    pending_denoise: Option<DenoiseUpload>,
    denoise_copy_receipt: Option<DenoiseCopyReceipt>,
    next_denoise_serial: u64,
    pending_material_patches: BTreeMap<usize, [f32; 4]>,
    material_patch_receipt: Option<MaterialPatchReceipt>,
    pipeline_cache: Arc<super::pipelines::PipelineCache>,
    trace: crate::core::shared_gpu_pool::SharedGpuAcquire<super::pipelines::TracePipeline>,
    display: crate::core::shared_gpu_pool::SharedGpuAcquire<super::pipelines::DisplayPipeline>,
    resolve_pipeline: Option<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    width: u32,
    height: u32,
    epoch: u32,
    configuration: Option<(TraceCamera, TraceSettings)>,
    host_view_tag: u64,
    uploaded: u64,
    upload_total: u64,
    pending_upload: Option<UploadReceipt>,
    publication_validation: PublicationValidation,
    static_profile: Option<Arc<StaticRecipeProfile>>,
}
impl PathTracer {
    /// Prepare only the device-local compiled key derived from a checked source.
    /// The returned owner retains no Scene, pixels, author fields or permission.
    /// Web starts one detached asynchronous backend creation and the Host polls
    /// this owner; cancellation withdraws interest without dropping its Promise.
    pub fn prepare_pipeline(
        domain: Arc<DeviceResources>,
        scene: &PreparedScene,
        abi: TraceAbi,
    ) -> Result<super::TracePipelinePreparation, String> {
        if !domain.budget().is_valid() {
            return Err("Trace pipeline device is invalid".into());
        }
        let capabilities = super::TraceCapabilities::from_device(domain.device());
        if !capabilities.supported {
            return Err(capabilities.reason.expect("unsupported reason"));
        }
        if abi == TraceAbi::Extended8
            && domain
                .device()
                .limits()
                .max_storage_buffers_per_shader_stage
                < 8
        {
            return Err("Extended8 pipeline requires eight compute storage buffers".into());
        }
        let specialization = TraceTransportSpecialization::for_prepared(scene);
        let cache = domain.shared(|| super::pipelines::PipelineCache::new(domain.budget().clone()));
        #[cfg(not(target_arch = "wasm32"))]
        let _transaction = domain.allocation_transaction();
        cache.prepare(&domain, abi, specialization)
    }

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
        if scene.controlled_r1.is_some() {
            return Err("Controlled rough tracing requires its qualified Recipe factory".into());
        }
        Self::new_owned_profile(domain, scene, width, height, abi)
    }
    pub(in crate::pathtrace) fn new_owned_profile(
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
        #[cfg(target_arch = "wasm32")]
        {
            let specialization = TraceTransportSpecialization::for_prepared(&scene);
            let cache =
                domain.shared(|| super::pipelines::PipelineCache::new(domain.budget().clone()));
            if !cache.is_trace_ready(abi, specialization) {
                return Err(
                    "Trace pipeline requires asynchronous preparation before creating the job"
                        .into(),
                );
            }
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
        let minimum_bytes = scene_minimum_bytes(abi);
        // Reserve/check managed metadata before this constructor creates any GPU buffer.
        let mut scene_buffers = reserve_scene_buffers(minimum_bytes.len())?;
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
            std::mem::size_of::<PresentationPixel>() as u64,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            ResourceClass::ViewTarget,
            "raytrace complete presentation front",
        )?;
        let presentation_back = allocate_buffer(
            &domain,
            &consumer,
            std::mem::size_of::<PresentationPixel>() as u64,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            ResourceClass::ViewTarget,
            "raytrace complete presentation back",
        )?;
        let specialization = TraceTransportSpecialization::for_prepared(&scene);
        let pipeline_cache =
            domain.shared(|| super::pipelines::PipelineCache::new(domain.budget().clone()));
        let (trace, display) = {
            let _transaction = domain.allocation_transaction();
            let trace = pipeline_cache
                .trace(domain.device(), &consumer, abi, specialization)
                .map_err(|e| e.to_string())?;
            let display = pipeline_cache
                .display(domain.device(), &consumer)
                .map_err(|e| e.to_string())?;
            (trace, display)
        };
        Ok(Self {
            domain,
            consumer,
            scene,
            instance_refit: Default::default(),
            scene_uses: Arc::new(AtomicU64::new(0)),
            actual_abi: abi,
            scene_buffers,
            accumulation,
            publication_uniform: None,
            presentation_front,
            presentation_back,
            presentation: None,
            pending_publication: None,
            pending_denoise: None,
            denoise_copy_receipt: None,
            next_denoise_serial: 1,
            pending_material_patches: BTreeMap::new(),
            material_patch_receipt: None,
            pipeline_cache,
            trace,
            display,
            resolve_pipeline: None,
            width,
            height,
            epoch: 1,
            configuration: None,
            host_view_tag: 0,
            uploaded: 0,
            upload_total,
            pending_upload: None,
            publication_validation: PublicationValidation::default(),
            static_profile: None,
        })
    }
    pub(in crate::pathtrace) fn validate_requested_settings(
        &self,
        settings: TraceSettings,
    ) -> Result<(), String> {
        validate_scene_settings(&self.scene, settings)
    }
    pub(in crate::pathtrace) fn requires_verified_sweeps(&self) -> bool {
        self.scene.has_thin_transmission() || self.scene.has_clearcoat() || self.scene.has_solid()
    }
    pub(in crate::pathtrace) fn invalidate_verified_sweep(&mut self) {
        self.publication_validation.invalidate();
        if self.requires_verified_sweeps() {
            self.presentation = None;
            if let Some(receipt) = &mut self.pending_publication {
                receipt.cancelled = true;
            }
        }
    }
    pub(in crate::pathtrace) fn fail_verified_sweep(&mut self) {
        self.publication_validation.fail();
        self.presentation = None;
        if let Some(receipt) = &mut self.pending_publication {
            receipt.cancelled = true;
        }
    }
    pub(in crate::pathtrace) fn request_sweep_validation(
        &mut self,
        spp: u32,
    ) -> Result<(), String> {
        if self.requires_verified_sweeps() {
            self.publication_validation.request_readback(spp)?;
        }
        Ok(())
    }
    pub(in crate::pathtrace) fn expected_validation_spp(&self) -> Option<u32> {
        self.requires_verified_sweeps()
            .then(|| self.publication_validation.expected_spp())
            .flatten()
    }
    pub(in crate::pathtrace) fn can_encode_validation_readback(&self) -> bool {
        self.expected_validation_spp().is_some()
            && self.scene_uses.load(Ordering::Acquire) == 0
            && self.uploaded == self.upload_total
            && self.pending_upload.is_none()
            && !self.instance_refit_pending()
            && self.pending_material_patches.is_empty()
            && self.material_patch_receipt.is_none()
    }
    fn stamp_is_current(&self, stamp: SnapshotStamp) -> bool {
        stamp.matches(
            self.epoch,
            self.publication_validation.mutation(),
            self.size(),
        )
    }
    pub(in crate::pathtrace) fn validate_readback_origin(
        &self,
        ticket: &ReadbackTicket,
        camera: TraceCamera,
        settings: TraceSettings,
        size: (u32, u32),
    ) -> Result<(), String> {
        if self.requires_verified_sweeps() && ticket.validation_origin.is_none() {
            return Err(
                "Thin tracer cannot validate a readback from another unqualified owner".into(),
            );
        }
        if let Some(origin) = &ticket.validation_origin {
            if !self.requires_verified_sweeps()
                || !Arc::ptr_eq(&origin.owner, &self.scene_uses)
                || origin.epoch != self.epoch
                || origin.mutation != self.publication_validation.mutation()
                || (origin.width, origin.height) != self.size()
                || self.size() != size
                || self.configuration != Some((camera, settings))
            {
                return Err(
                    "Thin readback belongs to a stale epoch, mutation or tracer owner".into(),
                );
            }
        }
        Ok(())
    }
    pub(in crate::pathtrace) fn accept_verified_sweep(
        &mut self,
        proof: VerifiedSweepProof,
    ) -> Result<(), String> {
        if !self.requires_verified_sweeps()
            || !Arc::ptr_eq(&proof.owner, &self.scene_uses)
            || !self.stamp_is_current(proof.stamp)
        {
            return Err(
                "Validated thin snapshot belongs to a stale tracer owner or generation".into(),
            );
        }
        self.publication_validation.accept(proof.stamp)
    }
    pub(in crate::pathtrace) fn verified_publication_ready(&self) -> bool {
        self.publication_validation
            .ready()
            .is_some_and(|s| self.stamp_is_current(s))
            && self.pending_publication.is_none()
            && self.scene_uses.load(Ordering::Acquire) == 0
    }
    pub(in crate::pathtrace) fn finish_verified_without_presentation(&mut self) {
        self.publication_validation.finish_without_copy();
    }
    pub(in crate::pathtrace) fn verified_sweep_complete(
        &self,
        spp: u32,
        presentation: bool,
    ) -> bool {
        self.publication_validation
            .completed()
            .is_some_and(|stamp| {
                self.stamp_is_current(stamp)
                    && stamp.spp >= spp
                    && (!presentation
                        || self
                            .presentation
                            .is_some_and(|p| p.validated_stamp == Some(stamp)))
            })
    }
    pub(in crate::pathtrace) fn thin_sampling_ready(&self) -> bool {
        self.publication_validation.can_sample() && self.scene_uses.load(Ordering::Acquire) == 0
    }
    pub(super) fn static_recipe_identity(&self) -> Arc<AtomicU64> {
        self.scene_uses.clone()
    }
    pub(super) fn attach_static_recipe_profile(&mut self, profile: Arc<StaticRecipeProfile>) {
        debug_assert!(self.static_profile.is_none());
        self.static_profile = Some(profile);
    }
    fn static_recipe_queues_empty(&self) -> bool {
        static_tracer_restrictions_clear(
            self.instance_refit.is_static_pristine(),
            [
                !self.pending_material_patches.is_empty(),
                self.material_patch_receipt.is_some(),
                self.pending_denoise.is_some(),
                self.denoise_copy_receipt.is_some(),
                self.presentation.is_some(),
                self.pending_publication.is_some(),
                self.resolve_pipeline.is_some(),
            ],
            self.next_denoise_serial,
            self.host_view_tag,
        )
    }
    pub(super) fn validate_static_recipe_pristine(
        &self,
        config: &StaticRecipeConfig,
    ) -> Result<(), String> {
        if self.static_profile.is_some()
            || !self.static_recipe_queues_empty()
            || self.configuration.is_some()
            || self.uploaded != 0
            || self.pending_upload.is_some()
            || self.scene_uses.load(Ordering::Acquire) != 0
            || self.epoch != 1
            || config.epoch != self.epoch
            || config.abi != self.actual_abi
            || config.size != self.size()
        {
            return Err("Static recipe requires a fresh unmodified tracer".into());
        }
        if let Some(owner) = self.scene.controlled_r1 {
            if owner.camera != config.camera
                || owner.settings != config.settings
                || owner.size != config.size
                || owner.spp != config.target_spp
                || config.tile_pixels != 4096
            {
                return Err(
                    "Controlled rough Recipe configuration differs from its source qualification"
                        .into(),
                );
            }
        }
        validate_scene_settings(&self.scene, config.settings)?;
        self.scene.validate_solid_camera(config.camera)?;
        self.validate_effective_environment(config.settings)
    }
    pub(super) fn matches_static_recipe_profile(&self, profile: &Arc<StaticRecipeProfile>) -> bool {
        let c = profile.config;
        self.static_profile
            .as_ref()
            .is_some_and(|p| Arc::ptr_eq(p, profile))
            && Arc::ptr_eq(&self.domain, &profile.domain)
            && Arc::ptr_eq(&self.scene_uses, &profile.tracer_identity)
            && self.actual_abi == c.abi
            && self.size() == c.size
            && self.epoch == c.epoch
            && self
                .configuration
                .is_none_or(|v| v == (c.camera, c.settings))
            && self.static_recipe_queues_empty()
    }
    fn check_static_recipe_work(&self) -> Result<(), String> {
        if self.scene.controlled_r1.is_some() && self.static_profile.is_none() {
            return Err(
                "Controlled rough work requires the original qualified Recipe owner".into(),
            );
        }
        if let Some(p) = &self.static_profile {
            p.check_active()?;
            if !self.matches_static_recipe_profile(p) {
                return Err(p.reject());
            }
        }
        Ok(())
    }
    fn check_static_recipe_frame(&self, budget: &FrameResourceBudget) -> Result<(), String> {
        self.check_static_recipe_work()?;
        if let Some(profile) = &self.static_profile {
            profile.validate_frame(budget)?;
        }
        Ok(())
    }
    fn reject_static_recipe_operation(&self) -> Result<(), String> {
        match &self.static_profile {
            Some(p) => Err(p.reject()),
            None => Ok(()),
        }
    }
    fn validate_effective_environment(&self, settings: TraceSettings) -> Result<(), String> {
        let effective = self.scene.env_intensity * settings.environment_intensity;
        if !effective.is_finite()
            || !(self.scene.env_radiance_max * effective).is_finite()
            || !(self.scene.env_rotation + settings.environment_rotation).is_finite()
        {
            return Err("Invalid effective static recipe environment".into());
        }
        Ok(())
    }
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
    pub fn shared_pipeline_stats(&self) -> super::TracePipelinePoolStats {
        self.pipeline_cache.stats()
    }
    pub fn actual_abi(&self) -> TraceAbi {
        self.actual_abi
    }
    /// Selected once from the immutable qualified scene. Refits and supported
    /// material patches cannot change this transport specialization.
    pub fn compiled_transport(&self) -> TraceTransportSpecialization {
        TraceTransportSpecialization::for_prepared(&self.scene)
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
        if let Some(p) = &self.static_profile {
            p.violate();
            return;
        }
        if self.host_view_tag != tag {
            self.invalidate_verified_sweep();
        }
        self.host_view_tag = tag;
    }
    /// Reuses immutable scene buffers and pipelines. A smaller working image retains capacity.
    /// The previous completed front image stays visible until a new complete sweep is published.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), String> {
        self.reject_static_recipe_operation()?;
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
    pub(in crate::pathtrace) fn retire_cancelled_publication(&mut self) -> bool {
        PublicationReceipt::retire_cancelled(&mut self.pending_publication)
    }
    /// Stops a queued publication from replacing the front image, while still draining its GPU
    /// completion. Working samples remain available for a requested readback or later resume.
    pub fn discard_pending_publication(&mut self) {
        if let Some(p) = &self.static_profile {
            p.violate();
            return;
        }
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
            || (self.requires_verified_sweeps() && receipt.metadata.validated_stamp.is_none())
            || receipt.metadata.validated_stamp.is_some_and(|stamp| {
                !self.stamp_is_current(stamp) || !self.publication_validation.copy_matches(stamp)
            })
            || receipt.metadata.epoch != self.epoch
            || (receipt.metadata.width, receipt.metadata.height) != (self.width, self.height)
        {
            if let Some(stamp) = receipt.metadata.validated_stamp {
                self.publication_validation.copy_abandoned(stamp);
            }
            return false;
        }
        if let Some(stamp) = receipt.metadata.validated_stamp {
            self.publication_validation.copy_finished(stamp);
        }
        std::mem::swap(&mut self.presentation_front, &mut self.presentation_back);
        self.presentation = Some(receipt.metadata);
        true
    }
    /// Hosts call this only after encoding an entire sweep for one camera/settings/size epoch.
    /// Packing and sampling share queue order; front swaps only after packing completes.
    /// Returns false while an earlier publication is in flight, without discarding its receipt.
    pub fn encode_publish(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
    ) -> Result<bool, String> {
        self.reject_static_recipe_operation()?;
        if self.instance_refit_pending() {
            return Ok(false);
        }
        // Explicit raw presentation wins over queued derived pixels. A prior GPU copy must
        // still finish/abandon before its shared back buffer can be reused.
        self.retire_denoise();
        if !self.poll_denoise_copy() {
            return Ok(false);
        }
        if self.pending_publication.is_some() {
            return Ok(false);
        }
        let validated_stamp = if self.requires_verified_sweeps() {
            let stamp = self
                .publication_validation
                .ready()
                .ok_or("Thin publication requires a verified current whole-sweep readback")?;
            if !self.stamp_is_current(stamp) {
                return Err("Thin publication proof is stale".into());
            }
            if self.scene_uses.load(Ordering::Acquire) != 0 {
                return Ok(false);
            }
            Some(stamp)
        } else {
            None
        };
        let Some((camera, settings)) = self.configuration else {
            return Ok(false);
        };
        if !pins.belongs_to(self.domain.budget()) {
            return Err("Raytrace frame belongs to another device".into());
        }
        let uniform = self
            .publication_uniform
            .as_ref()
            .ok_or("Publication requires the current admitted trace parameters")?;
        let max_dispatch = self.domain.device().limits().max_compute_workgroups_per_dimension;
        if max_dispatch == 0 {
            return Err("Presentation packing requires compute dispatch support".into());
        }
        let groups = (self.width * self.height).div_ceil(64);
        let dispatch = (groups.min(max_dispatch), groups.div_ceil(max_dispatch));
        if dispatch.1 > max_dispatch {
            return Err("Presentation packing exceeds dispatch limit".into());
        }
        let bytes = self.accumulation_copy_bytes();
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
        pins.retain_resource(&self.trace.lease)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&uniform.lease)
            .map_err(|e| e.to_string())?;
        let group = self
            .domain
            .device()
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("raytrace presentation pack bindings"),
                layout: &self.trace.resource.pack_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: self.accumulation.buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.presentation_back.buffer.as_entire_binding(),
                    },
                ],
            });
        if let Some(stamp) = validated_stamp {
            self.publication_validation.begin_copy(stamp);
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("raytrace publish HDR means"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.trace.resource.pack_pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(dispatch.0, dispatch.1, 1);
        drop(pass);
        let state = Arc::new(std::sync::atomic::AtomicU8::new(0));
        let guard = UploadGuard(state.clone());
        encoder.on_submitted_work_done(upload_completion(guard));
        self.track_scene_use(encoder)?;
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
                validated_stamp,
            },
            state,
            cancelled: false,
            denoise_serial: None,
        });
        Ok(true)
    }
    /// Invalidates pixels lazily in the shader. A dropped encoder cannot lose a required clear.
    pub fn reset(&mut self) {
        if let Some(p) = &self.static_profile {
            p.violate();
            return;
        }
        self.invalidate_verified_sweep();
        self.retire_denoise();
        self.epoch = self.epoch.checked_add(1).expect("raytrace epoch exhausted");
        self.configuration = None;
        self.publication_uniform = None;
    }
    /// Compatibility name for the Job publication counter: counts packed output bytes,
    /// not the unchanged Pixel96 raw readback or total pack-pass memory traffic.
    pub(in crate::pathtrace) fn accumulation_copy_bytes(&self) -> u64 {
        self.width as u64 * self.height as u64 * std::mem::size_of::<PresentationPixel>() as u64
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
        self.reject_static_recipe_operation()?;
        if self.requires_verified_sweeps() {
            return Err(
                "Verified glass/coat denoised publication lacks a qualified source snapshot".into(),
            );
        }
        if self.instance_refit_pending() {
            return Err("Instance refit is pending".into());
        }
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
        image.validate_diagnostics()?;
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
        if self.instance_refit_pending() {
            return false;
        }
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
        self.reject_static_recipe_operation()?;
        if self.requires_verified_sweeps() {
            return Err(
                "Verified glass/coat denoised publication lacks a qualified source snapshot".into(),
            );
        }
        if !self.poll_denoise_copy() || self.pending_publication.is_some() {
            return Ok(false);
        }
        if self.instance_refit_pending() {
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
            / std::mem::size_of::<PresentationPixel>() as u64) as usize)
            .min(total_pixels - first_pixel);
        if count == 0 {
            return Ok(false);
        }
        let image = upload.image.clone();
        let serial = upload.serial;
        let _admission = admit(
            count
                .checked_mul(std::mem::size_of::<PresentationPixel>())
                .and_then(|n| n.checked_add(std::mem::size_of::<Vec<PresentationPixel>>()))
                .ok_or("denoised upload layout overflow")?,
        )?;
        let mut packed = Vec::new();
        packed
            .try_reserve_exact(count)
            .map_err(|_| "denoised upload allocation failed")?;
        if packed.capacity() != count {
            return Err("Denoised upload capacity exceeds admitted layout".into());
        }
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
            let catcher = image.shadow_catcher.as_ref().map_or([0.; 3], |v| v[index]);
            if let Err(error) = validate_catcher_mean(catcher, mean[3]) {
                self.retire_denoise();
                return Err(error.into());
            }
            let albedo = image.albedo.as_ref().map_or([0.; 3], |v| v[index]);
            let normal = image.normals.as_ref().map_or([0.; 3], |v| v[index]);
            // 派生输入仍校验 guide；展示不保存它们，原始快照只读工作累积。
            let guide_coverage = if image.background_mode == 0 {
                1.
            } else {
                mean[3].min(1.)
            };
            if let Err(error) = validate_guide_mean(albedo, normal, guide_coverage) {
                self.retire_denoise();
                return Err(error.into());
            }
            packed.push(PresentationPixel {
                mean: [mean[0], mean[1], mean[2], mean[3].min(1.0)],
                catcher: [catcher[0], catcher[1], catcher[2], 0.],
            });
        }
        let total_bytes = total_pixels as u64 * std::mem::size_of::<PresentationPixel>() as u64;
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
            first_pixel as u64 * std::mem::size_of::<PresentationPixel>() as u64,
            bytes.len() as u64,
        );
        let state = Arc::new(std::sync::atomic::AtomicU8::new(0));
        let guard = UploadGuard(state.clone());
        encoder.on_submitted_work_done(upload_completion(guard));
        self.track_scene_use(encoder)?;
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
                    validated_stamp: None,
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
    /// Active anisotropic materials need fresh preparation with a matching energy table.
    pub fn queue_material_factors(&mut self, updates: &[(usize, f32, f32)]) -> Result<(), String> {
        if self.scene.has_solid() {
            return Err("Solid glass material changes require a fresh qualified scene".into());
        }
        self.reject_static_recipe_operation()?;
        if self.requires_verified_sweeps() {
            return Err(
                "Controlled transmission/clearcoat material patches are unsupported; prepare a new validated scene"
                    .into(),
            );
        }
        queue_material_factor_updates(&self.scene, &mut self.pending_material_patches, updates)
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
                    16 * (self.scene.record_offsets[2] as u64
                        + *index as u64 * super::prepare::MATERIAL_RECORDS as u64
                        + 2),
                ),
                TraceAbi::Extended8 => (
                    3,
                    *index as u64 * super::prepare::MATERIAL_BYTES as u64 + 32,
                ),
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
        encoder.on_submitted_work_done(upload_completion(guard));
        let all_encoded = count == self.pending_material_patches.len();
        self.track_scene_use(encoder)?;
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
        pins.retain_resource(&self.trace.lease)
            .map_err(|e| e.to_string())?;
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
        work: &mut super::job_work::EncodedJobWork,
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
                work.scene_upload_bytes += count;
                offset += count;
                allowed -= count;
                // A later span can fail admission. Already encoded copies must
                // still have a receipt and scene-use fence before returning Err.
                let state = Arc::new(std::sync::atomic::AtomicU8::new(0));
                let guard = UploadGuard(state.clone());
                encoder.on_submitted_work_done(upload_completion(guard));
                self.track_scene_use(encoder)?;
                self.pending_upload = Some(UploadReceipt { end: offset, state });
            }
            base += size;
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
        self.encode_batch_with_work(
            encoder,
            pins,
            budget,
            camera,
            settings,
            tile,
            &mut Default::default(),
        )
    }

    pub(in crate::pathtrace) fn encode_batch_with_work(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
        camera: TraceCamera,
        settings: TraceSettings,
        tile: TraceTile,
        work: &mut super::job_work::EncodedJobWork,
    ) -> Result<bool, String> {
        self.check_static_recipe_frame(budget)?;
        if let Some(p) = &self.static_profile {
            if camera != p.config.camera
                || settings != p.config.settings
                || tile.count > p.config.tile_pixels
            {
                return Err(p.reject());
            }
        }
        validate_scene_settings(&self.scene, settings)?;
        if self.requires_verified_sweeps() {
            if self.publication_validation.failed() {
                return Err(
                    "Thin sweep validation failed; reset with a supported view before sampling"
                        .into(),
                );
            }
            if self
                .configuration
                .is_some_and(|old| old != (camera, settings))
            {
                self.reset();
            }
            if !self.thin_sampling_ready() {
                return Ok(false);
            }
        }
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
        if !self.advance_upload(encoder, pins, budget, work)? {
            return Ok(false);
        }
        work.unclassified_work_path |= self.instance_refit_pending();
        if !self.advance_instance_refit(encoder, pins, budget)? {
            return Ok(false);
        }
        work.unclassified_work_path |=
            !self.pending_material_patches.is_empty() || self.material_patch_receipt.is_some();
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
        validate_settings(settings)?;
        self.scene.validate_solid_camera(camera)?;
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
        let bounds = self
            .applied_instance_refit()
            .map_or(self.scene.bounds(), |v| v.bounds());
        let light_power = self
            .applied_instance_refit()
            .map_or(self.scene.light_power, |v| v.light_power);
        let extent = bounds[1]
            .iter()
            .zip(bounds[0])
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
                light_power[0],
                light_power[1],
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
                u32::from(self.scene.has_thin_transmission()),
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
        #[cfg(all(test, not(target_arch = "wasm32")))]
        thin_interval_legacy_raw_tests::capture_uniform(&uniform);
        if self.requires_verified_sweeps() {
            self.publication_validation.invalidate();
            if self.publication_validation.failed() {
                return Err("Thin snapshot mutation counter exhausted".into());
            }
        }
        let uniform = self.uniform(bytemuck::bytes_of(&uniform), pins, budget)?;
        let entries = TraceDispatchBindings::new(
            self.actual_abi,
            &uniform.buffer,
            &self.scene_buffers,
            &self.accumulation.buffer,
        )?;
        let group = self
            .domain
            .device()
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("raytrace dispatch"),
                layout: &self.trace.resource.layout,
                entries: entries.as_slice(),
            });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("raytrace tile"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.trace.resource.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(tile.count.div_ceil(64), 1, 1);
        drop(pass);
        self.track_scene_use(encoder)?;
        if self.static_profile.is_none() {
            self.publication_uniform = Some(uniform);
        }
        Ok(true)
    }
    fn uniform(
        &self,
        bytes: &[u8],
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
    ) -> Result<ManagedBuffer, String> {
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
        Ok(ManagedBuffer {
            buffer,
            lease: allocation,
        })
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
        self.reject_static_recipe_operation()?;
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
        pins.retain_resource(&self.display.lease)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&self.presentation_front.lease)
            .map_err(|e| e.to_string())?;
        let device = self.domain.device();
        if self.resolve_pipeline.as_ref().is_none_or(|p| p.0 != format) {
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("raytrace resolve"),
                layout: Some(&self.display.resource.pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &self.display.resource.shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.display.resource.shader,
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
            validated_stamp: None,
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
                layout: &self.display.resource.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.buffer.as_entire_binding(),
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
        self.check_static_recipe_frame(budget)?;
        if self.instance_refit_pending() {
            return Err("Instance refit is pending; readback is gated".into());
        }
        if self.requires_verified_sweeps() && !self.can_encode_validation_readback() {
            return Err(
                "Thin readback requires a completed sweep and retired prior scene uses".into(),
            );
        }
        let validation_origin = self.requires_verified_sweeps().then(|| ReadbackOrigin {
            owner: self.scene_uses.clone(),
            epoch: self.epoch,
            mutation: self.publication_validation.mutation(),
            width: self.width,
            height: self.height,
        });
        // A restricted frame rejects a second signal before buffer/result
        // allocation, pins or callback registration can create another owner.
        let signal = budget
            .create_readback_signal()
            .map_err(|error| error.to_string())?;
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
        budget
            .register_readback(signal.clone())
            .map_err(|e| e.to_string())?;
        encoder.copy_buffer_to_buffer(&self.accumulation.buffer, 0, &buffer.buffer, 0, size);
        let guard = MapGuard {
            result: result.clone(),
            signal: signal.clone(),
            finished: false,
        };
        encoder.map_buffer_on_submit(
            &buffer.buffer,
            wgpu::MapMode::Read,
            ..,
            map_completion(guard),
        );
        self.track_scene_use(encoder)?;
        Ok(ReadbackTicket {
            buffer: buffer.buffer,
            result,
            signal,
            _lease: buffer.lease,
            width: self.width,
            height: self.height,
            consumed: false,
            validation_origin,
            summary_spp: None,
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

#[cfg(test)]
mod diagnostic_settings_tests {
    use super::*;
    #[test]
    fn production_trace_controlled_pack_and_validation_share_actual96_pixel_layout() {
        for source in [
            super::super::INTEGRATOR_SOURCE,
            super::super::EXTENDED_INTEGRATOR_SOURCE,
            super::super::CONTROLLED_R1_COMPACT_SOURCE,
            super::super::CONTROLLED_R1_EXTENDED_SOURCE,
            super::super::PRESENTATION_PACK_SOURCE,
            super::super::VALIDATION_SOURCE,
        ] {
            let module = wgpu::naga::front::wgsl::parse_str(source)
                .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
            wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .unwrap();
            let ty = module
                .types
                .iter()
                .find(|(_, ty)| ty.name.as_deref() == Some("Pixel"))
                .unwrap()
                .1;
            let wgpu::naga::TypeInner::Struct { members, span } = &ty.inner else {
                panic!("all production Pixel consumers must keep the actual struct");
            };
            assert_eq!(*span as usize, ACCUMULATION_PIXEL_BYTES);
            assert_eq!(
                members
                    .iter()
                    .map(|m| (m.name.as_deref().unwrap(), m.offset))
                    .collect::<Vec<_>>(),
                [
                    ("sum", 0),
                    ("count", 16),
                    ("catcher", 32),
                    ("albedo", 48),
                    ("normal", 64),
                    ("compensation", 80)
                ]
            );
        }
        assert!(super::super::CONTROLLED_R1_COMPACT_SOURCE.contains(
            "fn controlled_r1_trace_main(@builtin(global_invocation_id) id:vec3<u32>) {\n solid_lane_index=id.x%64u;"));
        assert!(super::super::CONTROLLED_R1_EXTENDED_SOURCE.contains(
            "fn controlled_r1_trace_main(@builtin(global_invocation_id) id:vec3<u32>) {\n solid_lane_index=id.x%64u;"));
        for source in [
            super::super::INTEGRATOR_SOURCE,
            super::super::CONTROLLED_R1_COMPACT_SOURCE,
        ] {
            assert!(source.contains("solid_lane_index=id.x%64u;"));
            assert!(
                source.contains("let adjusted=pixel_round_observed(value-(*pixel).compensation);")
            );
            assert!(source.contains("let next=pixel_round_observed(previous+adjusted);"));
            assert!(source.contains("let raised=pixel_round_observed(next-previous);"));
            assert!(source.contains("let compensation=pixel_round_observed(raised-adjusted);"));
            assert_eq!(
                source
                    .matches("var<workgroup> solid_rounding_slots:")
                    .count(),
                1
            );
        }
    }
    #[test]
    fn accumulation96_preserves_historical80_prefix_and_zero_compensation() {
        let pixel = Pixel {
            sum: [1., 2., 3., 4.],
            count: [5, 6, 7, 8],
            catcher: [9., 10., 11., 12.],
            albedo: [13., 14., 15., 16.],
            normal: [17., 18., 19., 20.],
            compensation: [0.; 4],
        };
        let actual = bytemuck::bytes_of(&pixel);
        assert_eq!(actual.len(), 96);
        assert_eq!(std::mem::offset_of!(Pixel, sum), 0);
        assert_eq!(std::mem::offset_of!(Pixel, compensation), 80);
        let historical: Vec<u8> = [
            bytemuck::cast_slice(&pixel.sum),
            bytemuck::cast_slice(&pixel.count),
            bytemuck::cast_slice(&pixel.catcher),
            bytemuck::cast_slice(&pixel.albedo),
            bytemuck::cast_slice(&pixel.normal),
        ]
        .concat();
        assert_eq!(&actual[..HISTORICAL_PIXEL_BYTES], historical);
        assert!(actual[HISTORICAL_PIXEL_BYTES..].iter().all(|v| *v == 0));
        assert!(bytemuck::bytes_of(&Pixel::zeroed()).iter().all(|v| *v == 0));
        // Working accumulation and raw snapshots retain the actual 96-byte stride;
        // publication has its own smaller record and does not change these limits.
        assert_eq!(16 * 16 * std::mem::size_of::<Pixel>(), 24_576);
        assert_eq!(
            (u32::MAX as u64)
                .checked_mul(u32::MAX as u64)
                .and_then(|v| v.checked_mul(std::mem::size_of::<Pixel>() as u64)),
            None
        );
    }
    #[test]
    fn independent_ieee_kahan_model_preserves_two_sums_and_improves_repetition() {
        // CPU arithmetic specification only: actual shader/compiler results are
        // separately required by the frozen GPU mirror and historical raw gates.
        fn step(sum: &mut f32, compensation: &mut f32, value: f32) {
            let adjusted = value - *compensation;
            let next = *sum + adjusted;
            *compensation = (next - *sum) - adjusted;
            *sum = next;
        }
        for values in [[0.3_f32, 0.6_f32], [1., 1.0e-6], [1.0e20, 1.], [0., 0.]] {
            let (mut sum, mut compensation) = (0., 0.);
            step(&mut sum, &mut compensation, values[0]);
            assert_eq!(sum.to_bits(), values[0].to_bits());
            step(&mut sum, &mut compensation, values[1]);
            assert_eq!(sum.to_bits(), (values[0] + values[1]).to_bits());
        }
        for value in [0.3_f32, 0.6_f32, 0.9_f32] {
            let (mut sum, mut compensation, mut plain) = (0., 0., 0_f32);
            for _ in 0..64 {
                step(&mut sum, &mut compensation, value);
                plain += value;
            }
            assert!(
                (f64::from(sum / 64.) - f64::from(value)).abs()
                    <= (f64::from(plain / 64.) - f64::from(value)).abs()
            );
            assert_eq!((sum / 64.).to_bits(), value.to_bits());
            assert!(compensation.is_finite());
        }
    }
    #[test]
    fn thin_settings_gate_preserves_exact_values_and_rejects_each_unsupported_axis() {
        let valid = TraceSettings {
            max_bounces: 4,
            diffuse_bounces: 4,
            glossy_bounces: 4,
            roulette_start: 4,
            ..Default::default()
        };
        validate_thin_settings(valid).unwrap();
        let changed: [fn(&mut TraceSettings); 7] = [
            |s| s.diffuse_bounces = 3,
            |s| s.glossy_bounces = 3,
            |s| s.roulette_start = 3,
            |s| s.debug_mode = 1,
            |s| s.background_mode = 1,
            |s| {
                s.shadow_catcher = Some(cell_3d::render_recipe::ShadowCatcher { ground_height: 0. })
            },
            |s| s.grounded_background = Some(Default::default()),
        ];
        for mutate in changed {
            let mut invalid = valid;
            mutate(&mut invalid);
            let before = invalid;
            assert!(validate_thin_settings(invalid).is_err());
            assert_eq!(invalid, before);
        }
        assert_eq!(valid.max_bounces, 4);
    }
    #[test]
    fn borrowed_scene_gate_leaves_real_opaque_default_quality_legal() {
        use super::super::input::*;
        let scene = TraceScene {
            meshes: vec![TraceMesh {
                name: "diagnostic settings triangle".into(),
                geometry: cell_3d::asset::DecodedPrimitive {
                    positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
                    normals: None,
                    tangents: None,
                    texcoords: vec![],
                    colors: None,
                    joints: None,
                    weights: None,
                    indices: vec![0, 1, 2],
                },
            }],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world: IDENTITY,
            }],
            materials: vec![TraceMaterial::default()],
            ..Default::default()
        };
        let prepared = super::super::prepare::prepare(&scene).unwrap();
        assert!(!prepared.has_thin_transmission());
        let settings = TraceSettings::default();
        validate_scene_settings(&prepared, settings).unwrap();
        assert!(settings.diffuse_bounces < settings.max_bounces);
        assert!(
            validate_scene_settings(
                &prepared,
                TraceSettings {
                    max_bounces: 0,
                    ..settings
                }
            )
            .is_err()
        );
    }
    #[test]
    fn mapped_count_summary_ignores_old_epoch_and_keeps_current_faults() {
        let mut invalid = 0;
        let mut summary = TraceDiagnosticSummary::default();
        accumulate_diagnostics(7, [9, 6, 999, u32::MAX], &mut invalid, &mut summary).unwrap();
        assert_eq!((invalid, summary.bits()), (0, 0));
        accumulate_diagnostics(
            7,
            [2, 7, 255, TraceDiagnosticSummary::BSDF],
            &mut invalid,
            &mut summary,
        )
        .unwrap();
        accumulate_diagnostics(7, [2, 7, 1, 512], &mut invalid, &mut summary).unwrap();
        assert_eq!(invalid, 256);
        assert_eq!(summary.known_bits(), TraceDiagnosticSummary::BSDF);
        assert_eq!(summary.unknown_bits(), 512);
        assert!(summary.validate(invalid).is_err());
        assert!(accumulate_diagnostics(7, [2, 7, 256, 0], &mut invalid, &mut summary).is_err());
    }
    #[test]
    fn same_epoch_summary_keeps_unknown_bits_and_legacy_invalid_independent() {
        let mut summary = TraceDiagnosticSummary::default();
        summary.include_observed(TraceDiagnosticSummary::QUERY);
        summary.include_observed(TraceDiagnosticSummary::BSDF);
        summary.include_observed(1 << 20);
        assert_eq!(summary.known_bits(), 2 | 64);
        assert_eq!(summary.unknown_bits(), 1 << 20);
        assert!(summary.validate(0).is_err());
        assert!(TraceDiagnosticSummary::default().validate(1).is_err());
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "tracer/controlled_r1_gpu_tests.rs"]
mod controlled_r1_gpu_tests;
