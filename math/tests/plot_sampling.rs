use math::plot::{
    FunctionSampler, PlotPoint, Sample, SampledCurve, SamplingConfig, clip_plot_line,
};

fn sample(config: SamplingConfig, f: impl Fn(f64) -> Sample) -> SampledCurve {
    let limit = config.max_evaluations;
    let mut job = FunctionSampler::new(config).unwrap();
    while let Some(x) = job.next_x() {
        assert_eq!(job.next_x(), Some(x), "polling must not consume a request");
        job.submit(f(x)).unwrap();
        assert!(job.evaluations() <= limit);
    }
    job.finish().unwrap()
}

#[test]
fn smooth_functions_remain_finite_and_cover_the_requested_interval() {
    for f in [f64::sin as fn(f64) -> f64, f64::exp] {
        let curve = sample(
            SamplingConfig {
                x: [-2., 2.],
                ..Default::default()
            },
            |x| Sample::from_finite(f(x)),
        );
        assert!(!curve.limited);
        assert_eq!(curve.segments.first().unwrap().first().unwrap().x, -2.);
        assert_eq!(curve.segments.last().unwrap().last().unwrap().x, 2.);
        for p in curve.segments.iter().flatten() {
            assert!(p.x.is_finite() && p.y.is_finite());
            assert!((p.y - f(p.x)).abs() < 1e-12);
        }
    }
}

#[test]
fn unsampled_poles_and_step_discontinuities_do_not_get_bridged() {
    for pole in [0.013, 0.371] {
        let curve = sample(
            SamplingConfig {
                x: [-1., 1.],
                y: [-5., 5.],
                ..Default::default()
            },
            |x| Sample::from_finite(1. / (x - pole)),
        );
        assert!(curve.segments.iter().flatten().any(|p| p.x < pole));
        assert!(curve.segments.iter().flatten().any(|p| p.x > pole));
        for segment in curve.segments {
            assert!(
                !segment.windows(2).any(|p| p[0].x < pole && p[1].x > pole),
                "pole {pole} bridged"
            );
        }
    }
    let curve = sample(
        SamplingConfig {
            x: [-1., 1.],
            ..Default::default()
        },
        |x| Sample::valid(if x < 0.013 { 0. } else { 1. }),
    );
    for segment in curve.segments {
        assert!(segment.windows(2).all(|p| p[0].y == p[1].y));
    }
}

#[test]
fn domain_gaps_and_budget_exhaustion_have_distinct_results() {
    let domain = sample(
        SamplingConfig {
            x: [-1., 1.],
            ..Default::default()
        },
        |x| {
            if x < 0. {
                Sample::gap()
            } else {
                Sample::valid(x.sqrt())
            }
        },
    );
    assert!(domain.gaps > 0);
    assert!(domain.segments.iter().flatten().all(|p| p.x >= 0.));
    let limited = sample(
        SamplingConfig {
            max_evaluations: 16,
            ..Default::default()
        },
        |x| Sample::valid((x * 10000.).sin()),
    );
    assert!(limited.limited);
    assert!(limited.evaluations <= 16);
    assert_eq!(limited.gaps, 0);
}

#[test]
fn invalid_requests_and_partial_jobs_fail_without_consuming_pending_request() {
    assert!(
        FunctionSampler::new(SamplingConfig {
            x: [0., f64::INFINITY],
            ..Default::default()
        })
        .is_err()
    );
    assert!(
        FunctionSampler::new(SamplingConfig {
            x: [1., 1.],
            ..Default::default()
        })
        .is_err()
    );
    let mut job = FunctionSampler::new(Default::default()).unwrap();
    assert!(job.submit(Sample::valid(1.)).is_err());
    let x = job.next_x();
    assert!(job.submit(Sample::valid(f64::NAN)).is_err());
    assert_eq!(job.next_x(), x);
    assert_eq!(job.evaluations(), 0);
    assert!(job.finish().is_err());
}

#[test]
fn clipping_bounds_geometry_before_f32_conversion() {
    let line = clip_plot_line(
        PlotPoint::new(-1e100, -1e100),
        PlotPoint::new(1e100, 1e100),
        [-1., 1.],
        [-1., 1.],
    )
    .unwrap();
    for p in line {
        assert!((0. ..=1.).contains(&p.x) && (0. ..=1.).contains(&p.y));
    }
    assert!(
        clip_plot_line(
            PlotPoint::new(5., 5.),
            PlotPoint::new(6., 6.),
            [-1., 1.],
            [-1., 1.]
        )
        .is_none()
    );
}

#[test]
fn tangent_poles_and_log_domain_are_not_rendered_as_continuous_curves() {
    let tangent = sample(
        SamplingConfig {
            x: [-2., 2.],
            y: [-5., 5.],
            ..Default::default()
        },
        |x| Sample::from_finite(x.tan()),
    );
    for pole in [-std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2] {
        assert!(tangent.segments.iter().flatten().any(|p| p.x < pole));
        assert!(tangent.segments.iter().flatten().any(|p| p.x > pole));
        assert!(
            tangent
                .segments
                .iter()
                .all(|s| s.windows(2).all(|p| !(p[0].x < pole && p[1].x > pole)))
        );
    }
    let logarithm = sample(
        SamplingConfig {
            x: [-1., 2.],
            ..Default::default()
        },
        |x| {
            if x <= 0. {
                Sample::gap()
            } else {
                Sample::from_finite(x.ln())
            }
        },
    );
    assert!(logarithm.gaps > 0);
    assert!(!logarithm.segments.is_empty());
    assert!(
        logarithm
            .segments
            .iter()
            .flatten()
            .all(|p| p.x > 0. && p.y.is_finite())
    );
    let overflow = sample(
        SamplingConfig {
            x: [700., 720.],
            ..Default::default()
        },
        |x| Sample::from_finite(x.exp()),
    );
    assert!(overflow.gaps > 0);
    assert!(
        overflow
            .segments
            .iter()
            .flatten()
            .all(|p| p.x.is_finite() && p.y.is_finite())
    );
}

#[test]
fn opposite_finite_extrema_clip_across_normal_and_tiny_viewports() {
    for range in [[0., 1.], [1e-200, 2e-200]] {
        let clipped = clip_plot_line(
            PlotPoint::new(-f64::MAX, -f64::MAX),
            PlotPoint::new(f64::MAX, f64::MAX),
            range,
            range,
        )
        .expect("finite diagonal crosses both viewports");
        assert_eq!(clipped, [PlotPoint::new(0., 0.), PlotPoint::new(1., 1.)]);
    }
}
