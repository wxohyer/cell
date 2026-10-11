//! CPU mathematical references and directional-table qualification. No GPU
//! adapter, shader or renderer is invoked. Reference integration is independent
//! of the production CPU table generator checked by the final tests.
//! These tests do not qualify production shader evaluation or sampling.
#[path = "support/anisotropy_reference.rs"]
mod reference;
use reference::*;
mod bsdf_energy_data {
    include!("../src/pathtrace/bsdf_energy_data.rs");
}

fn near(a: f64, b: f64, tolerance: f64, label: &str) {
    assert!(
        (a - b).abs() <= tolerance,
        "{label}: {a:.12} vs {b:.12}, tolerance {tolerance}"
    );
}
fn relative(a: f64, b: f64, tolerance: f64, label: &str) {
    near(a, b, tolerance * a.abs().max(b.abs()).max(1e-30), label);
}

#[test]
fn projected_ndf_normalizes_and_preserves_alpha_area() {
    for rough in [0.1, 0.3, 0.7, 1.] {
        for strength in [0., 0.5, 1.] {
            let a = Axes::new(rough, strength);
            relative(
                (a.x * a.y).sqrt(),
                rough * rough,
                2e-15,
                "area equivalent alpha",
            );
            near(
                projected_ndf_mass(a, 32, 128),
                1.,
                2e-12,
                "projected NDF mass",
            );
        }
    }
}

#[test]
fn pointwise_reciprocity_and_quarter_turn_exchange_axes() {
    for rough in [0.1, 0.4, 1.] {
        for strength in [0., 0.35, 1.] {
            let a = Axes::new(rough, strength);
            for mu_o in [1e-7, 0.1, 0.7, 1.] {
                for mu_i in [1e-7, 0.2, 0.9, 1.] {
                    let wo = direction(mu_o, 0.3);
                    let wi = direction(mu_i, 2.2);
                    let f = single_scatter(wo, wi, a, 0.7);
                    relative(f, single_scatter(wi, wo, a, 0.7), 3e-14, "reciprocity");
                    relative(
                        f,
                        single_scatter(rotate_quarter(wo), rotate_quarter(wi), a.exchanged(), 0.7),
                        3e-14,
                        "quarter turn and axis exchange",
                    );
                    let ms = old_ms_brdf(&bsdf_energy_data::ENERGY_TABLE, rough, wo, wi);
                    relative(
                        ms,
                        old_ms_brdf(&bsdf_energy_data::ENERGY_TABLE, rough, wi, wo),
                        3e-14,
                        "old separable MS reciprocity",
                    );
                }
            }
        }
    }
}

#[test]
fn zero_strength_matches_closed_isotropic_formula_and_is_continuous() {
    for rough in [0.1, 0.3, 0.7, 1.] {
        let alpha = rough * rough;
        let wo = direction(0.07, 0.7);
        let wi = direction(0.8, 2.1);
        let h = unit(std::array::from_fn(|i| wo[i] + wi[i]));
        let d = alpha * alpha / (PI * ((1. - h[2] * h[2]) + alpha * alpha * h[2] * h[2]).powi(2));
        let isotropic_g =
            |mu: f64| 2. * mu / (mu + (alpha * alpha + (1. - alpha * alpha) * mu * mu).sqrt());
        let expected = schlick(0.6, dot(wo, h)) * d * isotropic_g(wo[2]) * isotropic_g(wi[2])
            / (4. * wo[2] * wi[2]);
        let zero = single_scatter(wo, wi, Axes::new(rough, 0.), 0.6);
        relative(zero, expected, 2e-13, "zero-strength isotropic limit");
        for strength in [1e-4, 1e-6, 1e-8] {
            relative(
                single_scatter(wo, wi, Axes::new(rough, strength), 0.6),
                zero,
                4. * strength,
                "continuous strength limit",
            );
        }
    }
}

#[test]
fn vndf_pdf_includes_below_surface_null_mass() {
    for (rough, strength, mu, phi) in [
        (0.5, 0.8, 0.3, 0.2),
        (0.8, 1., 0.1, PI / 2.),
        (1., 0., 1., 0.),
    ] {
        let a = Axes::new(rough, strength);
        let wo = direction(mu, phi);
        let integrated = integrate(wo, a, 512, 2048);
        let (accepted, null) = integrate_pdf_sphere(wo, a, 256, 1024);
        near(accepted + null, 1., 2e-3, "full-sphere VNDF reflection PDF");
        near(
            integrated.accepted,
            accepted,
            2e-3,
            "upper PDF mass independent quadratures",
        );
        near(
            integrated.null,
            null,
            2e-3,
            "null PDF mass independent quadratures",
        );
        assert!(
            null > 0.02,
            "test must exercise a material null mass: {null}"
        );
        let mut sample_accepted = 0u32;
        let mut energy = 0.;
        const COUNT: u32 = 131072;
        for i in 0..COUNT {
            let h = visible_normal(wo, a, hammersley(i, COUNT));
            let wi = reflect(wo, h);
            assert!(h[2] >= 0. && dot(h, wo) > 0.);
            if wi[2] > 0. {
                sample_accepted += 1;
                let pdf = reflection_pdf(wo, wi, a);
                let weight = single_scatter(wo, wi, a, 1.) * wi[2] / pdf;
                relative(weight, g1(wi, a), 3e-12, "VNDF estimator cancellation");
                energy += weight;
            }
        }
        near(
            f64::from(sample_accepted) / f64::from(COUNT),
            accepted,
            1e-3,
            "sampler upper probability",
        );
        near(
            energy / f64::from(COUNT),
            integrated.energy,
            1e-3,
            "VNDF vs NDF energy",
        );
        println!(
            "VNDF r={rough} s={strength} mu={mu} accepted={accepted:.9} null={null:.9} E={:.9}",
            integrated.energy
        );
    }
}

#[test]
fn grazing_and_extreme_axes_remain_finite_without_brightness_clamp() {
    for rough in [0.1, 1.] {
        for strength in [0., 1.] {
            let a = Axes::new(rough, strength);
            for mu in [1e-12, 1e-7, 0.01, 1.] {
                let wo = direction(mu, 0.3);
                for u in [[0., 0.], [1e-12, 0.5], [0.5, 1. - 1e-12], [1. - 1e-12, 0.9]] {
                    let h = visible_normal(wo, a, u);
                    let wi = reflect(wo, h);
                    for value in h.into_iter().chain(wi).chain([
                        distribution(h, a),
                        g1(wo, a),
                        reflection_pdf(wo, wi, a),
                        single_scatter(wo, wi, a, 1.),
                    ]) {
                        assert!(
                            value.is_finite(),
                            "nonfinite r={rough} s={strength} mu={mu} u={u:?}"
                        );
                    }
                    assert!(distribution(h, a) >= 0.);
                    assert!((0.0..=1.).contains(&g1(wo, a)));
                }
            }
        }
    }
}

#[test]
fn old_isotropic_ms_is_demonstrably_unqualified_for_full_anisotropy_range() {
    // This is a regression proving the approximation is inadequate, not a
    // loosened acceptance gate. The exact lossless white-furnace target is 1.
    for (rough, mu, expected) in [
        (0.85, 0.1, 0.5750931895117731),
        (0.2, 0.05, 1.0682686903202756),
    ] {
        let wo = direction(mu, PI / 2.);
        let integrated = integrate(wo, Axes::new(rough, 1.), 384, 1536);
        let isotropic = isotropic_energy(&bsdf_energy_data::ENERGY_TABLE, rough, mu);
        let furnace = 1. + integrated.energy - isotropic[0];
        near(furnace, expected, 5e-5, "independent furnace regression");
        assert!(
            (furnace - 1.).abs() > 0.05,
            "old isotropic MS must not qualify full strength"
        );
        println!(
            "UNQUALIFIED_OLD_MS r={rough} s=1 mu={mu} phi=90deg furnace={furnace:.12} exact=1"
        );
    }
}

#[path = "../src/pathtrace/anisotropy_energy.rs"]
mod production_energy;

#[test]
fn directional_table_rejects_invalid_inputs_and_honors_cancellation() {
    for (r, s) in [
        (f32::NAN, 0.),
        (0.09, 0.5),
        (1.01, 0.5),
        (0.5, f32::NAN),
        (0.5, -0.1),
        (0.5, 1.01),
    ] {
        assert!(production_energy::build(r, s, &|| false).is_err());
    }
    let calls = std::cell::Cell::new(0);
    let result = production_energy::build(0.5, 1., &|| {
        calls.set(calls.get() + 1);
        calls.get() >= 5
    });
    assert!(result.unwrap_err().contains("cancelled"));
    assert_eq!(
        calls.get(),
        5,
        "cancellation is checked before every direction node"
    );
}

#[test]
fn directional_table_matches_independent_white_furnace_and_colored_moments() {
    for (rough, strength) in [(0.1f32, 1f32), (0.2, 1.), (0.5, 0.5), (0.85, 1.), (1., 1.)] {
        let table = production_energy::build(rough, strength, &|| false).unwrap();
        assert_eq!(table.len(), 4257);
        for pixel in &table {
            assert!(pixel.iter().all(|x| x.is_finite()));
            assert!((0.0..=1.).contains(&pixel[0]));
            assert!((0.0..=pixel[0]).contains(&pixel[1]));
            assert_eq!(
                pixel[2..],
                table[0][2..],
                "MS means must not vary by direction"
            );
        }
        let mean = tabulated_average(&table);
        near(
            mean[0],
            f64::from(table[0][2]),
            1e-7,
            "exact cosine-weighted E average",
        );
        near(
            mean[1],
            f64::from(table[0][3]),
            1e-7,
            "exact cosine-weighted B average",
        );
        let mut max_e = 0f64;
        let mut max_b = 0f64;
        for mu in [
            1e-6,
            1e-4,
            0.001,
            0.009034012887704057,
            0.01,
            0.05,
            0.1,
            0.3,
            0.6,
            1.,
        ] {
            for phi in [
                0.,
                PI / 11.,
                PI / 4.,
                PI / 2. - 0.025,
                PI / 2. - 0.02,
                PI / 2.,
            ] {
                let wo = direction(mu, phi);
                let reference = integrate(
                    wo,
                    Axes::new(f64::from(rough), f64::from(strength)),
                    256,
                    1024,
                );
                let sampled = tabulated_energy(&table, wo);
                let error_e = (reference.energy - sampled[0]).abs();
                let error_b = (reference.schlick_basis - sampled[1]).abs();
                max_e = max_e.max(error_e);
                max_b = max_b.max(error_b);
                // Same fixed 0.003 absolute model tolerance as the opaque
                // white-furnace gate, without Monte Carlo SEM allowance here.
                near(
                    reference.energy,
                    sampled[0],
                    0.003,
                    "independent directional E",
                );
                near(
                    reference.schlick_basis,
                    sampled[1],
                    0.003,
                    "independent directional B",
                );
                let furnace =
                    reference.energy + (1. - sampled[0]) * (1. - mean[0]) / (1. - sampled[2]);
                near(furnace, 1., 0.003, "directional SS plus MS white furnace");
                for f0 in [0., 0.04, 0.5, 1.] {
                    let actual = f0 * reference.energy + (1. - f0) * reference.schlick_basis;
                    let predicted = f0 * sampled[0] + (1. - f0) * sampled[1];
                    near(actual, predicted, 0.003, "colored SS moment combination");
                }
            }
        }
        println!(
            "DIRECTIONAL_TABLE r={rough} s={strength} max_E={max_e:.9} max_B={max_b:.9} stored_avg={:?} integrated_avg={mean:?}",
            &table[0][2..]
        );
    }
}

#[test]
fn directional_table_is_continuous_at_zero_strength() {
    let rough = 0.5f32;
    let zero = production_energy::build(rough, 0., &|| false).unwrap();
    for (i, pixel) in zero.iter().enumerate() {
        let mu = 1e-6 * (1e6f64).powf((i / 33) as f64 / 128.);
        let old = isotropic_energy(&bsdf_energy_data::ENERGY_TABLE, f64::from(rough), mu);
        for c in 0..4 {
            near(
                f64::from(pixel[c]),
                old[c],
                6e-8,
                "zero strength uses old LUT",
            );
        }
    }
    for strength in [1e-5f32, 1e-3] {
        let table = production_energy::build(rough, strength, &|| false).unwrap();
        let mut max_change = 0f64;
        for (new, old) in table.iter().zip(&zero) {
            for c in 0..4 {
                max_change = max_change.max((f64::from(new[c]) - f64::from(old[c])).abs());
            }
        }
        assert!(
            max_change <= 2. * f64::from(strength) + 6e-8,
            "zero limit jumps: strength={strength}, max_change={max_change}"
        );
        println!("DIRECTIONAL_ZERO_LIMIT s={strength} max_change={max_change:.12}");
    }
}
