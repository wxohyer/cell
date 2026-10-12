//! Independent f64 reference. No production BSDF/VNDF function is invoked.
//! LUT samples are inputs for the separate storage/interpolation contract;
//! projected-NDF quadrature independently tests their geometric interpretation.
#![allow(dead_code)]
pub const PI: f64 = std::f64::consts::PI;
pub const MS_HORIZON_BINS: u32 = 15_938_355;
pub const U24_BINS: u32 = 16_777_216;
pub fn ms_mix() -> f64 {
    f64::from(MS_HORIZON_BINS) / f64::from(U24_BINS)
}
pub fn ms_shape_cdf(rough: f64, mu: f64) -> f64 {
    let alpha = (rough * rough).max(0.001);
    (mu * mu / (alpha * alpha)).ln_1p() / (1. / (alpha * alpha)).ln_1p()
}
pub fn ms_shape_inverse(rough: f64, u: f64) -> f64 {
    let alpha = (rough * rough).max(0.001);
    let l = (1. / (alpha * alpha)).ln_1p();
    alpha * (u * l).exp_m1().sqrt()
}
pub fn ms_inverse(rough: f64, u: f64) -> f64 {
    let eta = ms_mix();
    if u < eta {
        ms_shape_inverse(rough, u / eta)
    } else {
        (1. - (u - eta) / (1. - eta)).sqrt()
    }
}
pub fn ms_pdf(rough: f64, mu: f64) -> f64 {
    if mu <= 0. {
        return 0.;
    }
    let alpha = (rough * rough).max(0.001);
    let l = (1. / (alpha * alpha)).ln_1p();
    ms_mix() * mu / (PI * (alpha * alpha + mu * mu) * l) + (1. - ms_mix()) * mu / PI
}
pub fn ms_null_probability(rough: f64, tilt: f64) -> f64 {
    if tilt == 0. {
        return 0.;
    }
    let phi_back = |mu: f64| {
        let threshold = mu * tilt.cos() / (tilt.sin() * (1. - mu * mu).sqrt());
        if threshold >= 1. {
            0.
        } else {
            threshold.acos() / PI
        }
    };
    let shape: f64 = gauss(1024)
        .into_iter()
        .map(|(u, w)| phi_back(ms_shape_inverse(rough, u)) * w)
        .sum();
    ms_mix() * shape + (1. - ms_mix()) * (1. - tilt.cos()) / 2.
}
pub fn cosine_ms_pdf_interval(rough: f64, pmf: V3, mu: f64, epsilon: f64) -> (f64, f64) {
    let lo = (mu - epsilon).max(0.);
    let hi = (mu + epsilon).min(1.);
    let a = (rough * rough).max(0.001);
    let l = (1. / (a * a)).ln_1p();
    let shape = |x: f64| x / (PI * (a * a + x * x) * l);
    let low = shape(lo).min(shape(hi));
    let mut high = shape(lo).max(shape(hi));
    if lo <= a && hi >= a {
        high = high.max(shape(a));
    }
    (
        pmf[1] * (ms_mix() * low + (1. - ms_mix()) * lo / PI) + pmf[2] * lo / PI,
        pmf[1] * (ms_mix() * high + (1. - ms_mix()) * hi / PI) + pmf[2] * hi / PI,
    )
}
pub type V3 = [f64; 3];
pub fn artifact(relative: &str, bytes: &[u8]) {
    let Ok(root) = std::env::var("CELL_RT6_NUMERICS_OUTPUT") else {
        return;
    };
    let root = std::path::Path::new(&root);
    assert!(root.is_absolute() && root.starts_with("/Volumes/App/codex"));
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}
pub fn dot(a: V3, b: V3) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}
pub fn unit(v: V3) -> V3 {
    let n = dot(v, v).sqrt();
    v.map(|x| x / n)
}
pub fn complement(mu: f64) -> f64 {
    -(5.0 * (-mu.clamp(0., 1.)).ln_1p()).exp_m1()
}
pub fn schlick(a: f64, z: f64, mu: f64) -> f64 {
    a + (z - a) * (1. - mu.clamp(0., 1.)).powi(5)
}
pub fn ior_f0(ior: f64) -> f64 {
    if ior == 0. {
        1.
    } else {
        ((ior - 1.) / (ior + 1.)).powi(2)
    }
}
pub fn endpoints(ior: f64, w: f64, color: V3) -> (V3, f64) {
    (color.map(|c| w * (ior_f0(ior) * c).min(1.)), w)
}
pub fn g1(mu: f64, alpha: f64) -> f64 {
    2. * mu / (mu + (mu * mu + alpha * alpha * (1. - mu * mu)).sqrt())
}
pub fn distribution(noh: f64, alpha: f64) -> f64 {
    let d = (1. - noh * noh) + alpha * alpha * noh * noh;
    alpha * alpha / (PI * d * d)
}
pub fn multiple(a: f64, z: f64, ea: f64) -> f64 {
    let fav = a + (z - a) / 21.;
    fav * fav * ea / (1. - fav * (1. - ea))
}
pub fn reflectance(a: f64, z: f64, k: f64, e: f64, b: f64) -> f64 {
    a * e + (z - a) * b + k * (1. - e)
}
pub fn smooth_t(a: f64, z: f64, mu: f64) -> f64 {
    1. - z + (z - a) * complement(mu)
}
pub fn max3(v: V3) -> f64 {
    v.into_iter().fold(0., f64::max)
}
/// The discrete/continuous boundary is part of the f32 wire contract, including
/// the rounded multiplication. It must not be classified using a f64 product.
pub fn delta(rough: f64) -> bool {
    let wire = rough as f32;
    wire * wire < 0.001f32
}
pub fn luminance(v: V3) -> f64 {
    dot(v, [0.2126, 0.7152, 0.0722])
}

#[derive(Clone, Copy, Debug)]
pub struct Material {
    pub base: V3,
    pub metal: f64,
    pub rough: f64,
    pub d0: V3,
    pub d90: f64,
}
#[derive(Clone, Copy, Debug)]
pub struct State {
    pub f0: V3,
    pub f90: f64,
    pub ms: V3,
    pub energy: [f64; 4],
    pub to: f64,
    pub ta: f64,
    pub dominant: f64,
    pub dominant_ms: f64,
    pub weights: V3,
    pub delta: bool,
}
#[derive(Clone, Copy, Debug)]
pub struct Terms {
    pub single: V3,
    pub multiple: V3,
    pub diffuse: V3,
}
impl Terms {
    pub fn total(self) -> V3 {
        std::array::from_fn(|c| self.single[c] + self.multiple[c] + self.diffuse[c])
    }
}

// The row coordinate is logarithmic alpha; direction XY interpolate linearly
// in mu between logarithmically spaced nodes. ZW never interpolate through mu.
pub fn lookup(table: &[[f32; 4]], rough: f64, mu: f64) -> [f64; 4] {
    assert_eq!(table.len(), 129 * 129);
    let row = ((rough * rough).max(0.001) / 0.001).log2() / 1000f64.log2() * 128.;
    let row = row.clamp(0., 128.);
    let r = (row.floor() as usize).min(127);
    let u = row - r as f64;
    let col = (mu.max(1e-6) / 1e-6).log2() / 1e6f64.log2() * 128.;
    let c = (col.clamp(0., 128.).floor() as usize).min(127);
    let lo = mu_node(c);
    let hi = mu_node(c + 1);
    let t = ((mu - lo) / (hi - lo)).clamp(0., 1.);
    std::array::from_fn(|k| {
        let sample = |r: usize, c: usize| f64::from(table[r * 129 + c][k]);
        if k >= 2 {
            sample(r, 0) * (1. - u) + sample(r + 1, 0) * u
        } else {
            (sample(r, c) * (1. - t) + sample(r, c + 1) * t) * (1. - u)
                + (sample(r + 1, c) * (1. - t) + sample(r + 1, c + 1) * t) * u
        }
    })
}
fn mu_node(i: usize) -> f64 {
    10f64.powf(-6. + 6. * i as f64 / 128.)
}
/// Exact cosine integral of the declared piecewise-linear directional LUT
/// interpolant, independent of stored hemisphere-average ZW values.
pub fn directional_mean(table: &[[f32; 4]], rough: f64) -> [f64; 2] {
    let mut total = [0.; 2];
    let first = lookup(table, rough, 1e-6);
    for c in 0..2 {
        total[c] = first[c] * 1e-12;
    }
    for i in 0..128 {
        let a = mu_node(i);
        let b = mu_node(i + 1);
        let fa = lookup(table, rough, a);
        let fb = lookup(table, rough, b);
        for c in 0..2 {
            let slope = (fb[c] - fa[c]) / (b - a);
            let intercept = fa[c] - slope * a;
            total[c] += intercept * (b * b - a * a) + 2. * slope * (b * b * b - a * a * a) / 3.;
        }
    }
    total
}
pub fn prepare(m: Material, mu: f64, table: &[[f32; 4]], ad: bool, ag: bool) -> State {
    let delta = delta(m.rough);
    let e = if delta {
        [1., (1. - mu).powi(5), 1., 1. / 21.]
    } else {
        lookup(table, m.rough, mu)
    };
    let kd =
        m.d0.map(|a| if delta { 0. } else { multiple(a, m.d90, e[2]) });
    let km = m
        .base
        .map(|a| if delta { 0. } else { multiple(a, 1., e[2]) });
    let f0 = std::array::from_fn(|c| (1. - m.metal) * m.d0[c] + m.metal * m.base[c]);
    let f90 = (1. - m.metal) * m.d90 + m.metal;
    let ms = std::array::from_fn(|c| (1. - m.metal) * kd[c] + m.metal * km[c]);
    let dominant = max3(m.d0);
    let dominant_ms = max3(kd);
    let to = if delta {
        smooth_t(dominant, m.d90, mu)
    } else {
        1. - reflectance(dominant, m.d90, dominant_ms, e[0], e[1])
    };
    let ta = if delta {
        1. - m.d90 + (m.d90 - dominant) * 20. / 21.
    } else {
        1. - reflectance(dominant, m.d90, dominant_ms, e[2], e[3])
    };
    let single = std::array::from_fn(|c| f0[c] * e[0] + (f90 - f0[c]) * e[1]);
    let multi = ms.map(|k| k * (1. - e[0]));
    let diffuse = m.base.map(|b| b * (1. - m.metal) * to);
    let weights = [
        if ag { luminance(single) } else { 0. },
        if ag { luminance(multi) } else { 0. },
        if ad && ta > 0. {
            luminance(diffuse)
        } else {
            0.
        },
    ];
    State {
        f0,
        f90,
        ms,
        energy: e,
        to,
        ta,
        dominant,
        dominant_ms,
        weights,
        delta,
    }
}
pub fn terms(
    m: Material,
    s: State,
    wo: V3,
    wi: V3,
    table: &[[f32; 4]],
    ad: bool,
    ag: bool,
) -> Terms {
    let mut out = Terms {
        single: [0.; 3],
        multiple: [0.; 3],
        diffuse: [0.; 3],
    };
    if wo[2] <= 0. || wi[2] <= 0. {
        return out;
    }
    let incoming = if s.delta {
        [1., (1. - wi[2]).powi(5), 1., 1. / 21.]
    } else {
        lookup(table, m.rough, wi[2])
    };
    let ti = if s.delta {
        smooth_t(s.dominant, m.d90, wi[2])
    } else {
        1. - reflectance(s.dominant, m.d90, s.dominant_ms, incoming[0], incoming[1])
    };
    if ad && s.ta > 0. {
        out.diffuse = m.base.map(|b| b * (1. - m.metal) * s.to * ti / (PI * s.ta));
    }
    if ag && !s.delta {
        let h = unit(std::array::from_fn(|c| wo[c] + wi[c]));
        let alpha = (m.rough * m.rough).max(0.001);
        let geom =
            distribution(h[2], alpha) * g1(wo[2], alpha) * g1(wi[2], alpha) / (4. * wo[2] * wi[2]);
        out.single = s.f0.map(|f| schlick(f, s.f90, dot(wo, h)) * geom);
        out.multiple =
            s.ms.map(|k| k * (1. - s.energy[0]) * (1. - incoming[0]) / (PI * (1. - s.energy[2])));
    }
    out
}
pub fn pdf(rough: f64, delta: bool, pmf: V3, wo: V3, wi: V3) -> f64 {
    if wo[2] <= 0. || wi[2] <= 0. {
        return 0.;
    }
    let single = if delta {
        0.
    } else {
        let h = unit(std::array::from_fn(|c| wo[c] + wi[c]));
        let a = (rough * rough).max(0.001);
        distribution(h[2], a) * g1(wo[2], a) / (4. * wo[2])
    };
    pmf[0] * single + pmf[1] * ms_pdf(rough, wi[2]) + pmf[2] * wi[2] / PI
}

/// Bounded Gauss-Legendre polar nodes on [0,1]. No dense multi-case grid.
pub fn gauss(n: usize) -> Vec<(f64, f64)> {
    assert!((2..=2048).contains(&n));
    (0..n)
        .map(|i| {
            let mut x = (PI * (i as f64 + 0.75) / (n as f64 + 0.5)).cos();
            let mut derivative = 0.;
            for _ in 0..32 {
                let (mut a, mut b) = (1., x);
                for k in 2..=n {
                    let next = ((2 * k - 1) as f64 * x * b - (k - 1) as f64 * a) / k as f64;
                    a = b;
                    b = next;
                }
                derivative = n as f64 * (x * b - a) / (x * x - 1.);
                let next = x - b / derivative;
                if (next - x).abs() < 2e-15 {
                    x = next;
                    break;
                }
                x = next;
            }
            ((x + 1.) / 2., 1. / ((1. - x * x) * derivative * derivative))
        })
        .collect()
}
#[derive(Clone, Copy, Debug)]
pub struct Geometry {
    pub e: f64,
    pub b: f64,
    pub accepted: f64,
}
/// Projected GGX NDF CDF quadrature, not production VNDF sampling. Reflection
/// Jacobian cancels the projected NDF proposal into Gv*Gi*VoH/(NoV*NoH).
/// accepted omits Gi and independently measures the clipped VNDF PDF mass.
pub fn geometry(rough: f64, mu: f64, polar: usize, azimuth: usize) -> Geometry {
    assert!(mu > 0. && mu <= 1.);
    assert!((32..=8192).contains(&azimuth));
    let a = (rough * rough).max(0.001);
    let vxy = (1. - mu * mu).sqrt();
    let gv = g1(mu, a);
    let phi: Vec<_> = (0..azimuth)
        .map(|j| (2. * PI * (j as f64 + 0.5) / azimuth as f64).cos())
        .collect();
    let (mut e, mut b, mut accepted) = (0., 0., 0.);
    for (q, w) in gauss(polar) {
        let hz = ((1. - q) / (1. + (a * a - 1.) * q)).sqrt();
        let hx = (1. - hz * hz).max(0.).sqrt();
        for cp in &phi {
            let voh = vxy * hx * cp + mu * hz;
            let nol = 2. * voh * hz - mu;
            if voh > 0. && nol > 0. {
                let probability = gv * voh / (mu * hz);
                let term = probability * g1(nol, a) * w / azimuth as f64;
                e += term;
                b += term * (1. - voh).clamp(0., 1.).powi(5);
                accepted += probability * w / azimuth as f64;
            }
        }
    }
    Geometry { e, b, accepted }
}
pub fn geometry_mean(rough: f64, views: usize, polar: usize, azimuth: usize) -> [f64; 2] {
    let mut average = [0.; 2];
    for (mu, weight) in gauss(views) {
        let integral = geometry(rough, mu, polar, azimuth);
        average[0] += 2. * mu * weight * integral.e;
        average[1] += 2. * mu * weight * integral.b;
    }
    average
}
/// Expected hemispherical integral of the actual stored-LUT physical f. SS
/// comes from independent projected-NDF quadrature; MS/D integrate the exact
/// declared incoming directional interpolant. Stored Ea/Ba are never assumed
/// to equal that interpolant's cosine integral.
pub fn table_furnace(
    m: Material,
    s: State,
    g: Geometry,
    table: &[[f32; 4]],
    ad: bool,
    ag: bool,
) -> Terms {
    let mean = if s.delta {
        [1., 1. / 21.]
    } else {
        directional_mean(table, m.rough)
    };
    let mean_t = if s.delta {
        s.ta
    } else {
        1. - reflectance(s.dominant, m.d90, s.dominant_ms, mean[0], mean[1])
    };
    let single = if ag {
        std::array::from_fn(|c| s.f0[c] * g.e + (s.f90 - s.f0[c]) * g.b)
    } else {
        [0.; 3]
    };
    let multiple = if ag && !s.delta {
        s.ms.map(|k| k * (1. - s.energy[0]) * (1. - mean[0]) / (1. - s.energy[2]))
    } else {
        [0.; 3]
    };
    let diffuse = if ad && s.ta > 0. {
        m.base.map(|b| b * (1. - m.metal) * s.to * mean_t / s.ta)
    } else {
        [0.; 3]
    };
    Terms {
        single,
        multiple,
        diffuse,
    }
}
pub fn mean_sem(values: &[f64]) -> (f64, f64) {
    assert!(values.len() > 1);
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    let variance =
        values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (values.len() - 1) as f64;
    (mean, (variance / values.len() as f64).sqrt())
}
