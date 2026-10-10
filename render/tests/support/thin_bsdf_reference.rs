//! Independent scalar f64 optics / selected smooth-neutral opaque reference.
//! No production shader, LUT, prepared state, sampler or helper answer imported.
use std::f64::consts::PI;
pub const BINS: u32 = 1 << 24;
#[derive(Clone, Copy, Debug)]
pub struct Atoms {
    pub reflection: [f64; 3],
    pub transmission: [f64; 3],
    pub diffuse_albedo: [f64; 3],
}
pub fn authored_f0(eta: f64) -> f64 {
    if eta == 0. {
        1.
    } else {
        ((eta - 1.) / (eta + 1.)).powi(2)
    }
}
/// Traditional interface amplitudes (not the WGSL rationalized implementation).
/// The explicit infinite/index-matched limits precede angular singularities.
pub fn sheet(eta: f64, mu: f64) -> [f64; 2] {
    if eta == 0. {
        return [1., 0.];
    }
    if eta == 1. {
        return [0., 1.];
    }
    let transmitted = (1. - (1. - mu * mu) / (eta * eta)).sqrt();
    let polarization = |a: f64, b: f64| [((a - b) / (a + b)).powi(2), 4. * a * b / (a + b).powi(2)];
    let s = polarization(mu, eta * transmitted);
    let p = polarization(eta * mu, transmitted);
    let r = (s[0] + p[0]) / 2.;
    let u = (s[1] + p[1]) / 2.;
    [2. * r / (1. + r), u / (1. + r)]
}
pub fn opaque_r(f0: f64, mu: f64) -> f64 {
    f0 + (1. - f0) * (1. - mu).powi(5)
}
pub fn opaque_to(f0: f64, mu: f64) -> f64 {
    (1. - f0) * (-(5. * (-mu).ln_1p()).exp_m1())
}
pub fn atoms(t: f64, eta: f64, mu: f64, tint: [f64; 3], f0: f64) -> Atoms {
    let old_r = opaque_r(f0, mu);
    let plate = sheet(eta, mu);
    Atoms {
        reflection: [((1. - t) * old_r + t * plate[0]); 3],
        transmission: tint.map(|c| t * plate[1] * c),
        diffuse_albedo: tint.map(|c| (1. - t) * c * opaque_to(f0, mu)),
    }
}
pub fn diffuse_value(t: f64, mu_o: f64, mu_i: f64, tint: [f64; 3], f0: f64) -> [f64; 3] {
    if mu_i <= 0. {
        return [0.; 3];
    }
    let average = (1. - f0) * 20. / 21.;
    if average == 0. {
        return [0.; 3];
    }
    tint.map(|c| (1. - t) * c * opaque_to(f0, mu_o) * opaque_to(f0, mu_i) / (PI * average))
}
pub fn masses(a: Atoms) -> [f64; 4] {
    let max_rgb = |v: [f64; 3]| v.into_iter().fold(0., f64::max);
    [
        max_rgb(a.reflection),
        0.,
        max_rgb(a.diffuse_albedo),
        max_rgb(a.transmission),
    ]
}
/// Independent categorical apportionment. Callers distinguish this exact f64
/// mathematics from an interval-qualified f32 coefficient/presentation stage.
pub fn bins(weights: [f64; 4]) -> [u32; 4] {
    let total: f64 = weights.iter().sum();
    if total == 0. {
        return [0; 4];
    }
    let mut counts = [0; 4];
    let mut remaining = BINS;
    let mut live = weights.iter().filter(|v| **v > 0.).count() as u32;
    for (index, weight) in weights.into_iter().enumerate() {
        if weight == 0. {
            continue;
        }
        live -= 1;
        let count = if live == 0 {
            remaining
        } else {
            ((weight / total * f64::from(BINS)).round() as u32).clamp(1, remaining - live)
        };
        counts[index] = count;
        remaining -= count;
    }
    counts
}
pub fn select(counts: [u32; 4], selector: u32) -> Option<usize> {
    if selector >= BINS {
        return None;
    }
    let mut end = 0;
    for (i, n) in counts.into_iter().enumerate() {
        end += n;
        if selector < end {
            return Some(i);
        }
    }
    None
}
/// Analytic cosine-direction CDF, independently integrated conditional density.
pub fn cosine_cdf(mu: f64) -> f64 {
    mu * mu
}
pub fn cosine_density(mu: f64, probability: f64) -> f64 {
    probability * mu / PI
}
