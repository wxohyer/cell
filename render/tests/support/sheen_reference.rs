//! Independent f64 implementation: transform/Jacobian form from the authors'
//! pbrt reference, rather than the production squared-denominator formula.
//! Data are parsed from the frozen published coefficients; no GPU outputs used.
pub fn table() -> Vec<[f64; 3]> {
    include_str!("../../src/sheen/ltc_table.wgsl")
        .lines()
        .filter_map(|line| {
            let value = line.trim().strip_prefix("vec3<f32>(")?.strip_suffix("),")?;
            let v = value
                .split(',')
                .map(|x| x.trim().parse::<f64>().unwrap())
                .collect::<Vec<_>>();
            Some([v[0], v[1], v[2]])
        })
        .collect()
}
pub fn coefficients(table: &[[f64; 3]], mu: f64, r: f64) -> [f64; 3] {
    let x = mu.clamp(0., 1.) * 31.;
    let y = r.clamp(0.001, 1.) * 31.;
    let ix = (x.floor() as usize).min(30);
    let iy = (y.floor() as usize).min(30);
    let tx = x - ix as f64;
    let ty = y - iy as f64;
    let mut out = [0.; 3];
    for dy in 0..2 {
        for dx in 0..2 {
            let w = (if dx == 0 { 1. - tx } else { tx }) * (if dy == 0 { 1. - ty } else { ty });
            for c in 0..3 {
                out[c] += table[(iy + dy) * 32 + ix + dx][c] * w;
            }
        }
    }
    if out[0] < 1e-5 || out[2] < 1e-5 {
        [1., 0., 0.]
    } else {
        out
    }
}
pub fn pdf(v: [f64; 3], c: [f64; 3]) -> f64 {
    if v[2] <= 0. || c[2] == 0. {
        return 0.;
    }
    let inverse = [c[0] * v[0] + c[1] * v[2], c[0] * v[1], v[2]];
    let length = inverse.iter().map(|x| x * x).sum::<f64>().sqrt();
    let cosine = inverse[2] / length;
    let determinant = c[0] * c[0];
    cosine / std::f64::consts::PI * determinant / length.powi(3)
}
pub fn sample(c: [f64; 3], u: [f64; 2]) -> [f64; 3] {
    let r = u[0].sqrt();
    let phi = std::f64::consts::TAU * u[1];
    let v = [r * phi.cos(), r * phi.sin(), (1. - u[0]).sqrt()];
    let transformed = [(v[0] - c[1] * v[2]) / c[0], v[1] / c[0], v[2]];
    let len = transformed.iter().map(|x| x * x).sum::<f64>().sqrt();
    transformed.map(|x| x / len)
}
