#![cfg(feature = "pathtrace")]
//! T0 independent f64 oracle for the proposed scalar, unpolarized thin_sheet.
//! No production BSDF, LUT, shader, GPU or author-format code is imported.
//! Averaging the two interface polarizations before the internal series is the
//! approved PBRT scalar convention, not a polarized transport implementation.

use std::f64::consts::PI;

const ETAS: [f64; 6] = [0., 1., 1.33, 1.5, 2.42, 4.];
const COSINES: [f64; 9] = [0., 1e-6, 1e-4, 1e-2, 0.1, 0.5, 0.8, 0.99, 1.];

#[derive(Clone, Copy, Debug)]
struct Flux {
    r: f64,
    t: f64,
}

#[derive(Clone, Copy, Debug)]
struct Interface {
    s: Flux,
    p: Flux,
}

impl Interface {
    fn scalar(self) -> Flux {
        Flux {
            r: 0.5 * (self.s.r + self.p.r),
            t: 0.5 * (self.s.t + self.p.t),
        }
    }
}

// Scale the Fresnel amplitudes by eta before squaring. Transmission is
// evaluated independently rather than subtracting rounded reflectance from 1.
fn interface(eta: f64, signed_cosine: f64) -> Option<Interface> {
    if !eta.is_finite()
        || !(eta == 0. || eta >= 1.)
        || !signed_cosine.is_finite()
        || signed_cosine.abs() > 1.
    {
        return None;
    }
    let exact = |r, t| Interface {
        s: Flux { r, t },
        p: Flux { r, t },
    };
    if eta == 0. {
        return Some(exact(1., 0.));
    }
    if eta == 1. {
        return Some(exact(0., 1.));
    }
    let c = signed_cosine.abs();
    if c == 0. {
        return Some(exact(1., 0.));
    }
    let inverse = 1. / eta;
    let ct = ((1. - inverse * inverse) + (c * inverse).powi(2)).sqrt();
    let polarization = |a: f64, b: f64| {
        let denominator = a + b;
        let amplitude = (a - b) / denominator;
        Flux {
            r: amplitude * amplitude,
            t: 4. * (a / denominator) * (b / denominator),
        }
    };
    Some(Interface {
        s: polarization(c * inverse, ct),
        p: polarization(c, ct * inverse),
    })
}

fn sheet_from_interface(single: Flux) -> Flux {
    Flux {
        r: 2. * single.r / (1. + single.r),
        t: single.t / (1. + single.r),
    }
}

fn sheet(eta: f64, cosine: f64) -> Option<Flux> {
    Some(sheet_from_interface(interface(eta, cosine)?.scalar()))
}

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        actual.is_finite() && (actual - expected).abs() <= tolerance,
        "actual={actual:.17e} expected={expected:.17e} tolerance={tolerance:.3e}"
    );
}

// Independently express the selected smooth neutral IOR=1.5 opaque reference.
// This is not a validation of the production shader's complete opaque profile.
// The diffuse term is reciprocal: To(wo) * To(wi) / (pi * average_To).
fn opaque_r(cosine: f64) -> f64 {
    0.04 + 0.96 * (1. - cosine.abs()).powi(5)
}

fn opaque_t(cosine: f64) -> f64 {
    // Expanded complement: avoid 1 - pow(1-c, 5) at small c.
    let c = cosine.abs();
    0.96 * c * (5. + c * (-10. + c * (10. + c * (-5. + c))))
}

fn opaque_diffuse(wo: f64, wi: f64, color: f64) -> f64 {
    color * opaque_t(wo) * opaque_t(wi) / (PI * (0.96 * 20. / 21.))
}

fn mixture_atoms(t: f64, old_r: f64, plate: Flux, color: f64) -> Option<Flux> {
    if !t.is_finite() || !(0. ..=1.).contains(&t) {
        return None;
    }
    // Preserve the t=0 algebraic branch, without approximating tiny positive t.
    if t == 0. {
        return Some(Flux { r: old_r, t: 0. });
    }
    Some(Flux {
        r: (1. - t) * old_r + t * plate.r,
        t: t * plate.t * color,
    })
}

#[test]
fn stable_two_polarizations_complement_and_independent_amplitudes_grid() {
    for eta in ETAS {
        for cosine in COSINES {
            let value = interface(eta, cosine).unwrap();
            for polarization in [value.s, value.p, value.scalar()] {
                assert!((0. ..=1.).contains(&polarization.r));
                assert!((0. ..=1.).contains(&polarization.t));
                near(polarization.r + polarization.t, 1., 1e-12);
            }
            if eta > 1. {
                // Conventional unscaled amplitudes are a separate expression
                // from the stable, separately evaluated R/U calculation.
                let transmitted_angle = ((1. - cosine * cosine).sqrt() / eta).asin();
                let ct = transmitted_angle.cos();
                let rs = (cosine - eta * ct) / (cosine + eta * ct);
                let rp = (eta * cosine - ct) / (eta * cosine + ct);
                near(value.s.r, rs * rs, 1e-12);
                near(value.p.r, rp * rp, 1e-12);
            }
        }
    }
}

#[test]
fn normal_incidence_is_two_interfaces_not_single_fresnel() {
    let single = interface(1.5, 1.).unwrap().scalar();
    let plate = sheet(1.5, 1.).unwrap();
    near(single.r, 1. / 25., 1e-15);
    near(single.t, 24. / 25., 1e-15);
    near(plate.r, 1. / 13., 1e-15);
    near(plate.t, 12. / 13., 1e-15);
    assert!((plate.r - single.r).abs() > 0.03);
}

#[test]
fn index_matched_grazing_and_ior_zero_limits_are_explicit() {
    for cosine in COSINES {
        for side in [cosine, -cosine] {
            let matched = sheet(1., side).unwrap();
            assert_eq!(matched.r, 0.);
            assert_eq!(matched.t, 1.);
            let infinite_marker = sheet(0., side).unwrap();
            assert_eq!(infinite_marker.r, 1.);
            assert_eq!(infinite_marker.t, 0.);
        }
    }
    for eta in [1.33, 1.5, 2.42, 4.] {
        let grazing = sheet(eta, 0.).unwrap();
        assert_eq!(grazing.r, 1.);
        assert_eq!(grazing.t, 0.);
        assert!(sheet(eta, 1e-6).unwrap().t > 0.);
    }
}

#[test]
fn internal_reflection_series_is_bounded_instead_of_claiming_grazing_convergence() {
    for eta in ETAS {
        for cosine in COSINES {
            let single = interface(eta, cosine).unwrap().scalar();
            let exact = sheet_from_interface(single);
            if single.t == 0. {
                assert_eq!(exact.r, 1.);
                assert_eq!(exact.t, 0.);
                continue;
            }
            let ratio = single.r * single.r;
            let mut reflected = single.r;
            let mut transmitted = 0.;
            let mut power = 1.;
            for n in 1..=4096 {
                reflected += single.t * single.t * single.r * power;
                transmitted += single.t * single.t * power;
                power *= ratio;
                if [1, 4, 64, 4096].contains(&n) {
                    // Exact geometric-series remainders after n terms. Stable
                    // denominator U*(1+F), with floating roundoff accounted for.
                    let t_tail = single.t * power / (1. + single.r);
                    let r_tail = single.r * t_tail;
                    let roundoff = 32. * f64::EPSILON * (n + 1) as f64;
                    assert!((exact.r - reflected).abs() <= r_tail + roundoff);
                    assert!((exact.t - transmitted).abs() <= t_tail + roundoff);
                    near(reflected + r_tail, exact.r, roundoff);
                    near(transmitted + t_tail, exact.t, roundoff);
                }
            }
            if eta == 1.5 && cosine == 1e-6 {
                // A fixed iteration count is not a convergence certificate.
                assert!(exact.t - transmitted > 0.5 * exact.t);
            }
        }
    }
}

#[test]
fn reciprocal_opaque_diffuse_integral_and_convex_energy_with_tint() {
    let intervals = 1024;
    let h = 1. / intervals as f64;
    let mut integral = 0.;
    for i in 0..=intervals {
        let mu = i as f64 * h;
        let weight = if i == 0 || i == intervals {
            1.
        } else if i % 2 == 0 {
            2.
        } else {
            4.
        };
        integral += weight * opaque_t(mu) * mu;
    }
    let incoming_mean = 2. * h * integral / 3.;
    near(incoming_mean, 0.96 * 20. / 21., 1e-12);
    for eta in ETAS {
        for cosine in COSINES {
            let plate = sheet(eta, cosine).unwrap();
            for t in [0., 1e-12, 0.01, 0.5, 1. - 1e-12, 1.] {
                for color in [0., 0.2, 0.7, 1.] {
                    let atoms = mixture_atoms(t, opaque_r(cosine), plate, color).unwrap();
                    let diffuse = (1. - t) * color * opaque_t(cosine);
                    let energy = atoms.r + atoms.t + diffuse;
                    let absorption = (1. - color) * ((1. - t) * opaque_t(cosine) + t * plate.t);
                    near(energy + absorption, 1., 1e-12);
                    assert!(energy >= 0. && energy <= 1. + 1e-12);
                    // Compare the analytic diffuse energy to separate Simpson integration.
                    let integrated_diffuse =
                        (1. - t) * color * opaque_t(cosine) * incoming_mean / (0.96 * 20. / 21.);
                    near(integrated_diffuse, diffuse, 1e-12);
                }
            }
        }
    }
}

#[test]
fn selected_neutral_mixture_reciprocity_and_zero_factor_reference_bits() {
    for wo in COSINES {
        for wi in COSINES {
            for t in [0., 0.01, 0.5, 1.] {
                for color in [0., 0.2, 1.] {
                    near(
                        (1. - t) * opaque_diffuse(wo, wi, color),
                        (1. - t) * opaque_diffuse(wi, wo, color),
                        1e-15,
                    );
                }
            }
        }
        for eta in ETAS {
            let front = sheet(eta, wo).unwrap();
            let back = sheet(eta, -wo).unwrap();
            assert_eq!(front.r.to_bits(), back.r.to_bits());
            assert_eq!(front.t.to_bits(), back.t.to_bits());
            let old = opaque_r(wo);
            let zero = mixture_atoms(0., old, front, 0.2).unwrap();
            assert_eq!(zero.r.to_bits(), old.to_bits());
            assert_eq!(zero.t.to_bits(), 0f64.to_bits());
        }
    }
}

#[test]
fn tiny_positive_factors_are_not_zero_and_signed_zeros_are_explicit() {
    let plate = sheet(1.5, 1.).unwrap();
    let half_minimum_f32 = f64::from(f32::from_bits(1)) * 0.5;
    for factor in [
        f64::MIN_POSITIVE,
        1e-30,
        half_minimum_f32.next_down(),
        half_minimum_f32,
        half_minimum_f32.next_up(),
    ] {
        let atoms = mixture_atoms(factor, 0.04, plate, 1.).unwrap();
        assert!(atoms.t > 0., "positive factor {factor:.17e} lost support");
        assert_eq!(atoms.t.to_bits(), (factor * plate.t).to_bits());
    }
    for zero in [0f64, -0f64] {
        let atoms = mixture_atoms(zero, 0.04, plate, 1.).unwrap();
        assert_eq!(atoms.r.to_bits(), 0.04f64.to_bits());
        assert_eq!(atoms.t.to_bits(), 0f64.to_bits());
        let infinite_marker = sheet(zero, 0.5).unwrap();
        assert_eq!(infinite_marker.r, 1.);
        assert_eq!(infinite_marker.t, 0.);
        let matched_grazing = sheet(1., zero).unwrap();
        assert_eq!(matched_grazing.r, 0.);
        assert_eq!(matched_grazing.t, 1.);
    }
    // No f32 conversion occurs above. Positive f64 support is not a GPU FTZ test.
}

#[test]
fn scalar_internal_series_is_not_claimed_as_polarized_transport() {
    let interface = interface(1.5, 0.5).unwrap();
    let scalar = sheet_from_interface(interface.scalar());
    let s = sheet_from_interface(interface.s);
    let p = sheet_from_interface(interface.p);
    let polarized_average = 0.5 * (s.r + p.r);
    // Nonlinear series and polarization averaging do not commute. Lock the
    // selected scalar convention explicitly instead of silently changing it.
    assert!(scalar.r - polarized_average > 1e-3);
    near(scalar.r + scalar.t, 1., 1e-12);
}

#[test]
fn invalid_numeric_inputs_are_not_clamped_into_physical_parameters() {
    for eta in [f64::NAN, f64::INFINITY, -1., 0.5, f64::MIN_POSITIVE] {
        assert!(interface(eta, 0.5).is_none());
    }
    for cosine in [f64::NAN, f64::INFINITY, (-1f64).next_down(), 1f64.next_up()] {
        assert!(interface(1.5, cosine).is_none());
    }
    for factor in [f64::NAN, f64::INFINITY, -f64::MIN_POSITIVE, 1f64.next_up()] {
        assert!(mixture_atoms(factor, 0.04, sheet(1.5, 1.).unwrap(), 1.).is_none());
    }
}
