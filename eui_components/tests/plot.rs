use eui::{WidgetExt, WidgetSurface};
use eui::{FontAtlas, FontManager, Renderer, Widget};
use eui_components::{Plot, PlotAspect, PlotAxes, PlotStatus, PlotView};
use math::plot::{PlotPoint, Sample};
use math::{Color32, Rect, Vec2};
use std::{cell::Cell, rc::Rc};
fn plot() -> Plot {
    let mut p = Plot::new();
    p.arrange_in_slot(Rect::from_min_max(
        Vec2::new(20., 30.),
        Vec2::new(820., 530.),
    ));
    p
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-5, "{a} vs {b}");
}
#[test]
fn transforms_zoom_anchor_axis_locks_and_invalid_views_preserve_contract() {
    let mut p = plot();
    let original = p.view();
    let world = PlotPoint::new(1.5, -2.);
    let screen = p.world_to_screen(world).unwrap();
    let back = p.screen_to_world(screen).unwrap();
    near(world.x, back.x);
    near(world.y, back.y);
    p.zoom_at(2., screen).unwrap();
    let anchored = p.screen_to_world(screen).unwrap();
    near(anchored.x, world.x);
    near(anchored.y, world.y);
    p.set_navigation(PlotAxes::X, PlotAxes::Y).unwrap();
    let before = p.view();
    p.pan_pixels(Vec2::new(20., 40.)).unwrap();
    assert_eq!(p.view().y, before.y);
    assert_ne!(p.view().x, before.x);
    let before = p.view();
    assert!(
        p.set_view(PlotView {
            x: [f64::NAN, 1.],
            y: [-1., 1.]
        })
        .is_err()
    );
    assert_eq!(p.view(), before);
    p.reset_view().unwrap();
    assert_eq!(p.view(), original);
}
#[test]
fn controlled_navigation_requires_host_acceptance_and_equal_units_rejects_exact_conflict() {
    let mut p = Plot::controlled();
    p.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 500.)));
    let initial = p.view();
    p.pan_pixels(Vec2::new(40., 20.)).unwrap();
    assert_eq!(p.view(), initial);
    let requested = p.take_view_request().unwrap();
    assert_ne!(requested, initial);
    p.set_view(requested).unwrap();
    assert_eq!(p.view(), requested);
    p.set_aspect(PlotAspect::EqualUnits).unwrap();
    let before = p.view();
    assert!(
        p.set_view(PlotView {
            x: [-1., 1.],
            y: [-1., 1.]
        })
        .is_err()
    );
    assert_eq!(p.view(), before);
    assert!(p.set_navigation(PlotAxes::Both, PlotAxes::X).is_err());
}
#[test]
fn only_sampling_updates_evaluate_functions_and_idle_or_hidden_series_stop() {
    let mut p = plot();
    let calls = Rc::new(Cell::new(0));
    let counted = calls.clone();
    p.set_evaluation_slice(13).unwrap();
    p.set_function("sin", "sin", Color32::from_rgb(255, 255, 255), move |x| {
        counted.set(counted.get() + 1);
        Sample::valid(x.sin())
    })
    .unwrap();
    let mut atlas = FontAtlas::with_manager(FontManager::new());
    let mut renderer = Renderer::new(&mut atlas, None);
    p.render(&mut renderer);
    p.preferred_size();
    assert_eq!(calls.get(), 0);
    assert!(p.needs_frame());
    assert!(p.advance_sampling() <= 13);
    assert!(calls.get() > 0);
    for _ in 0..1000 {
        if !p.needs_frame() {
            break;
        }
        assert!(p.advance_sampling() <= 13);
    }
    assert!(!p.needs_frame());
    assert_eq!(p.series_status("sin"), Some(&PlotStatus::Ready));
    let before = calls.get();
    assert_eq!(p.advance_sampling(), 0);
    assert_eq!(calls.get(), before);
    let mut style = p.style().clone();
    style.curve_width = 3.;
    p.set_style(style).unwrap();
    assert_eq!(p.advance_sampling(), 0);
    p.set_view(PlotView {
        x: [-2., 2.],
        y: [-2., 2.],
    })
    .unwrap();
    p.set_series_visible("sin", false).unwrap();
    assert!(!p.needs_frame());
    assert_eq!(p.advance_sampling(), 0);
    assert_eq!(calls.get(), before);
}
#[test]
fn point_limits_and_invalid_replacements_leave_previous_curve_intact() {
    let mut p = plot();
    let points = vec![vec![PlotPoint::new(-1., 2.), PlotPoint::new(1., 3.)]];
    p.set_points(
        "p",
        "points",
        Color32::from_rgb(255, 255, 255),
        points.clone(),
    )
    .unwrap();
    assert!(
        p.set_points(
            "p",
            "bad",
            Color32::from_rgb(255, 255, 255),
            vec![vec![PlotPoint::new(f64::NAN, 0.)]]
        )
        .is_err()
    );
    assert_eq!(p.sampled_curve("p").unwrap().segments, points);
    assert!(
        p.set_points(
            "p",
            "huge",
            Color32::from_rgb(255, 255, 255),
            vec![vec![PlotPoint::new(0., 0.); 16385]]
        )
        .is_err()
    );
    assert_eq!(p.sampled_curve("p").unwrap().segments, points);
    let bounds = p.bounds();
    p.fit_data().unwrap();
    assert_eq!(p.bounds(), bounds);
    assert!(p.view().x[0] < -1. && p.view().x[1] > 1.);
}

#[test]
fn replacing_an_inflight_source_publishes_only_the_latest_snapshot() {
    let mut p = plot();
    let old_calls = Rc::new(Cell::new(0));
    let counted = old_calls.clone();
    p.set_evaluation_slice(2).unwrap();
    p.set_function("live", "old", Color32::from_rgb(255, 255, 255), move |_| {
        counted.set(counted.get() + 1);
        Sample::valid(-7.)
    })
    .unwrap();
    p.advance_sampling();
    assert_eq!(old_calls.get(), 2);
    p.set_function("live", "latest", Color32::from_rgb(255, 255, 255), |x| {
        Sample::valid(x + 100.)
    })
    .unwrap();
    assert!(
        p.sampled_curve("live").unwrap().segments.is_empty(),
        "old curve must not masquerade as the new source"
    );
    for _ in 0..3000 {
        if !p.needs_frame() {
            break;
        }
        p.advance_sampling();
    }
    assert!(!p.needs_frame());
    assert_eq!(old_calls.get(), 2);
    let curve = p.sampled_curve("live").unwrap();
    assert!(!curve.segments.is_empty());
    assert!(
        curve
            .segments
            .iter()
            .flatten()
            .all(|p| (p.y - p.x - 100.).abs() < 1e-10)
    );
}

#[test]
fn home_keeps_equal_units_while_exact_range_still_rejects_conflicts() {
    let mut p = plot();
    p.set_initial_view(PlotView::new([-2., 2.], [-1., 1.]).unwrap())
        .unwrap();
    p.set_aspect(PlotAspect::EqualUnits).unwrap();
    p.zoom_at(2., p.plot_rect().min).unwrap();
    let id = p.id();
    let mut scene = eui::UiScene::new(p);
    scene.set_root_slot_layout(true);
    let size = Vec2::new(800., 500.);
    scene.update(size, Default::default());
    scene.request_focus(id);
    scene.update(size, Default::default());
    scene.update_with_event(
        size,
        Default::default(),
        eui::UiEventKind::Key(eui::UiKeyEvent {
            key: eui::UiKey::Home,
            repeat_count: 0,
            modifiers: Default::default(),
        }),
    );
    scene
        .with_widget_mut_preserving_structure(id, |w| {
            let p = w.as_any_mut().downcast_mut::<Plot>().unwrap();
            let v = p.view();
            let r = p.plot_rect();
            near(
                (v.x[1] - v.x[0]) / r.width() as f64,
                (v.y[1] - v.y[0]) / r.height() as f64,
            );
            near(v.x[0] + v.x[1], 0.);
            near(v.y[0] + v.y[1], 0.);
            assert!(
                p.set_view(PlotView::new([-1., 1.], [-1., 1.]).unwrap())
                    .is_err()
            );
            assert_eq!(p.view(), v);
        })
        .unwrap();
}
#[test]
fn static_curve_domain_rejection_does_not_discard_its_points() {
    let mut p = plot();
    let points = vec![vec![PlotPoint::new(-1., 2.), PlotPoint::new(1., 3.)]];
    p.set_points("p", "points", Color32::white(), points.clone())
        .unwrap();
    assert!(p.set_domain("p", Some([0., 1.])).is_err());
    assert_eq!(p.sampled_curve("p").unwrap().segments, points);
    assert_eq!(p.series_status("p"), Some(&PlotStatus::Ready));
}
#[test]
fn same_key_function_replacement_preserves_visibility_and_domain() {
    let mut p = plot();
    p.set_function("f", "first", Color32::white(), |x| Sample::valid(x))
        .unwrap();
    p.set_domain("f", Some([1., 2.])).unwrap();
    p.set_series_visible("f", false).unwrap();
    let calls = Rc::new(Cell::new(0));
    let counted = calls.clone();
    p.set_function("f", "replacement", Color32::white(), move |x| {
        counted.set(counted.get() + 1);
        Sample::valid(x * x)
    })
    .unwrap();
    assert!(!p.needs_frame());
    assert_eq!(p.advance_sampling(), 0);
    assert_eq!(calls.get(), 0);
    p.set_series_visible("f", true).unwrap();
    for _ in 0..100 {
        if !p.needs_frame() {
            break;
        }
        p.advance_sampling();
    }
    assert!(!p.needs_frame());
    let points = &p.sampled_curve("f").unwrap().segments;
    assert!(!points.is_empty());
    assert!(points.iter().flatten().all(|p| (1. ..=2.).contains(&p.x)));
}

#[test]
fn controlled_equal_units_resize_waits_for_acceptance_and_notifies_once() {
    let mut p = Plot::controlled();
    p.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 500.)));
    p.set_aspect(PlotAspect::EqualUnits).unwrap();
    let old = p.view();
    let revision = p.view_revision();
    let original_rect = p.plot_rect();
    p.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(1600., 500.)));
    assert_eq!(p.view(), old);
    assert_eq!(p.view_revision(), revision);
    p.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(2400., 500.)));
    assert_eq!(p.view(), old);
    assert_eq!(p.view_revision(), revision);
    assert!(p.needs_frame());
    let id = p.id();
    let mut scene = eui::UiScene::new(p);
    scene.set_root_slot_layout(true);
    let frame = scene.update(
        Vec2::new(2400., 500.),
        eui::UiInput {
            delta_seconds: 1. / 60.,
            ..Default::default()
        },
    );
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.kind == eui::UiActionKind::ViewChanged)
            .count(),
        1
    );
    assert!(
        scene
            .update(
                Vec2::new(2400., 500.),
                eui::UiInput {
                    delta_seconds: 1. / 60.,
                    ..Default::default()
                },
            )
            .actions
            .is_empty()
    );
    scene
        .with_widget_mut_preserving_structure(id, |w| {
            let p = w.as_any_mut().downcast_mut::<Plot>().unwrap();
            let requested = p.take_view_request().unwrap();
            assert!(p.take_view_request().is_none());
            assert_eq!(p.view(), old);
            assert_eq!(p.view_revision(), revision);
            assert_ne!(requested, old);
            near(
                (requested.x[1] - requested.x[0]) / p.plot_rect().width() as f64,
                (old.x[1] - old.x[0]) / original_rect.width() as f64,
            );
            near(
                (requested.y[1] - requested.y[0]) / p.plot_rect().height() as f64,
                (old.y[1] - old.y[0]) / original_rect.height() as f64,
            );
            p.set_view(requested).unwrap();
            assert_eq!(p.view(), requested);
            assert!(p.view_revision() > revision);
            assert!(!p.needs_frame());
        })
        .unwrap();
}
