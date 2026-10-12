//! Proven canonical HDR pixels shared by Raster and optional Trace consumers.
//! No asset resolution, display transform, author state or GPU upload.
use super::{EnvironmentPrepareLimits, PreparedEnvironment, StaticRenderError};
use cell_3d::asset::{PixelFormat, VerifiedTextureMips};
use std::mem::size_of;

#[derive(Debug)]
pub struct RadianceImage {
    pub width: u32,
    pub height: u32,
    /// Row-major linear Rec.709 radiance; top row +Y. Finite alpha was ignored.
    pub pixels: Vec<[f32; 3]>,
}
impl RadianceImage {
    pub fn retained_layout_bytes(&self) -> u64 {
        size_of::<Self>() as u64 + self.pixels.capacity() as u64 * 12
    }
}
/// Additional simultaneous Host residency beyond proof.retained_bytes(): source
/// blocks, descriptor/maps/strings and Arc control headers, or separately admitted
/// Host owners. Not an authorization assertion or allocator/RSS hard bound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EnvironmentTextureResidency {
    pub additional_host_bytes: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RadianceImageEstimate {
    pub texels: usize,
    pub proof_retained_bytes: u64,
    pub output_retained_bytes: u64,
    pub managed_peak_bytes: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RasterEnvironmentTextureEstimate {
    pub radiance: RadianceImageEstimate,
    pub preparation_peak_bytes: u64,
    pub managed_peak_bytes: u64,
}
#[derive(Debug, thiserror::Error)]
pub enum EnvironmentTextureError {
    #[error("{0}")]
    Invalid(&'static str),
    #[error("{0}")]
    Unsupported(&'static str),
    #[error("{0}")]
    Budget(&'static str),
    #[error("environment texture cancelled")]
    Cancelled,
    #[error(transparent)]
    Raster(#[from] StaticRenderError),
}
type Result<T> = std::result::Result<T, EnvironmentTextureError>;

pub(crate) struct DecodeLimits {
    pub max_dimension: u32,
    pub max_texels: u64,
    pub max_rgb_bytes: u64,
    pub max_radiance: f32,
    pub max_peak_bytes: u64,
    /// Includes the consumer's final value/Vec header; Trace keeps its old estimate.
    pub output_value_bytes: u64,
}
fn add(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b).ok_or(EnvironmentTextureError::Budget(
        "environment texture byte overflow",
    ))
}
pub(crate) fn estimate_with_limits(
    proof: &VerifiedTextureMips,
    residency: EnvironmentTextureResidency,
    limits: &DecodeLimits,
) -> Result<RadianceImageEstimate> {
    let base = proof.first().ok_or(EnvironmentTextureError::Invalid(
        "environment texture has no base mip",
    ))?;
    if base.format() != PixelFormat::Rgba16Float {
        return Err(EnvironmentTextureError::Unsupported(
            "Unsupported environment texture format: requires Rgba16Float",
        ));
    }
    let texels = (base.width as usize)
        .checked_mul(base.height as usize)
        .ok_or(EnvironmentTextureError::Budget(
            "environment texture dimensions overflow",
        ))?;
    let rgb_bytes = (texels as u64)
        .checked_mul(12)
        .ok_or(EnvironmentTextureError::Budget(
            "environment texture output overflow",
        ))?;
    if texels == 0
        || base.width > limits.max_dimension
        || base.height > limits.max_dimension
        || texels as u64 > limits.max_texels
        || rgb_bytes > limits.max_rgb_bytes
        || texels.checked_mul(8) != Some(base.bytes().len())
    {
        return Err(EnvironmentTextureError::Budget(
            "environment texture dimensions or texel budget",
        ));
    }
    let output_retained_bytes = add(
        rgb_bytes,
        limits
            .output_value_bytes
            .max(size_of::<RadianceImage>() as u64),
    )?;
    let proof_retained_bytes = proof.retained_bytes();
    let managed_peak_bytes = add(
        add(proof_retained_bytes, residency.additional_host_bytes)?,
        output_retained_bytes,
    )?;
    if managed_peak_bytes > limits.max_peak_bytes {
        return Err(EnvironmentTextureError::Budget(
            "environment texture exceeds existing CPU preparation budget",
        ));
    }
    Ok(RadianceImageEstimate {
        texels,
        proof_retained_bytes,
        output_retained_bytes,
        managed_peak_bytes,
    })
}
fn check(cancelled: &dyn Fn() -> bool) -> Result<()> {
    if cancelled() {
        Err(EnvironmentTextureError::Cancelled)
    } else {
        Ok(())
    }
}
pub(crate) fn decode_with_limits(
    proof: &VerifiedTextureMips,
    residency: EnvironmentTextureResidency,
    limits: &DecodeLimits,
    admitted_peak_bytes: u64,
    cancelled: &dyn Fn() -> bool,
) -> Result<RadianceImage> {
    let estimate = estimate_with_limits(proof, residency, limits)?;
    if estimate.managed_peak_bytes > admitted_peak_bytes {
        return Err(EnvironmentTextureError::Budget(
            "environment texture exceeds Host admitted peak",
        ));
    }
    check(cancelled)?;
    let base = &proof[0];
    for (i, pixel) in base.bytes().as_chunks::<8>().0.iter().enumerate() {
        if i.is_multiple_of(1024) {
            check(cancelled)?;
        }
        let rgba = decode_pixel(pixel);
        if rgba.iter().any(|v| !v.is_finite()) || rgba[..3].iter().any(|v| *v < 0.) {
            return Err(EnvironmentTextureError::Invalid(
                "invalid environment texture radiance: finite nonnegative RGB required",
            ));
        }
        if rgba[..3].iter().any(|v| *v > limits.max_radiance) {
            return Err(EnvironmentTextureError::Unsupported(
                "environment radiance exceeds finite half-float preview range (60000)",
            ));
        }
    }
    check(cancelled)?;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(estimate.texels).map_err(|_| {
        EnvironmentTextureError::Budget("environment texture output allocation failed")
    })?;
    let actual_rgb =
        (pixels.capacity() as u64)
            .checked_mul(12)
            .ok_or(EnvironmentTextureError::Budget(
                "environment texture capacity overflow",
            ))?;
    let actual_output = add(
        actual_rgb,
        limits
            .output_value_bytes
            .max(size_of::<RadianceImage>() as u64),
    )?;
    let actual_peak = add(
        add(
            estimate.proof_retained_bytes,
            residency.additional_host_bytes,
        )?,
        actual_output,
    )?;
    if actual_rgb > limits.max_rgb_bytes
        || actual_peak > admitted_peak_bytes
        || actual_peak > limits.max_peak_bytes
    {
        return Err(EnvironmentTextureError::Budget(
            "environment texture actual capacity exceeds admitted peak",
        ));
    }
    for (i, pixel) in base.bytes().as_chunks::<8>().0.iter().enumerate() {
        if i.is_multiple_of(1024) {
            check(cancelled)?;
        }
        let rgba = decode_pixel(pixel);
        pixels.push([rgba[0], rgba[1], rgba[2]]);
    }
    check(cancelled)?;
    Ok(RadianceImage {
        width: base.width,
        height: base.height,
        pixels,
    })
}
// A new sealed-texture entry may tighten, never enlarge, the existing Raster
// default bounds. Legacy borrowed-f32 PreparedEnvironment::prepare is unchanged.
fn raster_limits(requested: EnvironmentPrepareLimits) -> EnvironmentPrepareLimits {
    let default = EnvironmentPrepareLimits::default();
    EnvironmentPrepareLimits {
        max_dimension: requested.max_dimension.min(default.max_dimension),
        max_pixels: requested.max_pixels.min(default.max_pixels),
        max_source_bytes: requested.max_source_bytes.min(default.max_source_bytes),
        max_packed_bytes: requested.max_packed_bytes.min(default.max_packed_bytes),
    }
}
fn raster_decode_limits(limits: EnvironmentPrepareLimits) -> DecodeLimits {
    DecodeLimits {
        max_dimension: limits.max_dimension,
        max_texels: limits.max_pixels,
        max_rgb_bytes: limits.max_source_bytes,
        max_radiance: 60000.,
        max_peak_bytes: limits.max_source_bytes,
        output_value_bytes: size_of::<RadianceImage>() as u64,
    }
}
/// Raster-only limits apply even in a build with pathtrace enabled. Alpha is
/// finite but ignored. RGB is not clamped/tone-mapped; >60000 is Unsupported.
pub fn estimate_radiance_image(
    proof: &VerifiedTextureMips,
    limits: EnvironmentPrepareLimits,
    residency: EnvironmentTextureResidency,
) -> Result<RadianceImageEstimate> {
    estimate_with_limits(
        proof,
        residency,
        &raster_decode_limits(raster_limits(limits)),
    )
}
pub fn radiance_image_from_texture(
    proof: &VerifiedTextureMips,
    limits: EnvironmentPrepareLimits,
    residency: EnvironmentTextureResidency,
    admitted_peak_bytes: u64,
    cancelled: &dyn Fn() -> bool,
) -> Result<RadianceImage> {
    decode_with_limits(
        proof,
        residency,
        &raster_decode_limits(raster_limits(limits)),
        admitted_peak_bytes,
        cancelled,
    )
}
/// During prefiltering the proven source, Host residency, one RGB Vec and the
/// existing packed preparation output coexist. Count 12N exactly once. The total
/// ceiling is existing source allowance + existing fixed preparation peak.
pub fn estimate_raster_environment_texture(
    proof: &VerifiedTextureMips,
    limits: EnvironmentPrepareLimits,
    residency: EnvironmentTextureResidency,
) -> Result<RasterEnvironmentTextureEstimate> {
    let limits = raster_limits(limits);
    if limits.max_packed_bytes < EnvironmentPrepareLimits::default().max_packed_bytes {
        return Err(EnvironmentTextureError::Budget(
            "environment texture packed preparation budget",
        ));
    }
    let radiance = estimate_with_limits(proof, residency, &raster_decode_limits(limits))?;
    let preparation_peak_bytes = PreparedEnvironment::managed_peak_bytes() as u64;
    let managed_peak_bytes = add(radiance.managed_peak_bytes, preparation_peak_bytes)?;
    // radiance.managed_peak_bytes already checked against the source allowance.
    // This addition does not grant extra space for source/proof/caller owners.
    Ok(RasterEnvironmentTextureEstimate {
        radiance,
        preparation_peak_bytes,
        managed_peak_bytes,
    })
}
/// Consume sealed canonical pixels through the unchanged, existing prefilter.
/// Does not contain intensity/rotation; Host reuses this immutable prepared value
/// and updates only StudioEnvironment view parameters for those changes.
pub fn prepare_environment_from_texture(
    proof: &VerifiedTextureMips,
    limits: EnvironmentPrepareLimits,
    residency: EnvironmentTextureResidency,
    admitted_peak_bytes: u64,
    cancelled: &dyn Fn() -> bool,
) -> Result<PreparedEnvironment> {
    let limits = raster_limits(limits);
    let estimate = estimate_raster_environment_texture(proof, limits, residency)?;
    if estimate.managed_peak_bytes > admitted_peak_bytes {
        return Err(EnvironmentTextureError::Budget(
            "environment texture exceeds Host admitted peak",
        ));
    }
    let image = decode_with_limits(
        proof,
        residency,
        &raster_decode_limits(limits),
        admitted_peak_bytes - estimate.preparation_peak_bytes,
        cancelled,
    )?;
    let prepared =
        PreparedEnvironment::prepare(image.width, image.height, &image.pixels, limits, cancelled)?;
    let actual_prepared = prepared.retained_layout_bytes() as u64 + 2 * size_of::<usize>() as u64;
    let actual_peak = add(
        add(
            add(
                estimate.radiance.proof_retained_bytes,
                residency.additional_host_bytes,
            )?,
            image.retained_layout_bytes(),
        )?,
        actual_prepared,
    )?;
    let ceiling = add(limits.max_source_bytes, estimate.preparation_peak_bytes)?;
    if actual_prepared > estimate.preparation_peak_bytes
        || actual_peak > admitted_peak_bytes
        || actual_peak > ceiling
    {
        return Err(EnvironmentTextureError::Budget(
            "environment texture actual prepared capacity exceeds admitted peak",
        ));
    }
    check(cancelled)?;
    Ok(prepared)
}

fn decode_pixel(bytes: &[u8]) -> [f32; 4] {
    std::array::from_fn(|i| half(u16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]])))
}
fn half(bits: u16) -> f32 {
    let sign = u32::from(bits & 0x8000) << 16;
    let exponent = u32::from((bits >> 10) & 31);
    let mantissa = u32::from(bits & 1023);
    let value = match (exponent, mantissa) {
        (0, 0) => sign,
        (0, m) => {
            let highest = 31 - m.leading_zeros();
            sign | ((highest + 103) << 23) | ((m << (23 - highest)) & 0x7fffff)
        }
        (31, m) => sign | 0x7f800000 | (m << 13),
        (e, m) => sign | ((e + 112) << 23) | (m << 13),
    };
    f32::from_bits(value)
}
