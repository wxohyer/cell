//! Environment proposals on the exact selector grid used by sampling.wgsl.
//! One existing f64 scratch array holds powers, then the derived CDF in place.
use super::*;

const SELECTOR_BINS: u32 = 1 << 24;
const INVERSE_BINS: f32 = 1. / SELECTOR_BINS as f32;
const UNIFORM_SOLID_ANGLE_MIX: f64 = 0.05;

fn solid_angle(index: usize, width: u32, height: u32) -> f64 {
    let row = index / width as usize;
    ((std::f64::consts::PI * row as f64 / height as f64).cos()
        - (std::f64::consts::PI * (row + 1) as f64 / height as f64).cos())
        * std::f64::consts::TAU
        / width as f64
}

/// Each positive proposal receives one real selector, then a share of the
/// remaining selectors. Prefix rounding preserves source order without sorting
/// or another per-pixel allocation. Its small rounding changes the proposal,
/// never radiance: both GPU selection and PDF consume this exact stored CDF.
struct BinAllocation {
    positive_count: u32,
    positive_seen: u32,
    remaining: u32,
    mass_prefix: f64,
    extra_end: u32,
}
impl BinAllocation {
    fn new(positive_count: usize) -> TraceResult<Self> {
        if positive_count == 0 || positive_count > SELECTOR_BINS as usize {
            return Err("environment exceeds the positive u24 selector budget".into());
        }
        Ok(Self {
            positive_count: positive_count as u32,
            positive_seen: 0,
            remaining: SELECTOR_BINS - positive_count as u32,
            mass_prefix: 0.,
            extra_end: 0,
        })
    }
    fn push(&mut self, mass: f64) -> TraceResult<u32> {
        if !mass.is_finite() || mass < 0. {
            return Err("invalid environment proposal mass".into());
        }
        if mass > 0. {
            if self.positive_seen == self.positive_count {
                return Err("environment positive selector count mismatch".into());
            }
            self.positive_seen += 1;
            self.mass_prefix += mass;
            self.extra_end = if self.positive_seen == self.positive_count {
                // The last positive item absorbs f64 prefix rounding. Trailing
                // zero-power pixels then repeat 1 and cannot be selected.
                self.remaining
            } else {
                ((self.mass_prefix * self.remaining as f64).floor() as u32)
                    .clamp(self.extra_end, self.remaining)
            };
        }
        Ok(self.positive_seen + self.extra_end)
    }
    fn finish(self) -> TraceResult<()> {
        if self.positive_seen != self.positive_count
            || self.positive_seen + self.extra_end != SELECTOR_BINS
        {
            return Err("incomplete environment selector allocation".into());
        }
        Ok(())
    }
}

struct Distribution {
    /// Uses exactly the previous weights allocation; entries end as exact u24 CDFs.
    cdf: Vec<f64>,
    physical_power: f64,
    radiance_max: f32,
}
fn distribution(
    env: &TraceEnvironment,
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<Distribution> {
    let mut weights = memory::reserved(env.pixels.len())?;
    let mut total = 0.;
    let mut positive_count = 0;
    let mut positive_solid_angle = 0.;
    let mut radiance_max = 0f32;
    for (i, pixel) in env.pixels.iter().enumerate() {
        if i % 4096 == 0 {
            check()?;
        }
        if pixel.iter().any(|v| !v.is_finite() || *v < 0. || *v > 1e12) {
            return Err("invalid HDR radiance".into());
        }
        let omega = solid_angle(i, env.width, env.height);
        let weight =
            (pixel[0] as f64 * 0.2126 + pixel[1] as f64 * 0.7152 + pixel[2] as f64 * 0.0722)
                * omega;
        radiance_max = radiance_max.max(pixel[0]).max(pixel[1]).max(pixel[2]);
        if weight > 0. {
            positive_count += 1;
            positive_solid_angle += omega;
        }
        weights.push(weight);
        total += weight;
    }
    let physical_power = total;
    let black = total == 0.;
    if black {
        // Keep a complete fallback distribution for black HDRs. Their effective
        // intensity remains zero, and their physical power is still zero.
        positive_count = weights.len();
        for (i, weight) in weights.iter_mut().enumerate() {
            if i % 4096 == 0 {
                check()?;
            }
            *weight = solid_angle(i, env.width, env.height);
            total += *weight;
        }
    }
    let mut allocation = BinAllocation::new(positive_count)?;
    for (i, weight) in weights.iter_mut().enumerate() {
        if i % 4096 == 0 {
            check()?;
        }
        let mass = if *weight == 0. {
            0.
        } else if black {
            *weight / total
        } else {
            (1. - UNIFORM_SOLID_ANGLE_MIX) * (*weight / total)
                + UNIFORM_SOLID_ANGLE_MIX * solid_angle(i, env.width, env.height)
                    / positive_solid_angle
        };
        let bins = allocation.push(mass)?;
        // Integers through 2^24 and multiplication by 2^-24 are exact in f32.
        // Store the same value the GPU will use, in the reused f64 scratch.
        *weight = f64::from(bins as f32 * INVERSE_BINS);
    }
    allocation.finish()?;
    check()?;
    Ok(Distribution {
        cdf: weights,
        physical_power,
        radiance_max,
    })
}

pub(super) fn pack(
    env: &TraceEnvironment,
    out: &mut PreparedScene,
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<f64> {
    check()?;
    let n = (env.width as usize)
        .checked_mul(env.height as usize)
        .ok_or("environment overflow")?;
    if n == 0
        || n > MAX_TEXELS
        || env.pixels.len() != n
        || n + out.texels.len() > MAX_TEXELS
        || !env.intensity.is_finite()
        || !(0. ..=1e6).contains(&env.intensity)
        || !env.rotation.is_finite()
    {
        return Err("invalid environment dimensions/intensity or budget".into());
    }
    let distribution = distribution(env, check)?;
    if distribution.physical_power == 0. {
        out.env_intensity = 0.;
    }
    out.env_radiance_max = distribution.radiance_max;
    out.env_offset = out.texels.len() as u32;
    out.env_width = env.width;
    out.env_height = env.height;
    for (i, (pixel, cdf)) in env.pixels.iter().zip(distribution.cdf).enumerate() {
        if i % 4096 == 0 {
            check()?;
        }
        out.texels.push([pixel[0], pixel[1], pixel[2], cdf as f32]);
    }
    check()?;
    Ok(distribution.physical_power)
}

#[cfg(test)]
#[path = "environment_tests.rs"]
mod tests;
