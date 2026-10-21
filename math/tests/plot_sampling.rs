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
            job.submit(Sample::valid((x * 123.4567).sin())).unwrap();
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

fn assert_visible_curve(curve: &SampledCurve, x: [f64; 2], y: [f64; 2]) {
    assert!(
        curve.segments.iter().any(|s| s
            .windows(2)
            .any(|p| clip_plot_line(p[0], p[1], x, y).is_some())),
        "bounded sampler lost every visible interval: {curve:?}"
    );
}
#[test]
fn interaction_budget_preserves_visible_parabola_under_wide_pan_and_narrow_vertex() {
    for (a, h, k) in [(1., 0., 0.), (1000., 1., -1.)] {
        let config = SamplingConfig {
            x: [-40., 40.],
            y: [-8., 8.],
            pixels: [1100., 650.],
            max_evaluations: 128,
            tolerance: 0.3,
            ..Default::default()
        };
        let curve = sample(config, |x| Sample::valid(a * (x - h) * (x - h) + k));
        assert!(curve.evaluations <= 128);
        assert_visible_curve(&curve, config.x, config.y);
        let points: Vec<_> = curve
            .segments
            .iter()
            .flatten()
            .filter(|p| p.y >= -8. && p.y <= 8.)
            .collect();
        assert!(
            points.iter().any(|p| p.x < h) && points.iter().any(|p| p.x > h),
            "both visible vertex branches must survive: a={a} h={h}, {curve:?}"
        );
    }
}
#[test]
fn high_curvature_visible_chords_have_subpixel_normal_error_with_interaction_budget() {
    let config = SamplingConfig {
        x: [-3., 3.],
        y: [-2., 10.],
        pixels: [1100., 650.],
        max_evaluations: 128,
        tolerance: 0.3,
        ..Default::default()
    };
    let curve = sample(config, |x| Sample::valid(x.exp()));
    assert_visible_curve(&curve, config.x, config.y);
    let project = |p: PlotPoint| {
        (
            (p.x - config.x[0]) / (config.x[1] - config.x[0]) * config.pixels[0],
            (p.y - config.y[0]) / (config.y[1] - config.y[0]) * config.pixels[1],
        )
    };
    let mut checked = 0;
    for pair in curve.segments.iter().flat_map(|s| s.windows(2)) {
        if clip_plot_line(pair[0], pair[1], config.x, config.y).is_none() {
            continue;
        }
        let (ax, ay) = project(pair[0]);
        let (bx, by) = project(pair[1]);
        for t in [0.25, 0.5, 0.75] {
            let x = pair[0].x * (1. - t) + pair[1].x * t;
            let (px, py) = project(PlotPoint::new(x, x.exp()));
            let normal =
                ((bx - ax) * (ay - py) - (ax - px) * (by - ay)).abs() / ((bx - ax).hypot(by - ay));
            assert!(
                normal <= 0.6,
                "visible chord error {normal}px exceeds subpixel target at x={x}"
            );
            checked += 1;
        }
    }
    assert!(
        checked > 12,
        "quality check must cover actual visible chords"
    );
}

#[test]
fn exact_steep_affine_crossing_is_not_mistaken_for_a_discontinuity() {
    let config = SamplingConfig {
        x: [-40., 40.],
        y: [-8., 8.],
        pixels: [1100., 650.],
        max_evaluations: 128,
        tolerance: 0.3,
        ..Default::default()
    };
    let curve = sample(config, |x| Sample::valid(1e8 * x + 1.));
    assert_visible_curve(&curve, config.x, config.y);
    assert!(
        !curve.limited,
        "exact affine geometry requires no discontinuity subdivision"
    );
    let clipped: Vec<_> = curve
        .segments
        .iter()
        .flat_map(|s| s.windows(2))
        .filter_map(|p| clip_plot_line(p[0], p[1], config.x, config.y))
        .collect();
    assert!(
        clipped.first().is_some_and(|p| p[0].y <= 1e-9)
            && clipped.last().is_some_and(|p| p[1].y >= 1. - 1e-9),
        "steep affine must cross the whole visible height: {clipped:?}"
    );
    assert!(curve.evaluations <= 128);
}

#[test]
fn offscreen_step_retains_finite_fit_points_without_a_bridge_when_reprojected() {
    let config = SamplingConfig {
        x: [-4., 4.],
        y: [-8., 8.],
        pixels: [1000., 650.],
        max_evaluations: 128,
        tolerance: 0.3,
        ..Default::default()
    };
    let curve = sample(config, |x| {
        Sample::valid(if x < 0.013 { 100. } else { 200. })
    });
    let points: Vec<_> = curve.segments.iter().flatten().collect();
    assert!(points.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
    assert!(
        points.iter().any(|p| p.y == 100.) && points.iter().any(|p| p.y == 200.),
        "fit needs finite samples from both plateaus"
    );
    for segment in &curve.segments {
        assert!(
            !(segment.iter().any(|p| p.y == 100.) && segment.iter().any(|p| p.y == 200.)),
            "offscreen discontinuity must not become a retained bridge: {segment:?}"
        );
        for pair in segment.windows(2) {
            if clip_plot_line(pair[0], pair[1], config.x, [90., 210.]).is_some() {
                assert_eq!(
                    pair[0].y, pair[1].y,
                    "reprojecting retained samples must not create a step bridge"
                );
            }
        }
    }
}
