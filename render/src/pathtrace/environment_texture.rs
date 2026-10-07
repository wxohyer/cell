//! Borrowed, proven canonical HDR texture to the existing linear environment input.
//! This is a CPU projection, not an asset resolver or a display transform.

use super::{input::TraceEnvironment, prepare};
use cell_3d::asset::{PixelFormat, VerifiedTextureMips};
use std::mem::size_of;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnvironmentTextureParams {
    pub intensity: f32,
    /// Radians, with the same finite-value contract as TraceEnvironment.
    pub rotation: f32,
}
impl Default for EnvironmentTextureParams {
    fn default() -> Self {
        Self {
            intensity: 1.,
            rotation: 0.,
        }
    }
}

/// Additional *simultaneously resident* Host bytes, beyond proof.retained_bytes().
/// Include source blocks, descriptor/maps/strings, Arc control headers and other
/// caller allocations, or admit them independently without double counting.
/// This declaration is not an allocator/RSS bound or an authorization proof.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EnvironmentTextureResidency {
    pub additional_host_bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnvironmentTextureEstimate {
    pub texels: usize,
    /// All proven mip payload capacities and direct metadata, including unused mips.
    pub proof_retained_bytes: u64,
    pub output_retained_bytes: u64,
    pub managed_peak_bytes: u64,
}

fn add(a: u64, b: u64) -> Result<u64, String> {
    a.checked_add(b)
        .ok_or_else(|| "environment texture byte overflow".into())
}

/// Preflight dimensions, format, parameters and actual proof residency before
/// output allocation or pixel scanning. Uses the existing prepare limits and
/// leaves space for its fixed BSDF table; material texels are admitted by prepare.
pub fn estimate_environment_texture(
    proof: &VerifiedTextureMips,
    params: EnvironmentTextureParams,
    residency: EnvironmentTextureResidency,
) -> Result<EnvironmentTextureEstimate, String> {
    let base = proof.first().ok_or("environment texture has no base mip")?;
    if base.format() != PixelFormat::Rgba16Float {
        return Err("Unsupported environment texture format: requires Rgba16Float".into());
    }
    if !params.intensity.is_finite()
        || !(0. ..=1e6).contains(&params.intensity)
        || !params.rotation.is_finite()
    {
        return Err("invalid environment intensity or rotation".into());
    }
    let texels = (base.width as usize)
        .checked_mul(base.height as usize)
        .ok_or("environment texture dimensions overflow")?;
    if texels == 0
        || texels > prepare::MAX_TEXELS.saturating_sub(prepare::BSDF_ENERGY_TEXELS)
        || texels.checked_mul(8) != Some(base.bytes().len())
    {
        return Err("environment texture dimensions or texel budget".into());
    }
    let output_retained_bytes = add(
        (texels as u64)
            .checked_mul(size_of::<[f32; 3]>() as u64)
            .ok_or("environment texture output overflow")?,
        size_of::<TraceEnvironment>() as u64,
    )?;
    let proof_retained_bytes = proof.retained_bytes();
    let managed_peak_bytes = add(
        add(proof_retained_bytes, residency.additional_host_bytes)?,
        output_retained_bytes,
    )?;
    if managed_peak_bytes > prepare::MAX_CPU_BYTES as u64 {
        return Err("environment texture exceeds existing CPU preparation budget".into());
    }
    Ok(EnvironmentTextureEstimate {
        texels,
        proof_retained_bytes,
        output_retained_bytes,
        managed_peak_bytes,
    })
}

/// Read only the base level as row-major equirectangular linear radiance, top +Y.
/// Canonical Texture currently has only TopLeft origin and the sealed decoder
/// guarantees that representation; the proof does not attest authorization or
/// that an arbitrary image was authored as equirectangular. Host chooses that role.
/// Alpha must be finite but is ignored for environment illumination. Negative RGB
/// is rejected (negative zero is preserved), without clamping or tone mapping.
/// Allocation and validation cancellation are checked every 1024 pixels.
pub fn environment_from_texture(
    proof: &VerifiedTextureMips,
    params: EnvironmentTextureParams,
    residency: EnvironmentTextureResidency,
    admitted_peak_bytes: u64,
    cancelled: &dyn Fn() -> bool,
) -> Result<TraceEnvironment, String> {
    let estimate = estimate_environment_texture(proof, params, residency)?;
    if estimate.managed_peak_bytes > admitted_peak_bytes {
        return Err("environment texture exceeds Host admitted peak".into());
    }
    let check = || {
        if cancelled() {
            Err("environment texture cancelled".to_string())
        } else {
            Ok(())
        }
    };
    check()?;
    let base = &proof[0];
    // Reject invalid radiance before output allocation, even though finite half
    // bytes are already certified. This is the environment role's stricter rule.
    for (i, pixel) in base.bytes().chunks_exact(8).enumerate() {
        if i.is_multiple_of(1024) {
            check()?;
        }
        let rgba = decode_pixel(pixel);
        if rgba.iter().any(|v| !v.is_finite()) || rgba[..3].iter().any(|v| *v < 0.) {
            return Err(
                "invalid environment texture radiance: finite nonnegative RGB required".into(),
            );
        }
    }
    check()?;
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(estimate.texels)
        .map_err(|_| "environment texture output allocation failed")?;
    // Vec can receive a capacity above the request. Requalify the real capacity
    // before filling; rejection releases the allocation, never publishes output.
    let actual_output = add(
        (pixels.capacity() as u64)
            .checked_mul(size_of::<[f32; 3]>() as u64)
            .ok_or("environment texture capacity overflow")?,
        size_of::<TraceEnvironment>() as u64,
    )?;
    let actual_peak = add(
        add(
            estimate.proof_retained_bytes,
            residency.additional_host_bytes,
        )?,
        actual_output,
    )?;
    if actual_peak > admitted_peak_bytes || actual_peak > prepare::MAX_CPU_BYTES as u64 {
        return Err("environment texture actual capacity exceeds admitted peak".into());
    }
    for (i, pixel) in base.bytes().chunks_exact(8).enumerate() {
        if i.is_multiple_of(1024) {
            check()?;
        }
        let rgba = decode_pixel(pixel);
        pixels.push([rgba[0], rgba[1], rgba[2]]);
    }
    check()?;
    Ok(TraceEnvironment {
        width: base.width,
        height: base.height,
        pixels,
        intensity: params.intensity,
        rotation: params.rotation,
    })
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
