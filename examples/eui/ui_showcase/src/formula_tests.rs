use super::*;
use eui::{MathFormula, MathFormulaStatus, MathStyle, Renderer, Widget};

const CASES: [&str; 10] = [
    "general",
    "vertex",
    "factored",
    "axis",
    "vertex-point",
    "discriminant",
    "roots",
    "complete-square",
    "cases",
    "nested",
];
fn render(showcase: &mut UiShowcase) {
    showcase.declarative.apply_bindings();
    showcase.declarative.runtime_mut().render(INITIAL_SIZE);
}
fn status(showcase: &UiShowcase) -> MathFormulaStatus {
    let id = showcase
        .declarative
        .output()
        .id("formula-live-preview")
        .unwrap();
    showcase
        .declarative
        .runtime()
        .scene()
        .with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<MathFormula>()
                .unwrap()
                .status()
        })
        .unwrap()
}
#[test]
fn formula_gallery_prepares_all_ten_cases_and_emits_real_formula_geometry() {
    let mut showcase = UiShowcase::build();
    assert!(showcase.execute("nav-formulas"));
    render(&mut showcase);
    let source_input = showcase
        .declarative
        .output()
        .id("formula-source-input")
        .unwrap();
    let source_bounds = showcase
        .declarative
        .runtime()
        .scene()
        .with_widget(source_input, Widget::bounds)
        .unwrap();
    assert!(
        source_bounds.width() > 200.0 && source_bounds.height() >= 76.0,
        "formula source input must have visible editable area: {source_bounds:?}"
    );
    let mut atlas = eui::FontAtlas::with_manager(eui::FontManager::new());
    for case in CASES {
        let name = format!("formula-case-{case}");
        let id = showcase.declarative.output().id(&name).unwrap();
        showcase
            .declarative
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                let formula = widget.as_any().downcast_ref::<MathFormula>().unwrap();
                assert_eq!(
                    formula.status(),
                    MathFormulaStatus::Ready,
                    "{name}: {:?}",
                    formula.diagnostic()
                );
                let (size, baseline) = formula.formula_metrics().unwrap();
                assert!(
                    size.x > 0.0 && size.y > 0.0 && baseline >= 0.0 && baseline <= size.y,
                    "{name}: {size:?}"
                );
                let mut renderer = Renderer::new(&mut atlas, None);
                formula.render(&mut renderer);
                let mesh = renderer.into_mesh();
                assert!(!mesh.glyphs.is_empty(), "{name}");
                if matches!(case, "axis" | "vertex-point" | "roots" | "nested") {
                    assert!(
                        !mesh.vertices.is_empty(),
                        "{name} must contain fraction/root rules"
                    );
                }
            })
            .unwrap();
    }
}
#[test]
fn formula_gallery_error_recovery_sizes_styles_and_theme_keep_live_preview() {
    let mut showcase = UiShowcase::build();
    showcase.execute("nav-formulas");
    render(&mut showcase);
    assert_eq!(status(&showcase), MathFormulaStatus::Ready);
    showcase.execute("formula-error");
    render(&mut showcase);
    assert_eq!(status(&showcase), MathFormulaStatus::Error);
    showcase.execute("formula-recover");
    render(&mut showcase);
    assert_eq!(status(&showcase), MathFormulaStatus::Ready);
    for (command, size) in [
        ("formula-small", 14.0),
        ("formula-medium", 24.0),
        ("formula-large", 40.0),
    ] {
        showcase.execute(command);
        render(&mut showcase);
        let id = showcase
            .declarative
            .output()
            .id("formula-live-preview")
            .unwrap();
        showcase
            .declarative
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                let formula = widget.as_any().downcast_ref::<MathFormula>().unwrap();
                assert_eq!(formula.style().font_size, size);
                assert_eq!(formula.status(), MathFormulaStatus::Ready);
            })
            .unwrap();
    }
    showcase.execute("formula-text");
    render(&mut showcase);
    showcase.declarative.set_theme(eui::Theme::light()).unwrap();
    crate::formula_lab::sync_status(&mut showcase.declarative);
    render(&mut showcase);
    let id = showcase
        .declarative
        .output()
        .id("formula-live-preview")
        .unwrap();
    showcase
        .declarative
        .runtime()
        .scene()
        .with_widget(id, |widget| {
            let formula = widget.as_any().downcast_ref::<MathFormula>().unwrap();
            assert_eq!(formula.math_style(), MathStyle::Text);
            assert_eq!(formula.style().font_size, 40.0);
            assert_eq!(formula.style().color, eui::Theme::light().palette.text);
            assert_eq!(formula.status(), MathFormulaStatus::Ready);
        })
        .unwrap();
}

#[test]
fn tall_live_formula_can_scroll_to_its_bottom_at_40px() {
    fn preview_scroll(widget: &dyn Widget, formula_id: eui::WidgetId) -> Option<eui::WidgetId> {
        if let Some(scroll) = widget.as_any().downcast_ref::<eui::widgets::ScrollView>()
            && scroll
                .content()
                .is_some_and(|child| child.id() == formula_id)
        {
            return Some(scroll.id());
        }
        let mut found = None;
        widget.visit_all_children(&mut |child| {
            if found.is_none() {
                found = preview_scroll(child, formula_id);
            }
        });
        found
    }
    let mut showcase = UiShowcase::build();
    showcase.execute("nav-formulas");
    showcase.execute("formula-large");
    showcase.execute("formula-aligned");
    render(&mut showcase);
    let formula_id = showcase
        .declarative
        .output()
        .id("formula-live-preview")
        .unwrap();
    let scroll_id =
        preview_scroll(showcase.declarative.runtime().scene().root(), formula_id).unwrap();
    let (viewport, range) = showcase
        .declarative
        .runtime()
        .scene()
        .with_widget(scroll_id, |widget| {
            let scroll = widget
                .as_any()
                .downcast_ref::<eui::widgets::ScrollView>()
                .unwrap();
            assert!(scroll.allow_vertical_scroll());
            (scroll.viewport_rect(), scroll.vertical_scroll_range())
        })
        .unwrap();
    assert!(
        range > 0.0,
        "40px three-line derivation must overflow the 160px viewport"
    );
    let offset = showcase
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(scroll_id, |widget| {
            let scroll = widget
                .as_any_mut()
                .downcast_mut::<eui::widgets::ScrollView>()
                .unwrap();
            scroll.set_scroll_offset(Vec2::new(0.0, range));
            scroll.scroll_offset().y
        })
        .unwrap();
    assert!(offset > 0.0 && (offset - range).abs() < 0.01);
    render(&mut showcase);
    let bottom = showcase
        .declarative
        .runtime()
        .scene()
        .with_widget(formula_id, |widget| widget.bounds().max.y - offset)
        .unwrap();
    assert!(
        bottom <= viewport.max.y + 0.01 && bottom > viewport.min.y,
        "formula bottom {bottom} must be visible inside {viewport:?}"
    );
}

#[test]
fn script_reference_prepares_all_samples_inside_its_visible_slot() {
    let mut showcase = UiShowcase::build();
    showcase.execute("nav-formulas");
    render(&mut showcase);
    let id = showcase
        .declarative
        .output()
        .id("formula-script-reference")
        .unwrap();
    showcase
        .declarative
        .runtime()
        .scene()
        .with_widget(id, |widget| {
            let formula = widget.as_any().downcast_ref::<MathFormula>().unwrap();
            assert_eq!(formula.status(), MathFormulaStatus::Ready);
            assert_eq!(formula.style().font_size, 28.0);
            let (size, baseline) = formula.formula_metrics().unwrap();
            let bounds = formula.bounds();
            assert!(
                size.x <= bounds.width() + 0.01 && size.y <= bounds.height() + 0.01,
                "reference formula {size:?} must fit visible slot {bounds:?}"
            );
            assert!(baseline > 0.0 && baseline < size.y);
            let mut atlas = eui::FontAtlas::with_manager(eui::FontManager::new());
            let mut renderer = Renderer::new(&mut atlas, None);
            formula.render(&mut renderer);
            let mesh = renderer.into_mesh();
            assert_eq!(mesh.glyphs.len(), 17);
            for glyph in mesh.glyphs {
                for position in [glyph.min, glyph.max] {
                    assert!(position.x.is_finite() && position.y.is_finite());
                    assert!(
                        position.x >= bounds.min.x - 0.01
                            && position.x <= bounds.max.x + 0.01
                            && position.y >= bounds.min.y - 0.01
                            && position.y <= bounds.max.y + 0.01,
                        "reference glyph {position:?} outside {bounds:?}"
                    );
                }
            }
        })
        .unwrap();
}

#[test]
fn long_live_formula_scrolls_without_widening_page_or_moving_controls() {
    fn find_preview(widget: &dyn Widget, formula: eui::WidgetId) -> Option<eui::WidgetId> {
        if let Some(scroll) = widget.as_any().downcast_ref::<eui::widgets::ScrollView>()
            && scroll.content().is_some_and(|child| child.id() == formula)
        {
            return Some(widget.id());
        }
        let mut found = None;
        widget.visit_all_children(&mut |child| {
            if found.is_none() {
                found = find_preview(child, formula);
            }
        });
        found
    }
    fn controls(widget: &dyn Widget, out: &mut Vec<(eui::WidgetId, math::Rect)>) {
        if widget.as_any().is::<eui::widgets::Button>()
            || widget.as_any().is::<eui::widgets::Label>()
            || widget.as_any().is::<eui::widgets::TextInput>()
        {
            out.push((widget.id(), widget.bounds()));
        }
        widget.visit_all_children(&mut |child| controls(child, out));
    }
    let mut showcase = UiShowcase::build();
    showcase.execute("nav-formulas");
    for (width, height) in [(1600.0, 1000.0), (1180.0, 720.0)] {
        for command in ["formula-small", "formula-medium", "formula-large"] {
            let size = Vec2::new(width, height);
            showcase.execute("formula-recover");
            showcase.execute(command);
            showcase.declarative.apply_bindings();
            showcase.declarative.runtime_mut().render(size);
            let formula = showcase
                .declarative
                .output()
                .id("formula-live-preview")
                .unwrap();
            let outer = showcase
                .declarative
                .output()
                .id("formula-page-scroll")
                .unwrap();
            let preview =
                find_preview(showcase.declarative.runtime().scene().root(), formula).unwrap();
            let snapshot = |showcase: &UiShowcase| {
                let scene = showcase.declarative.runtime().scene();
                let mut fixed = Vec::new();
                scene
                    .with_widget(outer, |widget| controls(widget, &mut fixed))
                    .unwrap();
                let geometry = scene.with_widget(preview, Widget::bounds).unwrap();
                let page = scene
                    .with_widget(outer, |widget| {
                        let scroll = widget
                            .as_any()
                            .downcast_ref::<eui::widgets::ScrollView>()
                            .unwrap();
                        (
                            widget.bounds(),
                            scroll.viewport_rect(),
                            scroll.scroll_offset(),
                            scroll.vertical_scroll_range(),
                        )
                    })
                    .unwrap();
                (fixed, geometry, page)
            };
            let baseline = snapshot(&showcase);
            let host = showcase
                .declarative
                .output()
                .id("showcase-content-host")
                .unwrap();
            let host_bounds = showcase
                .declarative
                .runtime()
                .scene()
                .with_widget(host, Widget::bounds)
                .unwrap();
            assert!(
                baseline.2.0.width() <= host_bounds.width() + 0.01
                    && baseline.2.0.height() <= host_bounds.height() + 0.01,
                "page viewport must stay inside the content host: {:?} vs {host_bounds:?}",
                baseline.2.0
            );
            assert!(baseline.2.3 > 0.0, "gallery must retain vertical scrolling");
            showcase.declarative.view_model_mut().insert(
                "formula.source".into(),
                eui::UiValue::Text(format!("y={}1", "x^2+".repeat(60))),
            );
            showcase.declarative.apply_bindings();
            showcase.declarative.runtime_mut().render(size);
            assert_eq!(status(&showcase), MathFormulaStatus::Ready);
            let long = snapshot(&showcase);
            assert_eq!(
                baseline, long,
                "{width}/{command}: formula must not widen page, preview viewport or move labels, buttons and source input"
            );
            let offset = showcase
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(preview, |widget| {
                    let scroll = widget
                        .as_any_mut()
                        .downcast_mut::<eui::widgets::ScrollView>()
                        .unwrap();
                    scroll.set_scroll_offset(Vec2::new(f32::MAX, 0.0));
                    scroll.scroll_offset().x
                })
                .unwrap();
            assert!(
                offset > 0.0,
                "{width}/{command}: long formula must overflow its viewport"
            );
            showcase.declarative.runtime_mut().render(size);
            assert_eq!(
                long,
                snapshot(&showcase),
                "inner scrolling must leave outer geometry and controls unchanged"
            );
            showcase
                .declarative
                .runtime()
                .scene()
                .with_widget(preview, |widget| {
                    let scroll = widget
                        .as_any()
                        .downcast_ref::<eui::widgets::ScrollView>()
                        .unwrap();
                    let right = scroll.content().unwrap().bounds().max.x - offset;
                    let viewport = scroll.viewport_rect();
                    assert!(
                        right <= viewport.max.x + 0.01 && right > viewport.min.x,
                        "{width}/{command}: formula tail {right} must be visible in {viewport:?}"
                    );
                })
                .unwrap();
            showcase.execute("formula-recover");
            showcase.declarative.apply_bindings();
            showcase.declarative.runtime_mut().render(size);
            showcase
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(preview, |widget| {
                    let scroll = widget
                        .as_any_mut()
                        .downcast_mut::<eui::widgets::ScrollView>()
                        .unwrap();
                    assert_eq!(scroll.scroll_offset().x, 0.0);
                    scroll.set_scroll_offset(Vec2::new(f32::MAX, 0.0));
                    assert_eq!(
                        scroll.scroll_offset().x,
                        0.0,
                        "short formula must reset horizontal range"
                    );
                })
                .unwrap();
        }
    }
}
