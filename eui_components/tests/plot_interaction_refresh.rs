use eui::WidgetSurface;
use eui_components::{Plot, PlotStatus, PlotView};
use math::plot::Sample;
use math::{Color32, Rect, Vec2};
#[test]
fn repeated_navigation_retains_last_complete_curve_until_atomic_replacement() {
    let mut p = Plot::new();
    p.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(1000., 700.)));
    p.set_function("f", "quadratic", Color32::white(), |x| Sample::valid(x * x))
        .unwrap();
    for _ in 0..1000 {
        p.advance_sampling();
        if p.series_status("f") == Some(&PlotStatus::Ready) {
            break;
        }
    }
    let previous = p.sampled_curve("f").unwrap().segments.clone();
    assert!(!previous.is_empty());
    p.set_evaluation_slice(1).unwrap();
    for offset in [1., 2., 3., 4.] {
        p.set_view(PlotView::new([-6. + offset, 6. + offset], [-8., 8.]).unwrap())
            .unwrap();
        assert_eq!(
            p.sampled_curve("f").unwrap().segments,
            previous,
            "navigation must retain last complete curve"
        );
        assert_eq!(p.series_status("f"), Some(&PlotStatus::Sampling));
        p.advance_sampling();
        assert_eq!(
            p.sampled_curve("f").unwrap().segments,
            previous,
            "partial sampling must not replace retained geometry"
        );
    }
    for _ in 0..20000 {
        p.advance_sampling();
        if matches!(
            p.series_status("f"),
            Some(PlotStatus::Ready | PlotStatus::Limited)
        ) {
            break;
        }
    }
    let final_curve = p.sampled_curve("f").unwrap();
    assert!(!final_curve.segments.is_empty());
    assert_ne!(final_curve.segments, previous);
    for point in final_curve.segments.iter().flatten() {
        assert!(point.x >= -2. && point.x <= 10.);
        assert!((point.y - point.x * point.x).abs() < 1e-9);
    }
}

#[test]
fn tick_placement_defaults_validates_and_changes_paint_without_resampling() {
    use eui_components::PlotTickPlacement;
    use std::{cell::Cell, collections::BTreeMap, rc::Rc};
    let mut p = Plot::new();
    assert_eq!(p.tick_placement(), PlotTickPlacement::Frame);
    p.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(900., 600.)));
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    p.set_function("f", "f", Color32::white(), move |x| {
        count.set(count.get() + 1);
        Sample::valid(x.sin())
    })
    .unwrap();
    for _ in 0..1000 {
        p.advance_sampling();
        if p.series_status("f") == Some(&PlotStatus::Ready) {
            break;
        }
    }
    let before = calls.get();
    let curve = p.sampled_curve("f").unwrap().segments.clone();
    let view = p.view();
    for placement in [PlotTickPlacement::Axes, PlotTickPlacement::Frame] {
        p.set_tick_placement(placement);
        assert_eq!(p.tick_placement(), placement);
        assert_eq!(p.advance_sampling(), 0);
        assert_eq!(calls.get(), before);
        assert_eq!(p.sampled_curve("f").unwrap().segments, curve);
        assert_eq!(p.view(), view);
    }
    let mut factories = eui::WidgetFactoryRegistry::new();
    eui_components::register_declarative_factories(&mut factories).unwrap();
    for (attribute, expected) in [
        ("", PlotTickPlacement::Frame),
        (" tick-placement=\"frame\"", PlotTickPlacement::Frame),
        (" tick-placement=\"axes\"", PlotTickPlacement::Axes),
    ] {
        let xml = format!("<Plot id=\"p\"{attribute}/>");
        let ui = eui::DeclarativeUi::new_with_theme(
            &xml,
            "",
            &factories,
            BTreeMap::new(),
            eui::Theme::default(),
            eui::FontAtlas::default(),
        )
        .unwrap();
        let id = ui.output().id("p").unwrap();
        ui.runtime()
            .scene()
            .with_widget(id, |w| {
                assert_eq!(
                    w.as_any().downcast_ref::<Plot>().unwrap().tick_placement(),
                    expected
                )
            })
            .unwrap();
    }
    assert!(
        eui::DeclarativeUi::new_with_theme(
            "<Plot tick-placement=\"axis\"/>",
            "",
            &factories,
            BTreeMap::new(),
            eui::Theme::default(),
            eui::FontAtlas::default()
        )
        .is_err()
    );
}

#[test]
fn navigating_outside_explicit_domain_clears_retained_geometry_as_a_ready_empty_result() {
    let mut p = Plot::new();
    p.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(900., 600.)));
    p.set_function("f", "domain", Color32::white(), |x| Sample::valid(x * x))
        .unwrap();
    p.set_domain("f", Some([-1., 1.])).unwrap();
    for _ in 0..1000 {
        p.advance_sampling();
        if p.series_status("f") == Some(&PlotStatus::Ready) {
            break;
        }
    }
    assert!(!p.sampled_curve("f").unwrap().segments.is_empty());
    p.set_view(PlotView::new([4., 6.], [-8., 8.]).unwrap())
        .unwrap();
    assert_eq!(p.series_status("f"), Some(&PlotStatus::Ready));
    assert!(
        p.sampled_curve("f").unwrap().segments.is_empty(),
        "empty intersection must clear the previous complete domain geometry"
    );
    assert_eq!(p.advance_sampling(), 0);
}
