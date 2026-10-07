//! Optional Trace wrapper around the shared sealed HDR radiance decoder.
use super::{input::TraceEnvironment, prepare};
use crate::three_d::environment_texture::{DecodeLimits, decode_with_limits, estimate_with_limits};
pub use crate::three_d::environment_texture::{
    EnvironmentTextureResidency, RadianceImageEstimate as EnvironmentTextureEstimate,
};
use cell_3d::asset::VerifiedTextureMips;
use std::mem::size_of;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnvironmentTextureParams {
    pub intensity: f32,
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
fn limits() -> DecodeLimits {
    DecodeLimits {
        max_dimension: u32::MAX,
        max_texels: prepare::MAX_TEXELS.saturating_sub(prepare::BSDF_ENERGY_TEXELS) as u64,
        max_rgb_bytes: prepare::MAX_CPU_BYTES as u64,
        max_radiance: f32::MAX,
        max_peak_bytes: prepare::MAX_CPU_BYTES as u64,
        output_value_bytes: size_of::<TraceEnvironment>() as u64,
    }
}
fn parameters(params: EnvironmentTextureParams) -> Result<(), String> {
    if !params.intensity.is_finite()
        || !(0. ..=1e6).contains(&params.intensity)
        || !params.rotation.is_finite()
    {
        Err("invalid environment intensity or rotation".into())
    } else {
        Ok(())
    }
}
/// Keeps the original Trace header/peak estimate and direct prepare bounds.
/// Subsequent full scene/material/CDF preparation requires separate admission.
pub fn estimate_environment_texture(
    proof: &VerifiedTextureMips,
    params: EnvironmentTextureParams,
    residency: EnvironmentTextureResidency,
) -> Result<EnvironmentTextureEstimate, String> {
    let estimate = estimate_with_limits(proof, residency, &limits()).map_err(|e| e.to_string())?;
    parameters(params)?;
    Ok(estimate)
}
/// Top+Y linear radiance, with finite alpha ignored and actual negative RGB
/// rejected. All finite nonnegative half including65504 and negative zero remain
/// exact. This wrapper moves the shared RGB Vec; no second decoder or array copy.
pub fn environment_from_texture(
    proof: &VerifiedTextureMips,
    params: EnvironmentTextureParams,
    residency: EnvironmentTextureResidency,
    admitted_peak_bytes: u64,
    cancelled: &dyn Fn() -> bool,
) -> Result<TraceEnvironment, String> {
    estimate_environment_texture(proof, params, residency)?;
    let image = decode_with_limits(proof, residency, &limits(), admitted_peak_bytes, cancelled)
        .map_err(|e| e.to_string())?;
    Ok(TraceEnvironment {
        width: image.width,
        height: image.height,
        pixels: image.pixels,
        intensity: params.intensity,
        rotation: params.rotation,
    })
}
