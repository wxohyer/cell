//! Independent numerical acceptance vectors for the general degree-two math model.
//! Lesson strict-a policy, curve identity and UI snapshot authority are separate gates.
use math::polynomial::{Polynomial2, PolynomialForm as Form, RealRoots};
fn close(actual: f64, expected: f64) {
    assert!(actual.is_finite());
    assert!(
        (actual - expected).abs() <= 2e-12 + 2e-12 * expected.abs(),
        "{actual} != {expected}"
    );
}
fn residual(p: Polynomial2, x: f64) {
    let scale = p.a.abs().max(p.b.abs()).max(p.c.abs());
    let (a, b, c) = (p.a / scale, p.b / scale, p.c / scale);
    let denominator = (a * x * x).abs() + (b * x).abs() + c.abs();
    let value = a.mul_add(x, b).mul_add(x, c);
    assert!(
        value.abs() <= 1e-12 * denominator.max(f64::MIN_POSITIVE),
        "root {x} has scaled residual {value} / {denominator} for {p:?}"
    );
}
#[test]
fn lesson_reference_forms_have_independent_vertex_root_and_sample_expectations() {
    for (form, a, p, q, general, vertex, roots) in [
        (
            Form::General,
            1.,
            -2.,
            -3.,
            [1., -2., -3.],
            (1., -4.),
            (-1., 3.),
        ),
        (
            Form::Vertex,
            -2.,
            1.,
            8.,
            [-2., 4., 6.],
            (1., 8.),
            (-1., 3.),
        ),
        (
            Form::Factored,
            2.,
            -1.,
            3.,
            [2., -4., -6.],
            (1., -8.),
            (-1., 3.),
        ),
    ] {
        let polynomial = Polynomial2::from_form(form, a, p, q).unwrap();
        close(polynomial.a, general[0]);
        close(polynomial.b, general[1]);
        close(polynomial.c, general[2]);
        let actual = polynomial.vertex().unwrap();
        close(actual.0, vertex.0);
        close(actual.1, vertex.1);
        let RealRoots::Two(first, second) = polynomial.roots().unwrap() else {
            panic!("expected two roots")
        };
        close(first, roots.0);
        close(second, roots.1);
        for x in [-3., -1., 0., 1., 2., 3., 5.] {
            close(
                polynomial.evaluate(x).unwrap(),
                general[0] * x * x + general[1] * x + general[2],
            );
        }
    }
}
#[test]
fn real_roots_distinguish_two_one_none_linear_constant_and_all_without_display_rounding() {
    for (coefficients, expected) in [
        ((1., -2., -3.), 16.),
        ((1., -4., 4.), 0.),
        ((1., 2., 2.), -4.),
    ] {
        let p = Polynomial2::new(coefficients.0, coefficients.1, coefficients.2).unwrap();
        close(p.discriminant().unwrap(), expected);
    }
    assert_eq!(
        Polynomial2::new(1., -4., 4.).unwrap().roots().unwrap(),
        RealRoots::One(2.)
    );
    assert_eq!(
        Polynomial2::new(1., 2., 2.).unwrap().roots().unwrap(),
        RealRoots::None
    );
    assert_eq!(
        Polynomial2::new(1., 0., 0.).unwrap().roots().unwrap(),
        RealRoots::One(-0.)
    );
    for zero in [0., -0.] {
        let linear = Polynomial2::new(zero, 2., 1.).unwrap();
        assert_eq!(linear.roots().unwrap(), RealRoots::One(-0.5));
        assert_eq!(linear.vertex(), None);
        assert_eq!(
            Polynomial2::new(zero, 0., 3.).unwrap().roots().unwrap(),
            RealRoots::None
        );
        assert_eq!(
            Polynomial2::new(zero, 0., 0.).unwrap().roots().unwrap(),
            RealRoots::All
        );
        assert!(linear.to_form(Form::Vertex).is_err());
        assert!(linear.to_form(Form::Factored).is_err());
    }
    assert_eq!(
        Polynomial2::new(1., 2., 1. + 1e-12)
            .unwrap()
            .roots()
            .unwrap(),
        RealRoots::None
    );
    assert!(
        matches!(Polynomial2::new(1.,2.,1.-1e-12).unwrap().roots().unwrap(),RealRoots::Two(first,second) if first < -1. && second > -1.)
    );
}
#[test]
fn cancellation_prone_roots_keep_the_small_root_and_satisfy_residual_and_vieta() {
    for (p, expected) in [
        (
            Polynomial2::new(1., 1e8, 1.).unwrap(),
            (-99999999.99999999, -1e-8),
        ),
        (
            Polynomial2::new(1e-12, 1., 1.).unwrap(),
            (-999999999999., -1.000000000001),
        ),
        (
            Polynomial2::new(1., -1e8, 1.).unwrap(),
            (1e-8, 99999999.99999999),
        ),
    ] {
        let RealRoots::Two(first, second) = p.roots().unwrap() else {
            panic!("quadratic must not become linear")
        };
        close(first, expected.0);
        close(second, expected.1);
        residual(p, first);
        residual(p, second);
        close(first + second, -p.b / p.a);
        close(first * second, p.c / p.a);
    }
}
#[test]
fn coefficient_scale_does_not_change_roots_when_raw_discriminant_overflows_or_underflows() {
    for scale in [1e-200, 1., 1e200] {
        let p = Polynomial2::new(scale, -2. * scale, -3. * scale).unwrap();
        let RealRoots::Two(first, second) = p.roots().unwrap() else {
            panic!("scale must not change root classification")
        };
        close(first, -1.);
        close(second, 3.);
        residual(p, first);
        residual(p, second);
        assert!(p.normalized_discriminant().unwrap() > 0.);
        if scale == 1e200 {
            assert!(p.discriminant().is_none());
        }
    }
}
#[test]
fn equivalent_three_forms_agree_at_reference_x_and_near_the_vertex() {
    for coefficients in [(1., -2., -3.), (-2., 4., 6.), (2., -4., -6.), (1., -4., 4.)] {
        let p = Polynomial2::new(coefficients.0, coefficients.1, coefficients.2).unwrap();
        for form in [Form::General, Form::Vertex, Form::Factored] {
            let (first, second) = p.to_form(form).unwrap();
            let reconstructed = Polynomial2::from_form(form, p.a, first, second).unwrap();
            let vertex = p.vertex().unwrap().0;
            for x in [
                -3.,
                -1.,
                0.,
                1.,
                2.,
                3.,
                5.,
                vertex - 1e-5,
                vertex,
                vertex + 1e-5,
            ] {
                let expected = p.evaluate(x).unwrap();
                close(reconstructed.evaluate(x).unwrap(), expected);
                let displayed = match form {
                    Form::General => p.a * x * x + first * x + second,
                    Form::Vertex => p.a * (x - first).powi(2) + second,
                    Form::Factored => p.a * (x - first) * (x - second),
                };
                close(displayed, expected);
            }
        }
    }
    assert!(
        Polynomial2::new(1., 2., 2.)
            .unwrap()
            .to_form(Form::Factored)
            .is_err()
    );
}
#[test]
fn exchanging_factored_roots_keeps_the_same_polynomial_and_extrema() {
    for a in [-2., 1., 2.] {
        let first = Polynomial2::from_form(Form::Factored, a, -1., 3.).unwrap();
        let exchanged = Polynomial2::from_form(Form::Factored, a, 3., -1.).unwrap();
        assert_eq!(first, exchanged);
        assert_eq!(first.vertex(), exchanged.vertex());
        assert_eq!(first.roots(), exchanged.roots());
        let (h, k) = first.vertex().unwrap();
        close(h, 1.);
        for x in [h - 1., h + 1.] {
            let y = first.evaluate(x).unwrap();
            assert!(if a > 0. { y > k } else { y < k });
        }
    }
}
#[test]
fn nonfinite_inputs_and_unrepresentable_values_fail_without_silently_clamping_coefficients() {
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for values in [(bad, 1., 1.), (1., bad, 1.), (1., 1., bad)] {
            assert!(Polynomial2::new(values.0, values.1, values.2).is_err());
        }
    }
    let p = Polynomial2::new(1., 2., 3.).unwrap();
    assert_eq!(p.evaluate(f64::NAN), None);
    assert_eq!(p.evaluate(f64::INFINITY), None);
    assert_eq!(p.evaluate(f64::MAX), None);
    assert!(Polynomial2::from_form(Form::Vertex, 1., f64::MAX, 0.).is_err());
    // Conversion may refuse a numerically ill-conditioned display form; it must
    // preserve the original finite polynomial and its stable roots.
    let tiny = Polynomial2::new(1e-12, 1., 1.).unwrap();
    let original = tiny;
    if tiny.to_form(Form::Vertex).is_err() {
        assert_eq!(tiny, original);
        assert!(matches!(tiny.roots().unwrap(), RealRoots::Two(_, _)));
    }
}
