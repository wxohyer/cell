//! Independent f64 mathematical reference for anisotropic GGX.
//!
//! No renderer, GPU shader, shader parser, or production sampling function is
//! called. The only production data accepted by `isotropic_energy` is the old
//! isotropic albedo table, to quantify a proposed approximation against the
//! independently integrated anisotropic model.
#![allow(dead_code)]

pub const PI: f64 = std::f64::consts::PI;
pub type V3 = [f64; 3];

#[derive(Clone, Copy, Debug)]
pub struct Axes {
    pub x: f64,
    pub y: f64,
}
impl Axes {
    pub fn new(roughness: f64, strength: f64) -> Self {
        assert!((0.1..=1.).contains(&roughness));
        assert!((0.0..=1.).contains(&strength));
        let alpha = roughness * roughness;
        let aspect = (1. - 0.9 * strength).sqrt();
        Self {
            x: alpha / aspect,
            y: alpha * aspect,
        }
    }
    pub fn exchanged(self) -> Self {
        Self {
            x: self.y,
            y: self.x,
        }
    }
}

pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn unit(a: V3) -> V3 {
    let length = dot(a, a).sqrt();
    a.map(|x| x / length)
}
pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub fn direction(mu: f64, phi: f64) -> V3 {
    let radius = (1. - mu * mu).max(0.).sqrt();
    [radius * phi.cos(), radius * phi.sin(), mu]
}
pub fn rotate_quarter(v: V3) -> V3 {
    [-v[1], v[0], v[2]]
}
pub fn reflect(wo: V3, h: V3) -> V3 {
    let twice = 2. * dot(wo, h);
    std::array::from_fn(|i| twice * h[i] - wo[i])
}

/// Heitz 2018 Eq. 1; alpha axes are allowed above one by this task's mapping.
pub fn distribution(h: V3, a: Axes) -> f64 {
    if h[2] <= 0. {
        return 0.;
    }
    let square = (h[0] / a.x).powi(2) + (h[1] / a.y).powi(2) + h[2] * h[2];
    1. / (PI * a.x * a.y * square * square)
}
/// Rationalized Eq. 2, avoiding division by cosine squared at grazing.
pub fn g1(v: V3, a: Axes) -> f64 {
    if v[2] <= 0. {
        return 0.;
    }
    2. * v[2] / (v[2] + (v[2] * v[2] + (a.x * v[0]).powi(2) + (a.y * v[1]).powi(2)).sqrt())
}
pub fn schlick(f0: f64, cosine: f64) -> f64 {
    f0 + (1. - f0) * (1. - cosine.clamp(0., 1.)).powi(5)
}
pub fn single_scatter(wo: V3, wi: V3, a: Axes, f0: f64) -> f64 {
    if wo[2] <= 0. || wi[2] <= 0. {
        return 0.;
    }
    let h = unit(std::array::from_fn(|i| wo[i] + wi[i]));
    schlick(f0, dot(wo, h)) * distribution(h, a) * g1(wo, a) * g1(wi, a) / (4. * wo[2] * wi[2])
}
/// Continuous reflected VNDF density on the full sphere, including directions
/// which a reflective BSDF must return as null. Never renormalize upper support.
pub fn reflection_pdf(wo: V3, wi: V3, a: Axes) -> f64 {
    if wo[2] <= 0. {
        return 0.;
    }
    let sum = std::array::from_fn(|i| wo[i] + wi[i]);
    if dot(sum, sum) <= 1e-30 {
        return 0.;
    }
    let h = unit(sum);
    if h[2] <= 0. || dot(wo, h) <= 0. {
        return 0.;
    }
    distribution(h, a) * g1(wo, a) / (4. * wo[2])
}
/// f64 implementation from Heitz 2018 geometry; used only as a second estimator
/// against the independent projected-NDF quadrature below.
pub fn visible_normal(wo: V3, a: Axes, u: [f64; 2]) -> V3 {
    let view = unit([a.x * wo[0], a.y * wo[1], wo[2]]);
    let tangent = if view[0] * view[0] + view[1] * view[1] > 0. {
        unit([-view[1], view[0], 0.])
    } else {
        [1., 0., 0.]
    };
    let bitangent = cross(view, tangent);
    let disk_radius = u[0].sqrt();
    let disk_phi = 2. * PI * u[1];
    let x = disk_radius * disk_phi.cos();
    let s = (1. + view[2]) / 2.;
    let y = (1. - s) * (1. - x * x).max(0.).sqrt() + s * disk_radius * disk_phi.sin();
    let z = (1. - x * x - y * y).max(0.).sqrt();
    let h: V3 = std::array::from_fn(|i| x * tangent[i] + y * bitangent[i] + z * view[i]);
    unit([a.x * h[0], a.y * h[1], h[2].max(0.)])
}
pub fn hammersley(i: u32, count: u32) -> [f64; 2] {
    [
        (f64::from(i) + 0.5) / f64::from(count),
        (f64::from(i.reverse_bits()) + 0.5) / 4294967296.,
    ]
}

/// Gauss-Legendre nodes and weights on [0,1], independent of the renderer.
pub fn gauss(n: usize) -> Vec<(f64, f64)> {
    assert!((2..=2048).contains(&n));
    (0..n)
        .map(|i| {
            let mut x = (PI * (i as f64 + 0.75) / (n as f64 + 0.5)).cos();
            for _ in 0..32 {
                let (p, prev) = legendre(n, x);
                let derivative = n as f64 * (x * p - prev) / (x * x - 1.);
                let next = x - p / derivative;
                if (next - x).abs() < 2e-15 {
                    x = next;
                    break;
                }
                x = next;
            }
            let (p, prev) = legendre(n, x);
            let derivative = n as f64 * (x * p - prev) / (x * x - 1.);
            ((x + 1.) / 2., 1. / ((1. - x * x) * derivative * derivative))
        })
        .collect()
}
fn legendre(n: usize, x: f64) -> (f64, f64) {
    let (mut prev, mut p) = (1., x);
    for k in 2..=n {
        let next = ((2 * k - 1) as f64 * x * p - (k - 1) as f64 * prev) / k as f64;
        prev = p;
        p = next;
    }
    (p, prev)
}

/// Integrates D(h)*h.z using an ellipsoid change of variables. The explicit
/// solid-angle Jacobian ax*ay/|A*n|^3 is independent of the D implementation.
pub fn projected_ndf_mass(a: Axes, polar: usize, azimuth: usize) -> f64 {
    let mut mass = 0.;
    for (mu, w) in gauss(polar) {
        for j in 0..azimuth {
            let n = direction(mu, 2. * PI * (j as f64 + 0.5) / azimuth as f64);
            let v = [a.x * n[0], a.y * n[1], n[2]];
            let length = dot(v, v).sqrt();
            let h = v.map(|x| x / length);
            let jacobian = a.x * a.y / length.powi(3);
            mass += w * 2. * PI / azimuth as f64 * distribution(h, a) * h[2] * jacobian;
        }
    }
    mass
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Integral {
    pub energy: f64,
    pub schlick_basis: f64,
    pub accepted: f64,
    pub null: f64,
}
/// The integration variable q is the analytic projected-NDF slope-radius CDF.
/// h=normalize(ax sqrt(q/(1-q)) cos(phi), ay sqrt(q/(1-q)) sin(phi), 1).
/// This deliberately does not use the VNDF sampling routine.
pub fn integrate(wo: V3, a: Axes, polar: usize, azimuth: usize) -> Integral {
    let mut sum = Integral::default();
    let gv = g1(wo, a);
    for (coordinate, weight) in gauss(polar) {
        // q=sin(theta)^2 regularizes the grazing endpoint of the slope CDF.
        let theta = coordinate * PI / 2.;
        let radius = theta.tan();
        let w = weight * PI * theta.sin() * theta.cos();
        for j in 0..azimuth {
            let phi = 2. * PI * (j as f64 + 0.5) / azimuth as f64;
            let h = unit([a.x * radius * phi.cos(), a.y * radius * phi.sin(), 1.]);
            let voh = dot(wo, h);
            if voh <= 0. {
                continue;
            }
            let probability = w / azimuth as f64 * gv * voh / (wo[2] * h[2]);
            let wi = reflect(wo, h);
            if wi[2] <= 0. {
                sum.null += probability;
                continue;
            }
            sum.accepted += probability;
            let ss = probability * g1(wi, a);
            sum.energy += ss;
            sum.schlick_basis += ss * (1. - voh).clamp(0., 1.).powi(5);
        }
    }
    sum
}
/// Direct solid-angle integration of the PDF, independent of the NDF CDF and
/// VNDF construction; best conditioned for moderate and high roughness.
pub fn integrate_pdf_sphere(wo: V3, a: Axes, polar: usize, azimuth: usize) -> (f64, f64) {
    let mut mass = [0., 0.];
    for (mu, w) in gauss(polar) {
        for j in 0..azimuth {
            let phi = 2. * PI * (j as f64 + 0.5) / azimuth as f64;
            for (index, sign) in [(0, 1.), (1, -1.)] {
                let extent = if index == 0 { 1. } else { wo[2] };
                mass[index] += w * extent * 2. * PI / azimuth as f64
                    * reflection_pdf(wo, direction(sign * mu * extent, phi), a);
            }
        }
    }
    (mass[0], mass[1])
}

/// Old LUT interpolation is an input-data contract, not the anisotropic truth.
pub fn isotropic_energy(table: &[[f32; 4]], roughness: f64, mu: f64) -> [f64; 4] {
    assert_eq!(table.len(), 129 * 129);
    let row = ((roughness * roughness).max(0.001) / 0.001).ln() / 1000f64.ln() * 128.;
    let r = (row as usize).min(127);
    let coordinate = (mu.max(1e-6) / 1e-6).ln() / 1e6f64.ln() * 128.;
    let c = (coordinate as usize).min(127);
    let low = 1e-6 * (1e6f64).powf(c as f64 / 128.);
    let high = 1e-6 * (1e6f64).powf((c + 1) as f64 / 128.);
    let t = ((mu - low) / (high - low)).clamp(0., 1.);
    let k = row - r as f64;
    std::array::from_fn(|channel| {
        if channel >= 2 {
            let low = f64::from(table[r * 129][channel]);
            let high = f64::from(table[(r + 1) * 129][channel]);
            return low + (high - low) * k;
        }
        let l = (1. - t) * f64::from(table[r * 129 + c][channel])
            + t * f64::from(table[r * 129 + c + 1][channel]);
        let h = (1. - t) * f64::from(table[(r + 1) * 129 + c][channel])
            + t * f64::from(table[(r + 1) * 129 + c + 1][channel]);
        l + (h - l) * k
    })
}
pub fn old_ms_brdf(table: &[[f32; 4]], roughness: f64, wo: V3, wi: V3) -> f64 {
    if wo[2] <= 0. || wi[2] <= 0. {
        return 0.;
    }
    let eo = isotropic_energy(table, roughness, wo[2]);
    let ei = isotropic_energy(table, roughness, wi[2]);
    (1. - eo[0]) * (1. - ei[0]) / (PI * (1. - eo[2]).max(1e-8))
}

/// Independent consumer of a mu-major 129 x 33 table. Only input coefficients
/// are shared with production, never the generation or interpolation function.
pub fn tabulated_energy(table: &[[f32; 4]], wo: V3) -> [f64; 4] {
    assert_eq!(table.len(), 129 * 33);
    let mu = wo[2].max(1e-6);
    let row = (mu / 1e-6).ln() / 1e6f64.ln() * 128.;
    let i = (row as usize).min(127);
    let low = 1e-6 * (1e6f64).powf(i as f64 / 128.);
    let high = 1e-6 * (1e6f64).powf((i + 1) as f64 / 128.);
    let t = ((mu - low) / (high - low)).clamp(0., 1.);
    let phi = wo[1].abs().atan2(wo[0].abs());
    let col = phi * 2. / PI * 32.;
    let j = (col as usize).min(31);
    let u = (col - j as f64).clamp(0., 1.);
    std::array::from_fn(|c| {
        if c >= 2 {
            return f64::from(table[0][c]);
        }
        let lo =
            (1. - u) * f64::from(table[i * 33 + j][c]) + u * f64::from(table[i * 33 + j + 1][c]);
        let hi = (1. - u) * f64::from(table[(i + 1) * 33 + j][c])
            + u * f64::from(table[(i + 1) * 33 + j + 1][c]);
        (1. - t) * lo + t * hi
    })
}
/// Independent exact cell integration: two-point Gauss in each mu interval
/// integrates 2*mu*linear(mu); trapezoids integrate the linear azimuth exactly.
pub fn tabulated_average(table: &[[f32; 4]]) -> [f64; 2] {
    let mut average = [0.; 2];
    for j in 0..32 {
        for c in 0..2 {
            average[c] += 1e-12 * (f64::from(table[j][c]) + f64::from(table[j + 1][c])) / 64.;
        }
    }
    for i in 0..128 {
        let low = 1e-6 * (1e6f64).powf(i as f64 / 128.);
        let high = 1e-6 * (1e6f64).powf((i + 1) as f64 / 128.);
        for (q, w) in gauss(2) {
            let mu = low + (high - low) * q;
            for j in 0..32 {
                for c in 0..2 {
                    let lo = (f64::from(table[i * 33 + j][c])
                        + f64::from(table[i * 33 + j + 1][c]))
                        / 2.;
                    let hi = (f64::from(table[(i + 1) * 33 + j][c])
                        + f64::from(table[(i + 1) * 33 + j + 1][c]))
                        / 2.;
                    average[c] += (high - low) * w * 2. * mu * ((1. - q) * lo + q * hi) / 32.;
                }
            }
        }
    }
    average
}
