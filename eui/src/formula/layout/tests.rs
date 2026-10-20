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
                        let mut builder = cell_graphics::UiMeshBuilder::new();
                        builder.add_polyline_aa(
                            &points,
                            math::stroke::Stroke::new(width, math::Color32::white()),
                            1.0,
                        );
                        for vertex in builder.finish().vertices {
                            inside(vertex.pos, formula.size);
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

fn text_ink_and_baseline(item: &FormulaPaint) -> (Rect, f32) {
    let FormulaPaint::Text { layout, origin } = item else {
        panic!("expected a text paint item");
    };
    let ink = layout
        .glyphs
        .iter()
        .map(|glyph| translated(glyph.rect, *origin))
        .reduce(union)
        .expect("nonempty text ink");
    (ink, layout.geometry.lines[0].baseline + origin.y)
}

fn prepare_with_context(
    source: &str,
    size: f32,
    style: MathStyle,
    request: &FontRequest,
    atlas: &mut FontAtlas,
) -> PreparedFormula {
    let tree = parse_formula_source(source, FormulaLimits::default()).unwrap();
    prepare_formula(&tree, atlas, request, size, style).unwrap()
}

#[test]
fn simple_superscripts_stay_attached_to_visible_base_across_fonts_sizes_and_dpi() {
    use crate::FontFamilyList;
    let requests = [
        FontRequest::default(),
        FontRequest::families(FontFamilyList::parse_css("Cell Inter").unwrap()),
        FontRequest::families(FontFamilyList::parse_css("Cell JetBrains Mono").unwrap()),
    ];
    let mut atlas = FontAtlas::with_manager(FontManager::new());
    for request in requests {
        for dpi in [1.0, 1.25, 1.5, 2.0] {
            atlas.set_scale_factor(dpi);
            for size in [14.0, 24.0, 40.0] {
                for style in [MathStyle::Display, MathStyle::Text] {
                    for source in ["x^2", "h^2", "y^2"] {
                        let formula =
                            prepare_with_context(source, size, style, &request, &mut atlas);
                        assert_eq!(formula.items.len(), 2, "{source}");
                        let (base, baseline) = text_ink_and_baseline(&formula.items[0]);
                        let (sup, sup_baseline) = text_ink_and_baseline(&formula.items[1]);
                        let rise = (baseline - sup_baseline) / size;
                        assert!(
                            (0.25..=0.60).contains(&rise),
                            "{source} {size}px dpi={dpi} {style:?} {request:?}: rise={rise}"
                        );
                        // The superscript overlaps the base's upper vertical band.
                        // Font-wide ascent must not leave the exponent floating above the ink.
                        assert!(
                            sup.max.y >= base.min.y - size * 0.12,
                            "{source} {size}px dpi={dpi}: base={base:?} sup={sup:?}"
                        );
                        assert!(sup_baseline < baseline && sup.min.y < base.min.y);
                    }
                }
            }
        }
    }
}

#[test]
fn combined_scripts_keep_ink_clearance_including_compound_scripts() {
    let mut atlas = FontAtlas::with_manager(FontManager::new());
    for size in [14.0, 24.0, 40.0] {
        for style in [MathStyle::Display, MathStyle::Text] {
            for source in [r"x_1^2", r"x_{i+1}^{n-1}", r"x_{\frac12}^{\frac34}"] {
                let formula =
                    prepare_with_context(source, size, style, &FontRequest::default(), &mut atlas);
                // Script paint comes after the base, superscript before subscript.
                // All superscript glyphs must stay above all subscript glyphs.
                let text: Vec<_> = formula
                    .items
                    .iter()
                    .filter_map(|item| {
                        matches!(item, FormulaPaint::Text { .. })
                            .then(|| text_ink_and_baseline(item).0)
                    })
                    .collect();
                let script_count = (text.len() - 1) / 2;
                let sup_bottom = text[1..1 + script_count]
                    .iter()
                    .map(|r| r.max.y)
                    .fold(f32::NEG_INFINITY, f32::max);
                let sub_top = text[1 + script_count..]
                    .iter()
                    .map(|r| r.min.y)
                    .fold(f32::INFINITY, f32::min);
                assert!(
                    sub_top - sup_bottom + 0.001 >= size * 0.12,
                    "{source} {size}px {style:?}: sup bottom={sup_bottom}, sub top={sub_top}"
                );
            }
        }
    }
}

#[test]
fn fraction_and_radical_gaps_follow_visible_ink_in_both_math_styles() {
    let mut atlas = FontAtlas::with_manager(FontManager::new());
    for size in [14.0, 24.0, 40.0] {
        for style in [MathStyle::Display, MathStyle::Text] {
            let fraction = prepare_with_context(
                r"\frac{x}{2}",
                size,
                style,
                &FontRequest::default(),
                &mut atlas,
            );
            let numerator = text_ink_and_baseline(&fraction.items[0]).0;
            let denominator = text_ink_and_baseline(&fraction.items[1]).0;
            let rule = fraction
                .items
                .iter()
                .find_map(|item| match item {
                    FormulaPaint::Rule { rect } => Some(*rect),
                    _ => None,
                })
                .unwrap();
            let top_gap = rule.min.y - numerator.max.y;
            let bottom_gap = denominator.min.y - rule.max.y;
            assert!(
                top_gap > 0.0 && top_gap < size * 0.35,
                "numerator gap={top_gap} size={size}"
            );
            assert!(
                bottom_gap > 0.0 && bottom_gap < size * 0.35,
                "denominator gap={bottom_gap} size={size}"
            );
            let root = prepare_with_context(
                r"\sqrt{x}",
                size,
                style,
                &FontRequest::default(),
                &mut atlas,
            );
            let body = root
                .items
                .iter()
                .find(|item| matches!(item, FormulaPaint::Text { .. }))
                .map(text_ink_and_baseline)
                .unwrap()
                .0;
            let overbar_bottom = root
                .items
                .iter()
                .find_map(|item| match item {
                    FormulaPaint::Rule { rect } => Some(rect.max.y),
                    FormulaPaint::Path { points, width } => {
                        points.last().map(|point| point.y + width * 0.5)
                    }
                    _ => None,
                })
                .unwrap();
            let gap = body.min.y - overbar_bottom;
            assert!(
                gap > 0.0 && gap < size * 0.25,
                "radical gap={gap} size={size}"
            );
        }
    }
}
