use super::*;
use crate::{FontManager, formula::parse_formula_source};

fn prepared(source: &str, size: f32) -> PreparedFormula {
    let tree = parse_formula_source(source, FormulaLimits::default()).unwrap();
    let mut atlas = FontAtlas::with_manager(FontManager::new());
    prepare_formula(
        &tree,
        &mut atlas,
        &FontRequest::default(),
        size,
        MathStyle::Display,
    )
    .unwrap()
}
fn inside(point: Vec2, size: Vec2) {
    assert!(
        point.x >= -0.001
            && point.y >= -0.001
            && point.x <= size.x + 0.001
            && point.y <= size.y + 0.001,
        "{point:?} outside {size:?}"
    );
}
#[test]
fn all_paint_ink_is_contained_in_normalized_size() {
    for size in [14.0, 24.0, 40.0] {
        for source in [
            r"\!j",
            r"\frac{1}{1+\frac{1}{x}}",
            r"\sqrt{1+\sqrt{x}}",
            r"\left(\frac{x_1^2+1}{x-1}\right)^2",
            r"\begin{cases}x^2&x\geq0\\-x&x<0\end{cases}",
        ] {
            let formula = prepared(source, size);
            assert!(formula.baseline >= 0.0 && formula.baseline <= formula.size.y);
            for item in formula.items {
                match item {
                    FormulaPaint::Text { layout, origin } => {
                        for glyph in layout.glyphs {
                            inside(glyph.rect.min + origin, formula.size);
                            inside(glyph.rect.max + origin, formula.size);
                        }
                    }
                    FormulaPaint::Rule { rect } => {
                        inside(rect.min, formula.size);
                        inside(rect.max, formula.size);
                    }
                    FormulaPaint::Path { points, width } => {
                        for point in points {
                            inside(point - Vec2::splat(width * 0.5), formula.size);
                            inside(point + Vec2::splat(width * 0.5), formula.size);
                        }
                    }
                }
            }
        }
    }
}
#[test]
fn fraction_rule_separates_numerator_and_denominator_ink() {
    let formula = prepared(r"\frac{a}{b}", 24.0);
    let rule = formula
        .items
        .iter()
        .find_map(|item| {
            if let FormulaPaint::Rule { rect } = item {
                Some(*rect)
            } else {
                None
            }
        })
        .unwrap();
    let glyphs: Vec<_> = formula
        .items
        .iter()
        .filter_map(|item| {
            if let FormulaPaint::Text { layout, origin } = item {
                Some((layout, origin))
            } else {
                None
            }
        })
        .collect();
    assert_eq!(glyphs.len(), 2);
    let numerator = glyphs[0]
        .0
        .glyphs
        .iter()
        .map(|g| g.rect.max.y + glyphs[0].1.y)
        .fold(f32::NEG_INFINITY, f32::max);
    let denominator = glyphs[1]
        .0
        .glyphs
        .iter()
        .map(|g| g.rect.min.y + glyphs[1].1.y)
        .fold(f32::INFINITY, f32::min);
    assert!(
        numerator < rule.min.y && rule.max.y < denominator,
        "numerator={numerator} rule={rule:?} denominator={denominator}"
    );
}
#[test]
fn empty_formula_is_zero_and_missing_glyph_is_explicit() {
    let empty = prepared("", 24.0);
    assert_eq!(empty.size, Vec2::ZERO);
    assert!(empty.items.is_empty());
    let tree = parse_formula_source("\u{10ffff}", FormulaLimits::default()).unwrap();
    let mut atlas = FontAtlas::with_manager(FontManager::new());
    let error = prepare_formula(
        &tree,
        &mut atlas,
        &FontRequest::default(),
        24.0,
        MathStyle::Display,
    )
    .unwrap_err();
    assert_eq!(error.code, FormulaDiagnosticCode::MissingGlyph);
}
#[test]
fn global_geometry_budget_does_not_reset_per_subtree() {
    let source = "x".repeat(1500);
    let tree = parse_formula_source(&source, FormulaLimits::default()).unwrap();
    let mut atlas = FontAtlas::with_manager(FontManager::new());
    let result = prepare_formula(
        &tree,
        &mut atlas,
        &FontRequest::default(),
        24.0,
        MathStyle::Display,
    );
    assert!(
        matches!(
            result,
            Err(FormulaDiagnostic {
                code: FormulaDiagnosticCode::Budget,
                ..
            })
        ),
        "cumulative paint budget must reject many individually legal atoms"
    );
}
