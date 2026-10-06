//! Scene-linear display curves shared by CPU exports and GPU producers.
//!
//! Transfer encoding and alpha composition belong to the caller. Validate raw
//! inputs there: the NaN fallback here is defensive, not a valid image policy.
use cell_3d::render_recipe::RecipeDisplayProfile;

/// Actual helper source for producer shaders and backend conformance tests.
pub const DISPLAY_WGSL: &str = include_str!("shaders/display.wgsl");

// Leave ample headroom before the quadratic numerator/denominator overflow.
// Below this threshold the operation order remains the existing fitted curve.
const RECIPROCAL_THRESHOLD: f32 = 1.0e18;
/// Maximum supported output gain, corresponding to EV +20.
pub const MAX_EXPOSURE_GAIN: f32 = 1_048_576.;

/// Map one already exposure-scaled linear RGB channel into display-linear [0,1].
/// Negative values map to zero; positive infinity and huge HDR saturate to one.
pub fn map_channel(x: f32, profile: RecipeDisplayProfile) -> f32 {
    if x.is_nan() || x <= 0. {
        return 0.;
    }
    match profile {
        RecipeDisplayProfile::LinearClamp => x.min(1.),
        RecipeDisplayProfile::NarkowiczFit => {
            let mapped = if x <= RECIPROCAL_THRESHOLD {
                // Preserve the old arithmetic in the usual range.
                (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)
            } else {
                // Divide numerator and denominator by x². Infinity gives r=0,
                // and large finite values cannot produce inf/inf.
                let r = 1. / x;
                (2.51 + 0.03 * r) / (2.43 + 0.59 * r + 0.14 * r * r)
            };
            mapped.clamp(0., 1.)
        }
    }
}

/// Exposure is an output multiplier; it does not change traced radiance.
pub fn exposure_gain(ev: f32) -> Result<f32, String> {
    if !ev.is_finite() {
        return Err("Display exposure must be finite".into());
    }
    Ok(2.0f32.powf(ev.clamp(-20., 20.)))
}

/// Stable producer uniform code; recipe serialization remains the typed key.
pub fn profile_index(profile: RecipeDisplayProfile) -> u32 {
    match profile {
        RecipeDisplayProfile::NarkowiczFit => 0,
        RecipeDisplayProfile::LinearClamp => 1,
    }
}
