//! Independent test mathematics. Reuses the previously frozen independent f64
//! optical oracle, never the production WGSL, LUT, packed coefficients or output.
#[path = "../../../tests/support/thin_bsdf_reference.rs"]
#[expect(
    dead_code,
    reason = "preparation uses the shared optical coefficients; angular sampling helpers are exercised by pathtrace_thin_bsdf_shader"
)]
mod optics;
pub(super) fn coefficients(factor: f64, eta: f64, tint: [f64; 3]) -> ([f64; 3], f64) {
    let atoms = optics::atoms(factor, eta, 1., tint, optics::authored_f0(eta));
    let counts = optics::bins(optics::masses(atoms));
    (
        atoms.transmission,
        f64::from(counts[3]) / f64::from(optics::BINS),
    )
}
pub(super) fn sheet_transmission(factor: f64, eta: f64, tint: [f64; 3]) -> [f64; 3] {
    tint.map(|v| factor * optics::sheet(eta, 1.)[1] * v)
}
pub(super) fn pair(log_nee: f64, log_bsdf: f64) -> [f64; 2] {
    let delta = 2. * (log_bsdf - log_nee);
    let tail = 2f64.powf(-delta.abs());
    let small = tail / (1. + tail);
    if delta >= 0. {
        [small, 1. - small]
    } else {
        [1. - small, small]
    }
}
pub(super) fn finite_support(depth: u32, sheets: u32, maximum: u32) -> [bool; 2] {
    let length = u64::from(depth) + 1 + u64::from(sheets);
    [length <= u64::from(maximum), length < u64::from(maximum)]
}
pub(super) fn physical_product(values: &[[f64; 3]]) -> [f64; 3] {
    values.iter().fold([1.; 3], |mut product, value| {
        for c in 0..3 {
            product[c] *= value[c];
        }
        product
    })
}
/// The normal-incidence categorical estimate uses independent physical masses;
/// GPU f32 coefficients and sum/div rounding may move a small number of u24 bins.
/// A conservative independent bound propagates fixed coefficient windows before
/// observing output; exact branch/support and pair sums are separate gates.
pub(super) fn q_interval(factor: f64, eta: f64, tint: [f64; 3]) -> [f64; 2] {
    let masses = optics::masses(optics::atoms(
        factor,
        eta,
        1.,
        tint,
        optics::authored_f0(eta),
    ));
    if masses[3] == 0. {
        return [0.; 2];
    }
    let lo = masses.map(|v| {
        if v == 0. {
            0.
        } else {
            (v - (3e-6 + 3e-5 * v.abs())).max(0.)
        }
    });
    let hi = masses.map(|v| {
        if v == 0. {
            0.
        } else {
            v + 3e-6 + 3e-5 * v.abs()
        }
    });
    let l = lo[3] / (lo[3] + hi[..3].iter().sum::<f64>());
    let h = hi[3] / (hi[3] + lo[..3].iter().sum::<f64>());
    let error = 4. / f64::from(optics::BINS) + 2e-6;
    [
        (l - error).max(1. / f64::from(optics::BINS)),
        (h + error).min(1.),
    ]
}

/// Independent smooth neutral full-mixture solid-angle density at normal incidence.
/// The delta mirror mass is a distinct measure and contributes no continuous PDF.
pub(super) fn smooth_base_pdf(eta: f64, tint: [f64; 3]) -> f64 {
    let f0 = f64::from(optics::authored_f0(eta) as f32);
    // The original three-family opaque proposal uses Rec.709 luminance.
    // Its zero-luminance fallback preserves tiny positive support; the new
    // ThinFour proposal deliberately uses max RGB and is a different contract.
    let luminance = 0.2126 * tint[0] + 0.7152 * tint[1] + 0.0722 * tint[2];
    let proxy = if luminance > 0. {
        luminance
    } else {
        tint.into_iter().fold(0., f64::max)
    };
    let diffuse = proxy * (1. - f0);
    let counts = optics::bins([f0, 0., diffuse, 0.]);
    f64::from(counts[2]) / f64::from(optics::BINS) / std::f64::consts::PI
}
