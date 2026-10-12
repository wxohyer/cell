//! Independent f64 contracts for the upcoming IOR/specular renderer profile.
//! These tests do not claim the production WGSL implements this model yet.
const PI: f64 = std::f64::consts::PI;
fn ior_f0(ior: f64) -> f64 {
    if ior == 0. {
        1.
    } else {
        ((ior - 1.) / (ior + 1.)).powi(2)
    }
}
fn endpoints(ior: f64, weight: f64, color: [f64; 3]) -> ([f64; 3], f64) {
    (color.map(|c| weight * (ior_f0(ior) * c).min(1.)), weight)
}
fn fresnel(f0: f64, f90: f64, mu: f64) -> f64 {
    f0 + (f90 - f0) * (1. - mu).powi(5)
}
// E and B are directional integrals of geometry-only GGX and its Schlick
// fifth-power basis. Their cosine hemisphere means are supplied independently.
#[derive(Clone, Copy)]
struct Energy {
    e: f64,
    b: f64,
    ea: f64,
    ba: f64,
}
fn multiple(f0: f64, f90: f64, ea: f64) -> f64 {
    let average_fresnel = f0 + (f90 - f0) / 21.;
    average_fresnel.powi(2) * ea / (1. - average_fresnel * (1. - ea))
}
fn reflectance(f0: f64, f90: f64, energy: Energy) -> f64 {
    f0 * energy.e + (f90 - f0) * energy.b + multiple(f0, f90, energy.ea) * (1. - energy.e)
}
fn mean_reflectance(f0: f64, f90: f64, energy: Energy) -> f64 {
    reflectance(
        f0,
        f90,
        Energy {
            e: energy.ea,
            b: energy.ba,
            ..energy
        },
    )
}
fn max3(v: [f64; 3]) -> f64 {
    v.into_iter().fold(0., f64::max)
}
fn new_diffuse(
    base: [f64; 3],
    metal: f64,
    d0: [f64; 3],
    d90: f64,
    outgoing: Energy,
    incoming: Energy,
) -> [f64; 3] {
    let f0 = max3(d0);
    let to = 1. - reflectance(f0, d90, outgoing);
    let ti = 1. - reflectance(f0, d90, incoming);
    let ta = 1. - mean_reflectance(f0, d90, outgoing);
    if ta == 0. {
        return [0.; 3];
    }
    base.map(|c| c * (1. - metal) * to * ti / (PI * ta))
}
#[test]
fn ior_and_specular_endpoints_are_stable_and_clamp_before_weight() {
    assert_eq!((ior_f0(1.5) as f32).to_bits(), 0.04f32.to_bits());
    assert_eq!(ior_f0(0.), 1.);
    assert_eq!(ior_f0(1.), 0.);
    assert!(ior_f0(f64::MAX).is_finite());
    assert_eq!(ior_f0(f64::MAX), 1.);
    let (f0, f90) = endpoints(1.5, 0.25, [100., 1., 0.]);
    assert_eq!(f0, [0.25, 0.010000000000000002, 0.]);
    assert_eq!(f90, 0.25);
    for mu in [0., 0.001, 0.5, 1.] {
        assert!((0. ..=f90).contains(&fresnel(f0[1], f90, mu)));
    }
}
#[test]
fn schlick_cosine_average_matches_independent_midpoint_integration() {
    let steps = 100_000;
    for (f0, f90) in [(0.04, 1.), (0., 0.3), (0.7, 0.9), (1., 1.)] {
        let integral: f64 = (0..steps)
            .map(|i| {
                let mu = (i as f64 + 0.5) / steps as f64;
                2. * mu * fresnel(f0, f90, mu) / steps as f64
            })
            .sum();
        assert!((integral - (f0 + (f90 - f0) / 21.)).abs() < 1e-9);
    }
}
#[test]
fn scalar_dielectric_budget_is_reciprocal_and_bounds_metal_mixture() {
    let outgoing = Energy {
        e: 0.6,
        b: 0.04,
        ea: 0.7,
        ba: 0.03,
    };
    let incoming = Energy {
        e: 0.9,
        b: 0.01,
        ..outgoing
    };
    for ior in [0., 1., 1.5, 2.5, f64::MAX] {
        for weight in [0., 0.3, 1.] {
            let (d0, d90) = endpoints(ior, weight, [0.2, 1., 4.]);
            let dominant = max3(d0);
            let scalar = reflectance(dominant, d90, outgoing);
            let actual_max = max3(d0.map(|c| reflectance(c, d90, outgoing)));
            assert!((scalar - actual_max).abs() < 1e-14);
            assert!(
                (mean_reflectance(dominant, d90, outgoing)
                    - max3(d0.map(|c| mean_reflectance(c, d90, outgoing))))
                .abs()
                    < 1e-14
            );
            for metal in [0., 0.25, 0.5, 1.] {
                let base = [0.8, 0.3, 0.05];
                let forward = new_diffuse(base, metal, d0, d90, outgoing, incoming);
                let reverse = new_diffuse(base, metal, d0, d90, incoming, outgoing);
                for c in 0..3 {
                    assert!((forward[c] - reverse[c]).abs() < 1e-14);
                    // Diffuse hemisphere integral is base*(1-m)*(1-max R_d).
                    // Each dielectric channel <= max R_d, and metal R <= 1.
                    let r = (1. - metal) * reflectance(d0[c], d90, outgoing)
                        + metal * reflectance(base[c], 1., outgoing);
                    let total = r + base[c] * (1. - metal) * (1. - scalar);
                    assert!((-1e-14..=1. + 1e-14).contains(&total));
                }
            }
        }
    }
}
#[test]
fn uniform_coupling_exposes_legacy_colored_semimetal_difference() {
    let e = Energy {
        e: 0.6,
        b: 0.04,
        ea: 0.7,
        ba: 0.03,
    };
    let base = [0.8, 0.3, 0.05];
    let (d0, d90) = endpoints(1.5, 1., [1.; 3]);
    for metal in [0., 0.5, 1.] {
        let new_diff = new_diffuse(base, metal, d0, d90, e, e);
        let legacy: [f64; 3] = std::array::from_fn(|c| {
            let f0 = 0.04 * (1. - metal) + base[c] * metal;
            let t = 1. - reflectance(f0, 1., e);
            base[c] * (1. - metal) * t * t / (PI * (1. - mean_reflectance(f0, 1., e)))
        });
        if metal == 0. || metal == 1. {
            for c in 0..3 {
                assert!((new_diff[c] - legacy[c]).abs() < 1e-14);
            }
        } else {
            assert!((new_diff[0] - legacy[0]).abs() > 0.01);
            println!("default colored semimetal diffuse: legacy={legacy:?}, proposed={new_diff:?}");
            let legacy_r = reflectance(0.04 * (1. - metal) + base[0] * metal, 1., e);
            let proposed_r =
                (1. - metal) * reflectance(d0[0], d90, e) + metal * reflectance(base[0], 1., e);
            assert!((legacy_r - proposed_r).abs() > 0.001);
            println!(
                "default colored semimetal reflectance R: legacy={legacy_r}, proposed={proposed_r}"
            );
        }
    }
}

#[test]
fn diffuse_hemisphere_normalization_matches_independent_quadrature() {
    // A bounded analytic pair of directional basis functions isolates the
    // energy-coupling identity from production LUT generation/interpolation.
    let energy = |mu: f64| Energy {
        e: 0.55 + 0.3 * mu,
        b: 0.02 * (1. - mu).powi(5),
        ea: 0.75,
        ba: 0.02 / 21.,
    };
    let base = [0.8, 0.3, 0.05];
    let (d0, d90) = endpoints(2.5, 0.6, [0.2, 1., 4.]);
    let metal = 0.5;
    let outgoing = energy(0.3);
    let steps = 50_000;
    let mut integral = [0.; 3];
    for i in 0..steps {
        let mu = (i as f64 + 0.5) / steps as f64;
        let f = new_diffuse(base, metal, d0, d90, outgoing, energy(mu));
        for c in 0..3 {
            integral[c] += 2. * PI * mu * f[c] / steps as f64;
        }
    }
    let remaining = 1. - reflectance(max3(d0), d90, outgoing);
    for c in 0..3 {
        assert!((integral[c] - base[c] * (1. - metal) * remaining).abs() < 1e-9);
    }
}
