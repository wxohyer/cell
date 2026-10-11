//! Per-material anisotropic directional albedo, generated on the CPU.
//!
//! The paired correction keeps the established isotropic LUT as the zero-
//! strength limit. Both numerical lobes use uncorrelated Smith and identical
//! deterministic Heitz VNDF sample coordinates. The independent test oracle
//! integrates a projected NDF change of variables and does not call this code.

use std::f64::consts::PI;

pub(super) const MU_COUNT: usize = 129;
pub(super) const PHI_COUNT: usize = 33;
pub(super) const TEXELS: usize = MU_COUNT * PHI_COUNT;
pub(super) const SAMPLE_COUNT: usize = 4096;
// QMC differences may cross a physical endpoint by a tiny amount. This bounded
// projection is part of the tabulation error budget, not a BRDF brightness cap.
const MAX_MOMENT_PROJECTION: f64 = 0.000_02;

type Vector = [f64; 3];

/// Returns mu-major texels (E, B, Eavg, Bavg), with phi in [0, pi/2].
/// E is unit-Fresnel single-scatter albedo; B uses the Schlick (1-wo.h)^5 basis.
/// The lookup must interpolate linearly in *actual cosine*, not log-cosine.
pub(super) fn build(
    roughness: f32,
    strength: f32,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<[f32; 4]>, String> {
    if !roughness.is_finite() || !(0.1..=1.0).contains(&roughness) {
        return Err("anisotropy albedo requires roughness in [0.1, 1]".into());
    }
    if !strength.is_finite() || !(0.0..=1.0).contains(&strength) {
        return Err("anisotropy albedo requires strength in [0, 1]".into());
    }
    if cancelled() {
        return Err("anisotropy albedo generation cancelled".into());
    }
    let roughness = f64::from(roughness);
    let strength = f64::from(strength);
    let alpha = roughness * roughness;
    let aspect = (1.0 - 0.9 * strength).sqrt();
    let axes = [alpha / aspect, alpha * aspect];
    let mut output = vec![[0.0; 4]; TEXELS];
    let mu_nodes: [f64; MU_COUNT] = std::array::from_fn(|i| {
        if i == MU_COUNT - 1 {
            1.0
        } else {
            1e-6 * (1e6f64).powf(i as f64 / (MU_COUNT - 1) as f64)
        }
    });
    let old: [[f64; 4]; MU_COUNT] = std::array::from_fn(|i| old_node(roughness, i));
    let disk: Vec<_> = (0..SAMPLE_COUNT)
        .map(|i| {
            let radius = ((i as f64 + 0.5) / SAMPLE_COUNT as f64).sqrt();
            let phi = 2.0 * PI * (f64::from((i as u32).reverse_bits()) + 0.5) / 4294967296.0;
            let x = radius * phi.cos();
            [x, radius * phi.sin(), (1.0 - x * x).max(0.0).sqrt()]
        })
        .collect();
    let mut correction = vec![[0.0; 2]; TEXELS];
    for (mu_index, &mu) in mu_nodes.iter().enumerate() {
        if cancelled() {
            return Err("anisotropy albedo generation cancelled".into());
        }
        let isotropic = if strength == 0.0 {
            [0.0; 2]
        } else {
            integrate_vndf(mu, 0.0, [alpha, alpha], &disk)
        };
        for phi_index in 0..PHI_COUNT {
            if cancelled() {
                return Err("anisotropy albedo generation cancelled".into());
            }
            let phi = (PI / 2.0) * phi_index as f64 / (PHI_COUNT - 1) as f64;
            let anisotropic = if strength == 0.0 {
                [0.0; 2]
            } else {
                integrate_vndf(mu, phi, axes, &disk)
            };
            let raw = std::array::from_fn::<_, 2, _>(|c| {
                old[mu_index][c] + anisotropic[c] - isotropic[c]
            });
            let e = raw[0].clamp(0.0, 1.0);
            let b = raw[1].clamp(0.0, e);
            if !raw.iter().all(|value| value.is_finite())
                || (e - raw[0]).abs().max((b - raw[1]).abs()) > MAX_MOMENT_PROJECTION
            {
                return Err(format!(
                    "anisotropy albedo quadrature exceeds physical moment error budget at mu={mu_index}, phi={phi_index}: E={}, B={}",
                    raw[0], raw[1]
                ));
            }
            let index = mu_index * PHI_COUNT + phi_index;
            output[index][0] = e as f32;
            output[index][1] = b as f32;
            // Include f32 quantization and physical projection in the integrated
            // correction, so the final lookup and its MS normalization agree.
            correction[index] = [
                f64::from(output[index][0]) - old[mu_index][0],
                f64::from(output[index][1]) - old[mu_index][1],
            ];
        }
    }
    let delta_average = hemisphere_average(&correction, &mu_nodes);
    let average = if strength == 0.0 {
        [old[0][2] as f32, old[0][3] as f32]
    } else {
        [
            (old[0][2] + delta_average[0]) as f32,
            (old[0][3] + delta_average[1]) as f32,
        ]
    };
    if !average.iter().all(|x| x.is_finite())
        || !(0.0..=1.0).contains(&average[0])
        || !(0.0..=average[0]).contains(&average[1])
    {
        return Err("anisotropy albedo average outside physical moment range".into());
    }
    for texel in &mut output {
        texel[2] = average[0];
        texel[3] = average[1];
    }
    Ok(output)
}

fn old_node(roughness: f64, mu_index: usize) -> [f64; 4] {
    let coordinate = ((roughness * roughness).max(0.001) / 0.001).ln() / 1000f64.ln() * 128.0;
    let row = (coordinate as usize).min(127);
    let weight = coordinate - row as f64;
    let table = &super::bsdf_energy_data::ENERGY_TABLE;
    std::array::from_fn(|channel| {
        let index = if channel < 2 { mu_index } else { 0 };
        let low = f64::from(table[row * MU_COUNT + index][channel]);
        let high = f64::from(table[(row + 1) * MU_COUNT + index][channel]);
        low + (high - low) * weight
    })
}

/// Exact cosine-weighted hemisphere average of a piecewise bilinear table.
/// Reflection symmetry gives a normalized trapezoid over phi in [0, pi/2].
/// The first cosine interval [0, 1e-6] is the constant one-sided grazing limit.
fn hemisphere_average(values: &[[f64; 2]], mu_nodes: &[f64; MU_COUNT]) -> [f64; 2] {
    let phi_average: [[f64; 2]; MU_COUNT] = std::array::from_fn(|i| {
        std::array::from_fn(|c| {
            let mut sum =
                0.5 * (values[i * PHI_COUNT][c] + values[i * PHI_COUNT + PHI_COUNT - 1][c]);
            for j in 1..PHI_COUNT - 1 {
                sum += values[i * PHI_COUNT + j][c];
            }
            sum / (PHI_COUNT - 1) as f64
        })
    });
    std::array::from_fn(|c| {
        let mut integral = phi_average[0][c] * mu_nodes[0] * mu_nodes[0];
        for i in 0..MU_COUNT - 1 {
            let lo = mu_nodes[i];
            let hi = mu_nodes[i + 1];
            let slope = (phi_average[i + 1][c] - phi_average[i][c]) / (hi - lo);
            integral += phi_average[i][c] * (hi * hi - lo * lo)
                + 2.0
                    * slope
                    * ((hi * hi * hi - lo * lo * lo) / 3.0 - lo * (hi * hi - lo * lo) / 2.0);
        }
        integral
    })
}

fn dot(a: Vector, b: Vector) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn normalize(v: Vector) -> Vector {
    let inverse = 1.0 / dot(v, v).sqrt();
    v.map(|x| x * inverse)
}
fn cross(a: Vector, b: Vector) -> Vector {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn integrate_vndf(mu: f64, phi: f64, axes: [f64; 2], disk: &[[f64; 3]]) -> [f64; 2] {
    let radius = (1.0 - mu * mu).max(0.0).sqrt();
    let wo = [radius * phi.cos(), radius * phi.sin(), mu];
    let v = normalize([axes[0] * wo[0], axes[1] * wo[1], mu]);
    let t1 = if v[0] * v[0] + v[1] * v[1] > 0.0 {
        normalize([-v[1], v[0], 0.0])
    } else {
        [1.0, 0.0, 0.0]
    };
    let t2 = cross(v, t1);
    let s = 0.5 * (1.0 + v[2]);
    let mut energy = [0.0; 2];
    for &[x, disk_y, root_x] in disk {
        let y = (1.0 - s) * root_x + s * disk_y;
        let z = (1.0 - x * x - y * y).max(0.0).sqrt();
        let n: Vector = std::array::from_fn(|i| x * t1[i] + y * t2[i] + z * v[i]);
        let h = normalize([axes[0] * n[0], axes[1] * n[1], n[2].max(0.0)]);
        let cosine = dot(wo, h).clamp(0.0, 1.0);
        let wi: Vector = std::array::from_fn(|i| 2.0 * cosine * h[i] - wo[i]);
        if wi[2] <= 0.0 {
            continue;
        }
        let gi = 2.0 * wi[2]
            / (wi[2]
                + (wi[2] * wi[2] + (axes[0] * wi[0]).powi(2) + (axes[1] * wi[1]).powi(2)).sqrt());
        energy[0] += gi;
        energy[1] += gi * (1.0 - cosine).powi(5);
    }
    energy.map(|sum| sum / disk.len() as f64)
}
