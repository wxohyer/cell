//! Optional vMF-to-GGX heuristic for certified generated normal-mip means.
//! The author code uses 1/kappa; its printed equation differs by a factor of two.
//! This profile freezes the code convention, not an exact GGX convolution.
pub const SOURCE: &str = include_str!("shaders/normal_filter.wgsl");
pub const QUANTIZATION_BOUND: f32 = 0.0067923563;

/// Caller checks primary mip filtering, generated near-unit input and scale==1.
/// Small/invalid means fall back. RGB8 radial uncertainty reduces the inferred spread.
pub fn unit_mean_roughness(roughness: f32, mean_length: f32) -> f32 {
    if !mean_length.is_finite() || mean_length <= QUANTIZATION_BOUND {
        return roughness;
    }
    let l = (mean_length + QUANTIZATION_BOUND).min(1.);
    let numerator = (1. - l * l).max(0.);
    if numerator == 0. {
        return roughness;
    }
    let denominator = l * (3. - l * l);
    let alpha = roughness * roughness;
    let alpha_squared = alpha * alpha;
    if numerator >= denominator * (1. - alpha_squared) {
        return 1.;
    }
    (alpha_squared + numerator / denominator).sqrt().sqrt()
}
