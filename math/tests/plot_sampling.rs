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

fn sampled_in_waves(config: SamplingConfig, f: impl Fn(f64) -> Sample) -> SampledCurve {
    let limit = config.max_evaluations;
    let mut job = FunctionSampler::new(config).unwrap();
    loop {
        let xs = job.next_batch(64);
        if xs.is_empty() {
            break;
        }
        assert_eq!(job.next_batch(64), xs);
        assert!(xs.len() <= 64);
        assert!(xs.len() <= limit - job.evaluations());
        for x in xs {
            job.submit(f(x)).unwrap();
        }
    }
    job.finish().unwrap()
}
#[test]
fn batched_sampling_prepares_real_smooth_curves_and_keeps_unsampled_poles_separate() {
    for f in [f64::sin as fn(f64) -> f64, f64::exp] {
        let curve = sampled_in_waves(
            SamplingConfig {
                x: [-2., 2.],
                ..Default::default()
            },
            |x| Sample::from_finite(f(x)),
        );
        assert!(!curve.segments.is_empty());
        assert!(!curve.limited);
        assert_eq!(curve.segments.first().unwrap().first().unwrap().x, -2.);
        assert_eq!(curve.segments.last().unwrap().last().unwrap().x, 2.);
        assert!(
            curve
                .segments
                .iter()
                .flatten()
                .all(|p| (p.y - f(p.x)).abs() < 1e-12)
        );
    }
    let pole = 0.013;
    let curve = sampled_in_waves(
        SamplingConfig {
            x: [-1., 1.],
            y: [-5., 5.],
            ..Default::default()
        },
        |x| Sample::from_finite(1. / (x - pole)),
    );
    assert!(curve.segments.iter().flatten().any(|p| p.x < pole));
    assert!(curve.segments.iter().flatten().any(|p| p.x > pole));
    assert!(
        curve
            .segments
            .iter()
            .all(|s| s.windows(2).all(|p| !(p[0].x < pole && p[1].x > pole)))
    );
    let step = sampled_in_waves(
        SamplingConfig {
            x: [-1., 1.],
            ..Default::default()
        },
        |x| Sample::valid(if x < 0.013 { 0. } else { 1. }),
    );
    assert!(
        step.segments
            .iter()
            .all(|s| s.windows(2).all(|p| p[0].y == p[1].y))
    );
}
#[test]
fn unsubmitted_waves_are_idempotent_zero_requests_do_not_consume_and_next_x_stays_compatible() {
    let mut job = FunctionSampler::new(Default::default()).unwrap();
    assert!(job.next_batch(0).is_empty());
    assert_eq!(job.evaluations(), 0);
    let wave = job.next_batch(8);
    assert_eq!(wave.len(), 8);
    assert_eq!(job.next_batch(8), wave);
    assert_eq!(job.next_x(), Some(wave[0]));
    assert!(job.next_batch(0).is_empty());
    assert_eq!(job.next_batch(8), wave);
    for x in &wave[..4] {
        job.submit(Sample::valid(x.sin())).unwrap();
    }
    assert_eq!(job.next_batch(8), wave[4..]);
    assert_eq!(job.evaluations(), 4);
    for x in &wave[4..] {
        job.submit(Sample::valid(x.sin())).unwrap();
    }
    loop {
        let xs = job.next_batch(64);
        if xs.is_empty() {
            break;
        }
        for x in xs {
            job.submit(Sample::valid(x.sin())).unwrap();
        }
    }
    assert!(!job.finish().unwrap().segments.is_empty());
}
#[test]
fn waves_obey_256_and_remaining_evaluation_budget_without_forging_completion() {
    let mut job = FunctionSampler::new(SamplingConfig {
        x: [-100., 100.],
        y: [-1., 1.],
        pixels: [100000., 4096.],
        max_evaluations: 1024,
        ..Default::default()
    })
    .unwrap();
    let mut saw_full_wave = false;
    loop {
        let before = job.evaluations();
        let xs = job.next_batch(usize::MAX);
        if xs.is_empty() {
            break;
        }
        assert!(xs.len() <= 256);
        assert!(xs.len() <= 1024 - before);
        saw_full_wave |= xs.len() == 256;
        for x in xs {
            job.submit(Sample::valid(x * x)).unwrap();
        }
    }
    let curve = job.finish().unwrap();
    assert!(saw_full_wave);
    assert_eq!(curve.evaluations, 1024);
    assert!(curve.limited);
    let tiny = sampled_in_waves(
        SamplingConfig {
            max_evaluations: 16,
            ..Default::default()
        },
        |x| Sample::valid((x * 10000.).sin()),
    );
    assert!(tiny.limited);
    assert_eq!(tiny.evaluations, 16);
}
