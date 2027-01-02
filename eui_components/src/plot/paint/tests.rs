use super::*;

#[test]
fn nearby_point_captions_avoid_handles_and_stay_in_plot() {
    let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::new(160., 120.));
    let points = [
        Vec2::new(82., 60.),
        Vec2::new(99., 62.),
        Vec2::new(159., 119.),
    ];
    let mut taken: Vec<_> = points
        .iter()
        .map(|p| Rect::from_center_size(*p, Vec2::new(19., 19.)))
        .collect();
    for p in points {
        let area = point_caption(bounds, p, Vec2::new(38., 15.), &taken).unwrap();
        assert!(area.min.x >= 0. && area.min.y >= 0. && area.max.x <= 160. && area.max.y <= 120.);
        assert!(taken.iter().all(|r| r.max.x <= area.min.x
            || r.min.x >= area.max.x
            || r.max.y <= area.min.y
            || r.min.y >= area.max.y));
        taken.push(area);
    }
}

#[test]
fn minor_ticks_skip_major_positions() {
    let minor = minor_ticks([-5., 5.], 2.);
    assert!(
        minor
            .iter()
            .all(|v| (v / 2. - (v / 2.).round()).abs() > 1e-9)
    );
    assert!(minor.contains(&-4.4) || minor.iter().any(|v| (v + 4.4).abs() < 1e-9));
    assert!(minor_ticks([0., 1.], 0.).is_empty());
}

#[test]
fn area_fill_only_for_monotonic_function_curves() {
    let f = [
        PlotPoint::new(-1., 1.),
        PlotPoint::new(0., 0.),
        PlotPoint::new(1., 1.),
    ];
    assert!(morph::is_monotonic_x(&f));
    let circle = [
        PlotPoint::new(1., 0.),
        PlotPoint::new(0., 1.),
        PlotPoint::new(-1., 0.),
    ];
    assert!(!morph::is_monotonic_x(&circle));
    assert!(should_emit_area_fill(true, PlotLineStyle::Solid, &[f.to_vec()]));
    assert!(!should_emit_area_fill(true, PlotLineStyle::Dashed, &[f.to_vec()]));
    assert!(!should_emit_area_fill(true, PlotLineStyle::Dotted, &[f.to_vec()]));
    assert!(!should_emit_area_fill(false, PlotLineStyle::Solid, &[f.to_vec()]));
}

#[test]
fn hover_snap_picks_nearest_sample_within_threshold() {
    let color = Color32::from_rgb(1, 2, 3);
    let candidates = [
        (Vec2::new(100., 50.), PlotPoint::new(0., 1.), color),
        (Vec2::new(140., 80.), PlotPoint::new(1., 2.), color),
    ];
    let snapped = snap_point(&candidates, Vec2::new(136., 60.), 28.).unwrap();
    assert_eq!(snapped.1, PlotPoint::new(1., 2.));
    assert!(snap_point(&candidates, Vec2::new(300., 60.), 28.).is_none());
}

#[test]
fn plot_supports_twelve_series_and_wraps_legend_rows() {
    let mut plot = Plot::new();
    plot.layout(Vec2::ZERO, Vec2::new(420., 360.));
    let base_top = plot.plot_rect().min.y;
    for i in 0..12 {
        plot.set_points(
            &format!("s{i}"),
            &format!("Curve Series {i}"),
            Color32::from_rgb(80 + i as u8 * 10, 140, 220),
            vec![vec![PlotPoint::new(-1., 0.), PlotPoint::new(1., 1.)]],
        )
        .expect("up to 12 series accepted");
    }
    assert!(
        plot.set_points("s12", "Overflow", Color32::from_rgb(255, 0, 0), vec![],)
            .is_err()
    );
    assert!(plot.legend_row_count() >= 2);
    assert!(plot.plot_rect().min.y > base_top);
}

#[test]
fn view_spring_converges_and_preserves_velocity_on_retarget() {
    let mut plot = Plot::new();
    plot.layout(Vec2::ZERO, Vec2::new(400., 300.));
    let target = PlotView::new([-4., 4.], [-3., 3.]).unwrap();
    plot.animate_to_view(target, 16.0).unwrap();
    assert!(plot.is_view_animating());
    for _ in 0..15 {
        assert!(plot.step_view_spring(1.0 / 60.0));
    }
    let mid = plot.view();
    assert!(mid.x[0] > -10. && mid.x[0] < -4.);
    plot.animate_reset_view().unwrap();
    for _ in 0..180 {
        if !plot.step_view_spring(1.0 / 60.0) {
            break;
        }
    }
    assert!(!plot.is_view_animating());
    assert!((plot.view().x[0] - (-10.)).abs() < 1e-2);
    assert!((plot.view().y[1] - 6.).abs() < 1e-2);
}

#[test]
fn view_spring_wheel_zoom_remains_stable_at_large_dt() {
    let mut plot = Plot::new();
    plot.layout(Vec2::ZERO, Vec2::new(400., 300.));
    let center = Vec2::new(200., 150.);

    // Simulate wheel delta_y = -240 (zoom in) with omega = 18.0 and dt = 0.05 (24 settle frames).
    let factor_in = (240.0_f64 * 0.002).clamp(-2., 2.).exp();
    plot.animate_zoom_at(factor_in, center, 18.0).unwrap();
    for _ in 0..24 {
        plot.step_view_spring(0.05);
    }
    let v_in = plot.view();
    let span_x_in = v_in.x[1] - v_in.x[0];
    let span_y_in = v_in.y[1] - v_in.y[0];
    assert!(span_x_in.is_finite() && span_x_in > 5.0 && span_x_in < 20.0, "span_x_in={span_x_in}");
    assert!(span_y_in.is_finite() && span_y_in > 3.0 && span_y_in < 12.0, "span_y_in={span_y_in}");

    // Simulate wheel delta_y = +100 (zoom out) with omega = 18.0 and dt = 0.05 (24 settle frames).
    let factor_out = (-100.0_f64 * 0.002).clamp(-2., 2.).exp();
    plot.animate_zoom_at(factor_out, center, 18.0).unwrap();
    for _ in 0..24 {
        plot.step_view_spring(0.05);
    }
    let v_out = plot.view();
    let span_x_out = v_out.x[1] - v_out.x[0];
    assert!(span_x_out > span_x_in && span_x_out < 30.0, "span_x_out={span_x_out}");

    // Repeated extreme zooms must stay clamped within [1e-6, 1e6].
    for _ in 0..40 {
        plot.zoom_at(100.0, center).unwrap();
    }
    assert!(plot.view().x[1] - plot.view().x[0] >= 1e-6 - 1e-12);
    for _ in 0..40 {
        plot.zoom_at(0.01, center).unwrap();
    }
    assert!(plot.view().x[1] - plot.view().x[0] <= 1e6 + 1e-6);
}

#[test]
fn area_fill_does_not_fill_out_of_view_y_clamped_rectangles() {
    let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 500.));
    let view = PlotView::new([-125.0, 65.0], [-15.0, 85.0]).unwrap();
    // Simulate a stale async sample spanning [-40, 65] while y = x^2 + 2 leaves y_max=85 at |x| ~ 9.11.
    let seg: Vec<PlotPoint> = (-400..=650)
        .map(|i| {
            let x = i as f64 * 0.1;
            PlotPoint::new(x, x * x + 2.0)
        })
        .collect();
    let runs = unified_area_fill_runs(&[seg], rect, view);
    assert!(!runs.is_empty(), "visible arc should still emit area fill");
    let to_world_x = |sx: f32| {
        view.x[0] + (sx - rect.min.x) as f64 / rect.width() as f64 * (view.x[1] - view.x[0])
    };
    // 左侧陈旧数据边界 x=-40 位于视口内部且在视口外：其越界延伸没有数据支撑，不得铺成矩形。
    for run in &runs {
        for pt in run {
            let wx = to_world_x(pt.x);
            assert!(
                wx >= -9.5,
                "area fill leaked into unsupported stale-boundary rectangle at world x={wx:.2}"
            );
        }
    }
    // 右侧数据覆盖到视口右边缘：越出上边的曲线下方区域应沿上边贴合填满，不留断崖。
    let max_x = runs
        .iter()
        .flatten()
        .map(|p| p.x)
        .fold(f32::MIN, f32::max);
    assert!(
        (max_x - rect.max.x).abs() < 1.0,
        "supported out-of-view extension must reach the right view edge, got {max_x}"
    );
}

#[test]
fn area_fill_continues_along_view_edges_where_curve_leaves_top_and_bottom() {
    // 回归：f(x)=0.5(x+1)(x-3)，曲线在 x<-4.1 出视口顶部、0<x<2 出视口底部、x>6 出顶部，
    // 填充不得在这些交点处留下垂直断崖，整个视口宽度都应被连续覆盖。
    let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 500.));
    let view = PlotView::new([-5.77, 8.343], [-1.466, 10.63]).unwrap();
    let mut seg: Vec<PlotPoint> = Vec::new();
    let mut x = -8.0_f64;
    while x <= 10.0 {
        // 模拟采样器：视口内密采样，越界区间稀疏。
        let y = 0.5 * (x + 1.0) * (x - 3.0);
        seg.push(PlotPoint::new(x, y));
        x += if y >= view.y[0] && y <= view.y[1] { 0.05 } else { 0.9 };
    }
    let runs = unified_area_fill_runs(&[seg], rect, view);
    let mut intervals: Vec<(f32, f32)> = runs
        .iter()
        .filter_map(|r| Some((r.first()?.x, r.last()?.x)))
        .collect();
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut covered = rect.min.x;
    for (x0, x1) in intervals {
        assert!(
            x0 <= covered + 1.5,
            "vertical cliff: fill gap in screen x [{covered:.1}, {x0:.1}]"
        );
        covered = covered.max(x1);
    }
    assert!(
        covered >= rect.max.x - 1.5,
        "fill must reach the right view edge, covered up to {covered:.1}"
    );
}

#[test]
fn steep_parabola_has_no_vertical_area_fill_gaps_near_top_edge() {
    let mut plot = Plot::new();
    plot.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(840., 700.)));
    let mut failures = 0usize;
    for ymax in [11.5_f64, 12.0, 12.5, 13.0, 13.5, 14.0, 15.0] {
        plot.set_view(PlotView::new([-13.0, 11.0], [-5.0, ymax]).unwrap())
            .unwrap();
        let mut a = 1.5_f64;
        while a <= 3.5 {
            let aa = a;
            plot.set_function("f", "f(x)", Color32::white(), move |x| {
                Sample::valid(aa * x * x - 0.35 * x - 1.5)
            })
            .unwrap();
            plot.advance_sampling();
            let segs = &plot.series[0].render_curve.segments;
            let rect = plot.plot_rect();
            let view = plot.view();
            let to_screen_x = |wx: f64| {
                rect.min.x + ((wx - view.x[0]) / (view.x[1] - view.x[0])) as f32 * rect.width()
            };
            // Verify visible portion (y <= ymax) is filled continuously without gaps.
            let disc = (0.35_f64 * 0.35 + 4.0 * aa * (1.5 + ymax)).sqrt();
            let vis_left = to_screen_x((0.35 - disc) / (2.0 * aa)).max(rect.min.x);
            let vis_right = to_screen_x((0.35 + disc) / (2.0 * aa)).min(rect.max.x);
            let mut intervals: Vec<(f32, f32)> = unified_area_fill_runs(segs, rect, view)
                .into_iter()
                .filter_map(|run| Some((run.first()?.x, run.last()?.x)))
                .collect();
            intervals.sort_by(|x, y| x.0.total_cmp(&y.0));
            let mut cur_max = vis_left;
            for (x0, x1) in intervals {
                if x0 > cur_max + 1.5 {
                    eprintln!("GAP at ymax={ymax:.1} a={aa:.2}: screen_x [{cur_max:.1}, {x0:.1}]");
                    failures += 1;
                }
                cur_max = cur_max.max(x1);
            }
            if cur_max + 1.5 < vis_right {
                eprintln!("TAIL GAP at ymax={ymax:.1} a={aa:.2}: screen_x [{cur_max:.1}, {vis_right:.1}]");
                failures += 1;
            }
            a += 0.05;
        }
    }
    assert_eq!(failures, 0, "found {failures} unfilled vertical gaps");
}

#[test]
fn reciprocal_asymptote_still_breaks_unified_area_fill() {
    let mut plot = Plot::new();
    plot.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(840., 700.)));
    plot.set_view(PlotView::new([-6.0, 8.0], [-5.0, 5.0]).unwrap())
        .unwrap();
    plot.set_function("h", "h(x)", Color32::white(), |x| {
        if (x - 1.0).abs() < 1e-6 {
            Sample::gap()
        } else {
            Sample::from_finite(1.0 / (x - 1.0))
        }
    })
    .unwrap();
    plot.advance_sampling();
    let runs = unified_area_fill_runs(
        &plot.series[0].render_curve.segments,
        plot.plot_rect(),
        plot.view(),
    );
    assert!(
        runs.len() >= 2,
        "asymptote at x=1 must split fill runs, got {}",
        runs.len()
    );
}

#[test]
fn rapid_function_replacement_keeps_display_curve_smooth_and_monotone() {
    let mut plot = Plot::new();
    plot.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(840., 700.)));
    plot.set_view(PlotView::new([-8.574, 7.822], [-7.42, 6.634]).unwrap())
        .unwrap();
    // Simulate rapid dragging of slider `a` from 0.5 up to 2.1 in step=0.05 increments
    let mut a = 0.5_f64;
    let mut max_spikes = 0usize;
    while a <= 2.101 {
        let aa = a;
        plot.set_function("f", "f(x)", Color32::white(), move |x| {
            Sample::valid(aa * x * x - 2.7 * x - 5.0)
        })
        .unwrap();
        plot.advance_sampling();
        let _ = plot.series[0].morph.as_mut().map(|m| m.step(1. / 60.));
        let y_span = plot.view().y[1] - plot.view().y[0];
        let display = plot.series[0].display_curve(y_span);
        let mut spikes = 0usize;
        // Only check strictly to the right of the parabola's vertex x_v = 2.7 / (2*a),
        // AND check for any alternating sawtooth reversal anywhere in the curve.
        let vertex_x = 2.7 / (2.0 * aa);
        for seg in &display.segments {
            for w in seg.windows(2) {
                if w[0].x > vertex_x + 0.1
                    && w[1].x <= 3.5
                    && w[0].y.abs() <= 8.0
                    && w[1].y.abs() <= 8.0
                    && w[1].y < w[0].y - 0.01
                {
                    eprintln!("BACKWARD DY at a={aa:.2}: {:?} -> {:?}", w[0], w[1]);
                    spikes += 1;
                }
            }
            for w in seg.windows(3) {
                if w[0].x >= -2.0 && w[2].x <= 4.0 && w[1].y.abs() <= 8.0 {
                    let d0 = w[1].y - w[0].y;
                    let d1 = w[2].y - w[1].y;
                    // A parabola can only change slope sign ONCE (at its vertex),
                    // so two sharp opposing slopes (> 0.05) prove a sawtooth artifact.
                    if d0 * d1 < 0.0 && d0.abs() > 0.05 && d1.abs() > 0.05 {
                        eprintln!(
                            "SAWTOOTH at a={aa:.2}: {:?} -> {:?} -> {:?}",
                            w[0], w[1], w[2]
                        );
                        spikes += 1;
                    }
                }
            }
        }
        max_spikes = max_spikes.max(spikes);
        a += 0.1;
    }
    assert_eq!(max_spikes, 0, "found up to {max_spikes} sawtooth drops!");
}

#[test]
fn overlay_buttons_hidden_on_tiny_canvas_and_available_on_normal_canvas() {
    let mut plot = Plot::new();
    plot.layout(Vec2::ZERO, Vec2::new(120., 90.));
    assert!(plot.overlay_button_rects().is_none());
    plot.layout(Vec2::ZERO, Vec2::new(480., 320.));
    let btns = plot
        .overlay_button_rects()
        .expect("overlay buttons visible");
    assert_eq!(btns.len(), 3);
    assert!(btns[0].max.y < btns[1].min.y && btns[1].max.y < btns[2].min.y);
}

#[test]
fn external_sampled_curve_pan_does_not_trigger_curve_morph_or_drop_overscanned_fill() {
    let mut plot = Plot::controlled();
    plot.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 500.)));
    let initial_view = PlotView::new([-16.0, 16.0], [-34.0, 2.0]).unwrap();
    plot.set_view(initial_view).unwrap();
    // 模拟带左右 50% 过采样的外部 Blueprint 抛物线 y = -0.5x^2 - 2x - 3（在 x≈6.4 处离开下边界）。
    let make_curve = |x0: f64, x1: f64| {
        let steps = 200;
        let pts: Vec<PlotPoint> = (0..=steps)
            .map(|i| {
                let x = x0 + (x1 - x0) * (i as f64 / steps as f64);
                PlotPoint::new(x, -0.5 * x * x - 2.0 * x - 3.0)
            })
            .collect();
        Arc::new(SampledCurve {
            segments: vec![pts],
            ..Default::default()
        })
    };
    plot.set_sampled_curve("f", "f(x)", Color32::white(), make_curve(-32.0, 32.0))
        .unwrap();
    assert!(!plot.is_curve_animating());

    // 向右平移视口 4 个单位（仍在过采样范围内）：面积填充在重采完成前必须保持全宽覆盖无断崖。
    let panned_view = PlotView::new([-12.0, 20.0], [-34.0, 2.0]).unwrap();
    plot.set_view(panned_view).unwrap();
    let runs_before = unified_area_fill_runs(
        &plot.series[0].display_curve(36.0).segments,
        plot.plot_rect(),
        plot.view(),
    );
    let max_x = runs_before
        .iter()
        .flatten()
        .map(|p| p.x)
        .fold(f32::MIN, f32::max);
    assert!(
        (max_x - plot.plot_rect().max.x).abs() < 1.5,
        "overscanned fill must stay flush with right edge during pan, got {max_x}"
    );

    // 外部重采新快照到达后，因视口修订号已变化，不应触发 CurveMorph 弹簧动画。
    plot.set_sampled_curve("f", "f(x)", Color32::white(), make_curve(-28.0, 36.0))
        .unwrap();
    assert!(
        !plot.is_curve_animating(),
        "view pan resample must not trigger CurveMorph back to stale curve"
    );
}
