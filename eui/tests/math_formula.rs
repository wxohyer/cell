#![cfg(feature = "math-formula")]
use eui::formula::{FormulaDiagnosticCode, MathStyle};
use eui::*;
use math::{Color32, Rect, Vec2};

fn draw(formula: &MathFormula, atlas: &mut FontAtlas) -> cell_graphics::UiMesh {
    let mut renderer = Renderer::new(atlas, None);
    formula.render(&mut renderer);
    renderer.into_mesh()
}

#[test]
fn source_failures_replace_old_geometry_and_recover() {
    let mut formula = MathFormula::new(r"\frac12");
    formula.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(500.0, 250.0)));
    let mut atlas = FontAtlas::default();
    assert_eq!(formula.status(), MathFormulaStatus::Unprepared);
    assert!(!draw(&formula, &mut atlas).glyphs.is_empty());
    assert_eq!(formula.status(), MathFormulaStatus::Ready);
    formula.set_text(r"\frac{");
    assert_eq!(formula.status(), MathFormulaStatus::Error);
    assert!(formula.formula_metrics().is_none());
    assert_eq!(formula.text(), Some(r"\frac{"));
    formula.set_text("x".repeat(8193));
    assert_eq!(formula.text(), None);
    assert_eq!(
        formula.diagnostic().unwrap().code,
        FormulaDiagnosticCode::Budget
    );
    assert!(formula.formula_metrics().is_none());
    formula.set_text("x^2");
    assert_eq!(formula.status(), MathFormulaStatus::Unprepared);
    draw(&formula, &mut atlas);
    assert_eq!(formula.status(), MathFormulaStatus::Ready);
    formula.set_text("");
    assert_eq!(formula.status(), MathFormulaStatus::Empty);
}

#[test]
fn same_value_and_paint_changes_preserve_prepared_metrics() {
    let mut formula = MathFormula::new("x_1^2");
    formula.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(500.0, 250.0)));
    draw(&formula, &mut FontAtlas::default());
    let metrics = formula.formula_metrics();
    formula.mark_clean();
    formula.set_text("x_1^2");
    assert_eq!(formula.invalidation(), WidgetInvalidation::Clean);
    let mut style = formula.style().clone();
    style.color = Color32::from_rgb(255, 0, 0);
    formula.set_style(style).unwrap();
    assert_eq!(formula.invalidation(), WidgetInvalidation::Paint);
    assert_eq!(formula.formula_metrics(), metrics);
    formula.mark_clean();
    formula.set_math_style(MathStyle::Text);
    assert_eq!(formula.invalidation(), WidgetInvalidation::Layout);
    assert!(formula.formula_metrics().is_none());
}

#[test]
fn invalid_style_is_atomic_and_slot_is_exact() {
    let mut formula = MathFormula::new("x");
    let original = formula.style().clone();
    for size in [f32::NAN, f32::INFINITY, -1.0, 7.9, 128.1] {
        let mut invalid = original.clone();
        invalid.font_size = size;
        assert!(formula.set_style(invalid).is_err());
        assert_eq!(formula.style(), &original);
    }
    let slot = Rect::from_min_max(Vec2::new(17.0, 23.0), Vec2::new(211.0, 76.0));
    formula.arrange_in_slot(slot);
    assert_eq!(formula.bounds(), slot);
    assert_eq!(formula.layout_support(), LayoutSupport::Slot);
    assert!(!formula.hit_test_visible());
    assert!(formula.set_semantics_label(Some("中".repeat(171))).is_err());
}

#[test]
fn dpi_atlas_trim_and_foreign_atlas_keep_complete_finite_formula() {
    let mut formula = MathFormula::new(r"\left(\frac{x_1^2+1}{\sqrt{x}}\right)");
    formula.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(1000.0, 500.0)));
    let mut atlas = FontAtlas::default();
    for scale in [1.0, 1.25, 1.5, 2.0] {
        atlas.set_scale_factor(scale);
        let mesh = draw(&formula, &mut atlas);
        assert!(!mesh.glyphs.is_empty());
        assert_eq!(formula.status(), MathFormulaStatus::Ready);
        let (size, baseline) = formula.formula_metrics().unwrap();
        assert!(size.x.is_finite() && size.x > 0.0 && size.y.is_finite() && size.y > 0.0);
        assert!(baseline.is_finite() && baseline >= 0.0 && baseline <= size.y);
        assert_eq!(mesh.font_mapping, Some(atlas.texture_version().mapping()));
    }
    atlas.trim_glyph_cache();
    assert!(!draw(&formula, &mut atlas).glyphs.is_empty());
    let mut other = FontAtlas::default();
    let mesh = draw(&formula, &mut other);
    assert!(!mesh.glyphs.is_empty());
    assert_eq!(mesh.font_mapping, Some(other.texture_version().mapping()));
}

#[test]
fn atlas_resource_failure_retries_after_host_consumes_error_and_limits_recover() {
    let mut formula = MathFormula::new("xyz");
    formula.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(500.0, 250.0)));
    let mut atlas = FontAtlas::with_manager(FontManager::new());
    atlas
        .set_limits(FontAtlasLimits {
            max_glyphs: 1,
            ..Default::default()
        })
        .unwrap();
    for _ in 0..2 {
        let mesh = draw(&formula, &mut atlas);
        assert!(mesh.glyphs.is_empty());
        assert!(mesh.vertices.is_empty());
        assert!(
            atlas.take_error().is_some(),
            "host must see every failed preparation"
        );
        assert_eq!(formula.status(), MathFormulaStatus::Error);
        assert!(formula.formula_metrics().is_none());
    }
    atlas.set_limits(FontAtlasLimits::default()).unwrap();
    let mesh = draw(&formula, &mut atlas);
    assert!(!mesh.glyphs.is_empty());
    assert_eq!(formula.status(), MathFormulaStatus::Ready);
    assert!(atlas.take_error().is_none());
}

#[test]
#[ignore = "explicit release formula preparation/update performance evidence"]
fn formula_layout_performance_evidence() {
    use std::time::Instant;
    fn stats(mut samples: Vec<u128>) -> (u128, u128, u128, u128) {
        samples.sort_unstable();
        (
            samples[0],
            samples[samples.len() / 2],
            samples[samples.len() * 95 / 100],
            *samples.last().unwrap(),
        )
    }
    let source = r"x_{1,2}=\frac{-b\pm\sqrt{b^2-4ac}}{2a}";
    let slot = Rect::from_min_max(Vec2::ZERO, Vec2::new(1000.0, 500.0));
    let mut atlas = FontAtlas::with_manager(FontManager::new());
    let mut formula = MathFormula::new(source);
    formula.arrange_in_slot(slot);
    draw(&formula, &mut atlas);
    let mut cold = Vec::new();
    let mut hot = Vec::new();
    let mut updates = Vec::new();
    for _ in 0..200 {
        let start = Instant::now();
        let mut candidate = MathFormula::new(source);
        candidate.arrange_in_slot(slot);
        draw(&candidate, &mut atlas);
        cold.push(start.elapsed().as_nanos());
        let start = Instant::now();
        draw(&formula, &mut atlas);
        hot.push(start.elapsed().as_nanos());
    }
    for index in 0..2000 {
        let source = format!("x_{{{index}}}=\\frac{{1}}{{1+\\sqrt{{x}}}}");
        let start = Instant::now();
        formula.set_text(source);
        draw(&formula, &mut atlas);
        updates.push(start.elapsed().as_nanos());
        assert_eq!(formula.status(), MathFormulaStatus::Ready);
    }
    println!(
        "formula_performance_ns cold_parse_prepare_draw_min_median_p95_max={:?} hot_cached_draw={:?} distinct_source_updates={:?}",
        stats(cold),
        stats(hot),
        stats(updates)
    );
    formula.set_text("");
    assert!(formula.formula_metrics().is_none());
    atlas.trim_glyph_cache();
    assert_eq!(formula.status(), MathFormulaStatus::Empty);
}

#[test]
fn explicit_formula_font_override_rebuilds_geometry_and_theme_keeps_it() {
    let mut formula = MathFormula::new(r"y=ax^2+bx+c");
    formula.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(800.0, 300.0)));
    let mut atlas = FontAtlas::with_manager(FontManager::new());
    let default_mesh = draw(&formula, &mut atlas);
    let default_metrics = formula.formula_metrics().unwrap();
    assert!(!default_mesh.glyphs.is_empty());
    for family in ["Cell Inter", "Cell JetBrains Mono"] {
        let mut style = formula.style().clone();
        style.font_families = Some(FontFamilyList::parse_css(family).unwrap());
        formula.set_style(style).unwrap();
        assert!(formula.formula_metrics().is_none());
        let first = draw(&formula, &mut atlas);
        let metrics = formula.formula_metrics().unwrap();
        assert_eq!(formula.status(), MathFormulaStatus::Ready);
        assert_ne!(
            metrics.0.x, default_metrics.0.x,
            "{family} override must affect actual formula geometry"
        );
        formula.mark_clean();
        let second = draw(&formula, &mut atlas);
        assert_eq!(first.glyphs.len(), second.glyphs.len());
        assert_eq!(formula.formula_metrics().unwrap(), metrics);
        let mut style = formula.style().clone();
        style.color = Theme::light().palette.text;
        formula.set_style(style).unwrap();
        assert_eq!(formula.formula_metrics().unwrap(), metrics);
        draw(&formula, &mut atlas);
        assert_eq!(formula.status(), MathFormulaStatus::Ready);
    }
}

#[test]
fn integral_sum_prod_and_extended_symbols_render_with_default_math_font() {
    let mut atlas = FontAtlas::with_manager(FontManager::new());
    for source in [
        r"\int_0^\infty e^{-x^2}\,dx=\frac{\sqrt{\pi}}{2}",
        r"\sum_{i=1}^n i=\frac{n(n+1)}{2}",
        r"\prod_{k=1}^n k=n!",
        r"\partial f+\nabla g\approx\alpha+\delta+\epsilon+\lambda+\mu+\sigma+\phi+\psi+\omega+\Pi+\Sigma+\Omega",
        r"a\mp b\equiv c\in S\notin T\to u\leftrightarrow v",
    ] {
        let mut formula = MathFormula::new(source);
        formula.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(1000.0, 300.0)));
        let mesh = draw(&formula, &mut atlas);
        assert!(
            formula.diagnostic().is_none(),
            "{source}: {:?}",
            formula.diagnostic()
        );
        assert_eq!(formula.status(), MathFormulaStatus::Ready, "{source}");
        assert!(!mesh.glyphs.is_empty(), "{source}");
    }
}
