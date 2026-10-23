//! Bounded mathematical boxes rendered through the existing text atlas.
//!
//! Intermediate coordinates are relative to a mathematical baseline. Only the
//! final preparation translates the complete advance/ink union to a zero origin.

use std::sync::Arc;

use math::{Rect, Vec2};

use crate::font::{
    FontFamily, FontFamilyList, FontRequest, FontStyle, LogicalMeasurementService, MATH_FAMILY,
    MeasuredText, TextLayoutOptions,
};

use super::{
    AtomClass, FormulaDiagnostic, FormulaDiagnosticCode, FormulaLimits, LineKind, MathStyle, Node,
};

const MAX_PAINT_ITEMS: usize = 4096;
const MAX_PATH_POINTS: usize = 8192;
const MAX_PREPARED_BYTES: usize = 512 * 1024;
const MAX_DIMENSION: f32 = 65536.0;

#[derive(Clone, Debug)]
pub(crate) enum FormulaPaint {
    /// The shared logical result has no UVs; origin places it in formula coordinates.
    Text {
        measured: Arc<MeasuredText>,
        origin: Vec2,
    },
    Rule {
        rect: Rect,
    },
    Path {
        points: Vec<Vec2>,
        width: f32,
    },
}

impl FormulaPaint {
    fn translate(&mut self, offset: Vec2) {
        match self {
            Self::Text { origin, .. } => *origin += offset,
            Self::Rule { rect } => {
                rect.min += offset;
                rect.max += offset;
            }
            Self::Path { points, .. } => {
                for point in points {
                    *point += offset;
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PreparedFormula {
    pub(crate) size: Vec2,
    /// Baseline measured downward from the normalized top edge.
    pub(crate) baseline: f32,
    pub(crate) items: Vec<FormulaPaint>,
}

impl PreparedFormula {
    /// A transient source failure may have produced a valid fallback formula.
    /// Keep its current metrics, but remeasure on the next request so a source
    /// that recovers under the same catalog stamp can regain its original face.
    pub(crate) fn is_reusable(&self) -> bool {
        self.items.iter().all(|item| match item {
            FormulaPaint::Text { measured, .. } => measured.is_reusable(),
            FormulaPaint::Rule { .. } | FormulaPaint::Path { .. } => true,
        })
    }
}

#[derive(Clone, Copy)]
enum Level {
    Display,
    Text,
    Script,
    ScriptScript,
}

impl Level {
    fn root(style: MathStyle) -> Self {
        match style {
            MathStyle::Display => Self::Display,
            MathStyle::Text => Self::Text,
        }
    }

    fn script(self) -> Self {
        match self {
            Self::Display | Self::Text => Self::Script,
            Self::Script | Self::ScriptScript => Self::ScriptScript,
        }
    }

    fn fraction_child(self) -> Self {
        match self {
            Self::Display => Self::Text,
            _ => self.script(),
        }
    }

    fn font_size(self, root: f32) -> f32 {
        let scale = match self {
            Self::Display | Self::Text => 1.0,
            Self::Script => 0.7,
            Self::ScriptScript => 0.5,
        };
        (root * scale).max(3.5)
    }

    fn compact(self) -> bool {
        matches!(self, Self::Script | Self::ScriptScript)
    }
}

/// Coordinates are relative to baseline y=0; advance may be negative for `\!`.
#[derive(Default)]
struct FormulaBox {
    advance: f32,
    ascent: f32,
    descent: f32,
    ink: Option<Rect>,
    /// Raster/AA envelope is kept separate from structural math ink.
    paint: Option<Rect>,
    items: Vec<FormulaPaint>,
}

impl FormulaBox {
    fn include_ink(&mut self, rect: Rect) {
        self.ink = Some(match self.ink {
            Some(previous) => union(previous, rect),
            None => rect,
        });
    }

    fn include_paint(&mut self, rect: Rect) {
        self.paint = Some(self.paint.map_or(rect, |old| union(old, rect)));
    }

    fn paint_bounds(&self) -> Rect {
        self.paint
            .map_or_else(|| self.bounds(), |paint| union(self.bounds(), paint))
    }

    fn append_at(&mut self, mut child: Self, offset: Vec2) {
        self.ascent = self.ascent.max(child.ascent - offset.y);
        self.descent = self.descent.max(child.descent + offset.y);
        if let Some(rect) = child.ink {
            self.include_ink(translated(rect, offset));
        }
        if let Some(rect) = child.paint {
            self.include_paint(translated(rect, offset));
        }
        for item in &mut child.items {
            item.translate(offset);
        }
        self.items.extend(child.items);
    }

    fn bounds(&self) -> Rect {
        let advance = Rect::from_min_max(
            Vec2::new(self.advance.min(0.0), -self.ascent),
            Vec2::new(self.advance.max(0.0), self.descent),
        );
        self.ink.map_or(advance, |ink| union(advance, ink))
    }

    fn validate(&self) -> Result<(), FormulaDiagnostic> {
        let bounds = self.paint_bounds();
        if !self.advance.is_finite()
            || !self.ascent.is_finite()
            || !self.descent.is_finite()
            || self.ascent < 0.0
            || self.descent < 0.0
            || !finite(bounds.min)
            || !finite(bounds.max)
            || bounds.min.x.abs() > MAX_DIMENSION
            || bounds.min.y.abs() > MAX_DIMENSION
            || bounds.max.x.abs() > MAX_DIMENSION
            || bounds.max.y.abs() > MAX_DIMENSION
            || bounds.width() > MAX_DIMENSION
            || bounds.height() > MAX_DIMENSION
        {
            return Err(diagnostic(
                FormulaDiagnosticCode::Layout,
                "Formula dimensions exceed the finite layout range",
            ));
        }
        Ok(())
    }
}

#[derive(Default)]
struct Budget {
    nodes: usize,
    rows: usize,
    glyphs: usize,
    items: usize,
    points: usize,
    bytes: usize,
}

impl Budget {
    fn paint(&mut self, points: usize, extra_bytes: usize) -> Result<(), FormulaDiagnostic> {
        let bytes = extra_bytes
            .checked_add(std::mem::size_of::<FormulaPaint>() * 2)
            .ok_or_else(budget_error)?;
        if self.items >= MAX_PAINT_ITEMS
            || points > MAX_PATH_POINTS.saturating_sub(self.points)
            || bytes > MAX_PREPARED_BYTES.saturating_sub(self.bytes)
        {
            return Err(budget_error());
        }
        self.items += 1;
        self.points += points;
        self.bytes += bytes;
        Ok(())
    }
}

struct LayoutEngine<'a> {
    service: &'a LogicalMeasurementService,
    request: &'a FontRequest,
    font_size: f32,
    /// Raster edge allowance and path AA feather, both in logical pixels.
    feather: f32,
    budget: Budget,
    limits: FormulaLimits,
}

pub(crate) fn prepare_formula(
    node: &Node,
    service: &LogicalMeasurementService,
    request: &FontRequest,
    font_size: f32,
    style: MathStyle,
) -> Result<PreparedFormula, FormulaDiagnostic> {
    if !font_size.is_finite() || !(8.0..=128.0).contains(&font_size) {
        return Err(diagnostic(
            FormulaDiagnosticCode::Layout,
            "Formula font size must be between 8 and 128 logical pixels",
        ));
    }
    if service.is_empty() {
        return Err(diagnostic(
            FormulaDiagnosticCode::Layout,
            "Formula font context is not prepared",
        ));
    }
    let feather = 1.0 / service.scale_factor().max(0.001);
    let mut engine = LayoutEngine {
        service,
        request,
        font_size,
        feather,
        budget: Budget::default(),
        limits: FormulaLimits::default(),
    };
    let mut result = engine.node(node, Level::root(style), false, 0)?;
    result.validate()?;
    let bounds = result.paint_bounds();
    let offset = Vec2::new(-bounds.min.x, -bounds.min.y);
    for item in &mut result.items {
        item.translate(offset);
    }
    Ok(PreparedFormula {
        size: bounds.size(),
        baseline: offset.y,
        items: result.items,
    })
}

impl LayoutEngine<'_> {
    fn node(
        &mut self,
        node: &Node,
        level: Level,
        upright: bool,
        depth: usize,
    ) -> Result<FormulaBox, FormulaDiagnostic> {
        if depth > self.limits.max_depth || self.budget.nodes >= self.limits.max_nodes {
            return Err(budget_error());
        }
        self.budget.nodes += 1;
        let result = match node {
            Node::Row(children) => self.row(children, level, upright, depth + 1),
            Node::Atom { character, .. } => {
                let mut encoded = [0; 4];
                // Variables use math italic; numbers and operators must use the main face.
                let character = if *character == '-' { '−' } else { *character };
                self.text(
                    character.encode_utf8(&mut encoded),
                    level,
                    upright || !math_variable(character),
                )
            }
            Node::Text(text) => self.text(text, level, true),
            Node::Space(em) => {
                if !em.is_finite() || em.abs() > 2.0 {
                    return Err(diagnostic(
                        FormulaDiagnosticCode::Layout,
                        "Invalid formula spacing",
                    ));
                }
                Ok(FormulaBox {
                    advance: em * self.em(level),
                    ..Default::default()
                })
            }
            Node::Upright(body) => self.node(body, level, true, depth + 1),
            Node::Fraction {
                numerator,
                denominator,
                style,
            } => self.fraction(
                numerator,
                denominator,
                style.map(Level::root).unwrap_or(level),
                upright,
                depth + 1,
            ),
            Node::Scripts {
                base,
                superscript,
                subscript,
            } => self.scripts(
                base,
                superscript.as_deref(),
                subscript.as_deref(),
                level,
                upright,
                depth + 1,
            ),
            Node::Sqrt(body) => self.sqrt(body, level, upright, depth + 1),
            Node::Delimited { left, body, right } => {
                let body = self.node(body, level, upright, depth + 1)?;
                self.delimited(*left, body, *right, level)
            }
            Node::Lines { kind, rows } => self.lines(*kind, rows, level, upright, depth + 1),
        }?;
        result.validate()?;
        Ok(result)
    }

    fn em(&self, level: Level) -> f32 {
        level.font_size(self.font_size)
    }

    fn text(
        &mut self,
        text: &str,
        level: Level,
        upright: bool,
    ) -> Result<FormulaBox, FormulaDiagnostic> {
        if text.is_empty() {
            return Ok(FormulaBox::default());
        }
        let glyphs = text.chars().count();
        if glyphs > self.limits.max_glyphs.saturating_sub(self.budget.glyphs) {
            return Err(budget_error());
        }
        self.budget.glyphs += glyphs;
        // Semantic atoms keep their own face/style selection and do not shape
        // across mathematical boundaries. Explicit text nodes remain text runs,
        // preserving the common shaper's standard kerning, ligatures and marks.
        let mut request = self.request.clone();
        if request.families.is_none() {
            request.families = Some(FontFamilyList::new([FontFamily::named(MATH_FAMILY)]));
        }
        request.style = if upright {
            FontStyle::Normal
        } else {
            FontStyle::Italic
        };
        if !self.service.formula_text_supported(text, &request) {
            return Err(diagnostic(
                FormulaDiagnosticCode::MissingGlyph,
                "The configured fonts do not cover a formula character",
            ));
        }
        let measured = self
            .service
            .try_measure_text_with_request_and_options(
                text,
                self.em(level),
                TextLayoutOptions {
                    max_width: None,
                    line_height: 1.0,
                },
                &request,
            )
            .map_err(|_| {
                diagnostic(
                    FormulaDiagnosticCode::Layout,
                    "Formula font preparation failed",
                )
            })?;
        // Coverage alone cannot prove that a shaped cluster exists. Preserve
        // the formula's explicit missing-glyph diagnostic instead of accepting
        // the text service's ordinary-UI replacement glyph.
        if !measured.missing_clusters.is_empty()
            || measured.glyphs.iter().any(|glyph| glyph.missing)
        {
            return Err(diagnostic(
                FormulaDiagnosticCode::MissingGlyph,
                "The configured fonts cannot shape a formula character",
            ));
        }
        // Count a 1:n shaping expansion as well as source characters. A long
        // text node and many separate atoms share the same whole-tree budget.
        let extra_glyphs = measured.glyphs.len().saturating_sub(glyphs);
        if extra_glyphs > self.limits.max_glyphs.saturating_sub(self.budget.glyphs) {
            return Err(budget_error());
        }
        self.budget.glyphs += extra_glyphs;
        // An Arc is only the handle: charge the retained glyph/run/geometry
        // allocations conservatively for every paint item, even when shared.
        self.budget.paint(0, measured.conservative_bytes())?;
        let Some(line) = measured.geometry.lines.first() else {
            return Err(diagnostic(
                FormulaDiagnosticCode::Layout,
                "Formula text has no baseline metrics",
            ));
        };
        if measured.geometry.lines.len() != 1 {
            return Err(diagnostic(
                FormulaDiagnosticCode::Layout,
                "Formula text runs must have a single baseline",
            ));
        }
        let origin = Vec2::new(0.0, -line.baseline);
        let mut result = FormulaBox {
            advance: line.advance_width,
            ..Default::default()
        };
        for glyph in &measured.glyphs {
            if let Some(rect) = glyph.ink_rect {
                let ink = translated(rect, origin);
                result.include_ink(ink);
                result.ascent = result.ascent.max(-ink.min.y);
                result.descent = result.descent.max(ink.max.y);
            }
            if let Some(rect) = glyph.paint_rect {
                result.include_paint(expanded(translated(rect, origin), self.feather * 0.5));
            }
        }
        result.items.push(FormulaPaint::Text { measured, origin });
        Ok(result)
    }

    fn row(
        &mut self,
        children: &[Node],
        level: Level,
        upright: bool,
        depth: usize,
    ) -> Result<FormulaBox, FormulaDiagnostic> {
        let mut result = FormulaBox::default();
        let mut previous = None;
        for (index, child) in children.iter().enumerate() {
            let mut class = atom_class(child);
            if class == Some(AtomClass::Binary) {
                let next = children[index + 1..].iter().find_map(atom_class);
                if previous.is_none()
                    || matches!(
                        previous,
                        Some(
                            AtomClass::Binary
                                | AtomClass::Relation
                                | AtomClass::Open
                                | AtomClass::Punctuation
                        )
                    )
                    || next.is_none()
                    || matches!(
                        next,
                        Some(AtomClass::Relation | AtomClass::Close | AtomClass::Punctuation)
                    )
                {
                    class = Some(AtomClass::Ordinary);
                }
            }
            if let (Some(left), Some(right)) = (previous, class) {
                result.advance += atom_spacing(left, right, level.compact()) * self.em(level);
            }
            let child = self.node(child, level, upright, depth)?;
            let advance = child.advance;
            result.append_at(child, Vec2::new(result.advance, 0.0));
            result.advance += advance;
            if class.is_some() {
                previous = class;
            }
        }
        Ok(result)
    }

    fn fraction(
        &mut self,
        numerator: &Node,
        denominator: &Node,
        level: Level,
        upright: bool,
        depth: usize,
    ) -> Result<FormulaBox, FormulaDiagnostic> {
        let numerator = self.node(numerator, level.fraction_child(), upright, depth)?;
        let denominator = self.node(denominator, level.fraction_child(), upright, depth)?;
        let numerator_bounds = numerator.bounds();
        let denominator_bounds = denominator.bounds();
        let em = self.em(level);
        let padding = em * 0.10;
        let width = numerator_bounds.width().max(denominator_bounds.width()) + 2.0 * padding;
        let rule_width = (em * 0.04).max(0.45);
        let gap = (em
            * if matches!(level, Level::Display) {
                0.13
            } else {
                0.10
            })
        .max(0.75);
        let axis = em * 0.25;
        let numerator_y = -axis - rule_width * 0.5 - gap - numerator_bounds.max.y;
        let denominator_y = -axis + rule_width * 0.5 + gap - denominator_bounds.min.y;
        let numerator_x = (width - numerator_bounds.width()) * 0.5 - numerator_bounds.min.x;
        let denominator_x = (width - denominator_bounds.width()) * 0.5 - denominator_bounds.min.x;
        let mut result = FormulaBox {
            advance: width,
            ..Default::default()
        };
        result.append_at(numerator, Vec2::new(numerator_x, numerator_y));
        result.append_at(denominator, Vec2::new(denominator_x, denominator_y));
        self.rule(
            &mut result,
            Rect::from_min_max(
                Vec2::new(0.0, -axis - rule_width * 0.5),
                Vec2::new(width, -axis + rule_width * 0.5),
            ),
        )?;
        Ok(result)
    }

    fn scripts(
        &mut self,
        base: &Node,
        superscript: Option<&Node>,
        subscript: Option<&Node>,
        level: Level,
        upright: bool,
        depth: usize,
    ) -> Result<FormulaBox, FormulaDiagnostic> {
        let mut result = self.node(base, level, upright, depth)?;
        let superscript = superscript
            .map(|node| self.node(node, level.script(), upright, depth))
            .transpose()?;
        let subscript = subscript
            .map(|node| self.node(node, level.script(), upright, depth))
            .transpose()?;
        let em = self.em(level);
        let base_ink = result.bounds();
        // Attach to the glyph's advance, applying only its actual italic overhang.
        // A font's ascender is a line metric, not the visible top of x/h/parentheses.
        let sup_x = result.advance.max(base_ink.max.x);
        let sub_x = result.advance;
        let mut sup_y = superscript
            .as_ref()
            .map(|sup| (-em * 0.40).min(base_ink.min.y + em * 0.28 - sup.bounds().max.y))
            .unwrap_or(0.0);
        let mut sub_y = subscript
            .as_ref()
            .map(|sub| (em * 0.22).max(base_ink.max.y - em * 0.10 - sub.bounds().min.y * 0.25))
            .unwrap_or(0.0);
        if let (Some(sup), Some(sub)) = (&superscript, &subscript) {
            let clearance = sub_y + sub.bounds().min.y - (sup_y + sup.bounds().max.y);
            let missing = (em * 0.12 - clearance).max(0.0);
            sup_y -= missing * 0.5;
            sub_y += missing * 0.5;
        }
        let mut right = result.advance;
        if let Some(sup) = superscript {
            // Remove side bearing from the attachment, without moving any visible ink left.
            let x = sup_x - sup.bounds().min.x;
            right = right.max(x + sup.advance);
            result.append_at(sup, Vec2::new(x, sup_y));
        }
        if let Some(sub) = subscript {
            let x = sub_x - sub.bounds().min.x;
            right = right.max(x + sub.advance);
            result.append_at(sub, Vec2::new(x, sub_y));
        }
        result.advance = right + em * 0.02;
        Ok(result)
    }

    fn sqrt(
        &mut self,
        body: &Node,
        level: Level,
        upright: bool,
        depth: usize,
    ) -> Result<FormulaBox, FormulaDiagnostic> {
        let body = self.node(body, level, upright, depth)?;
        let em = self.em(level);
        let body_bounds = body.bounds();
        let left = em * 0.56 - body_bounds.min.x;
        let right = left + body_bounds.max.x + em * 0.07;
        let top = body_bounds.min.y - em * 0.08;
        let bottom = body_bounds.max.y.max(em * 0.035);
        let mut result = FormulaBox {
            advance: right,
            ..Default::default()
        };
        result.append_at(body, Vec2::new(left, 0.0));
        let points = [
            Vec2::new(em * 0.025, -em * 0.12),
            Vec2::new(em * 0.14, -em * 0.20),
            Vec2::new(em * 0.27, bottom),
            Vec2::new(em * 0.48, top),
            Vec2::new(right, top),
        ];
        self.path(&mut result, &points, (em * 0.04).max(0.5))?;
        Ok(result)
    }

    fn delimited(
        &mut self,
        left: Option<char>,
        body: FormulaBox,
        right: Option<char>,
        level: Level,
    ) -> Result<FormulaBox, FormulaDiagnostic> {
        let em = self.em(level);
        let axis = em * 0.25;
        let bounds = body.bounds();
        let extent = (-bounds.min.y - axis)
            .max(bounds.max.y + axis)
            .max(em * 0.40)
            + em * 0.04;
        let top = -axis - extent;
        let bottom = -axis + extent;
        let delimiter_width = em * 0.26;
        let gap = em * 0.07;
        let left_width = left.map_or(0.0, |_| delimiter_width + gap);
        let right_width = right.map_or(0.0, |_| delimiter_width + gap);
        let body_width = bounds.width();
        let mut result = FormulaBox {
            advance: left_width + body_width + right_width,
            ..Default::default()
        };
        result.append_at(body, Vec2::new(left_width - bounds.min.x, 0.0));
        if let Some(left) = left {
            self.delimiter(&mut result, left, 0.0, delimiter_width, top, bottom, em)?;
        }
        if let Some(right) = right {
            let x = left_width + body_width + gap;
            self.delimiter(&mut result, right, x, delimiter_width, top, bottom, em)?;
        }
        Ok(result)
    }

    #[allow(clippy::too_many_arguments)]
    fn delimiter(
        &mut self,
        result: &mut FormulaBox,
        character: char,
        x: f32,
        width: f32,
        top: f32,
        bottom: f32,
        em: f32,
    ) -> Result<(), FormulaDiagnostic> {
        // Bound the exact output before constructing the small sampled contour.
        const CURVE_POINTS: usize = 33;
        let mut points = [Vec2::ZERO; CURVE_POINTS];
        let count = match character {
            '(' | ')' => {
                for (i, point) in points.iter_mut().enumerate() {
                    let t = i as f32 / (CURVE_POINTS - 1) as f32;
                    let inward = (std::f32::consts::PI * t).sin();
                    let local_x = if character == '(' {
                        width * (1.0 - inward)
                    } else {
                        width * inward
                    };
                    *point = Vec2::new(x + local_x, top + (bottom - top) * t);
                }
                CURVE_POINTS
            }
            '[' | ']' => {
                let (outer, inner) = if character == '[' {
                    (x + width, x)
                } else {
                    (x, x + width)
                };
                points[..4].copy_from_slice(&[
                    Vec2::new(outer, top),
                    Vec2::new(inner, top),
                    Vec2::new(inner, bottom),
                    Vec2::new(outer, bottom),
                ]);
                4
            }
            '|' => {
                points[0] = Vec2::new(x + width * 0.5, top);
                points[1] = Vec2::new(x + width * 0.5, bottom);
                2
            }
            '{' | '}' => {
                let height = bottom - top;
                let controls = [
                    [(1., 0.), (0.5, 0.), (0.5, 0.08), (0.5, 0.20)],
                    [(0.5, 0.20), (0.5, 0.43), (0.5, 0.5), (0., 0.5)],
                    [(0., 0.5), (0.5, 0.5), (0.5, 0.57), (0.5, 0.80)],
                    [(0.5, 0.80), (0.5, 0.92), (0.5, 1.), (1., 1.)],
                ];
                for (i, point) in points.iter_mut().enumerate() {
                    let segment = (i / 8).min(3);
                    let t = (i - segment * 8) as f32 / 8.0;
                    let controls = controls[segment].map(|(a, b)| Vec2::new(a, b));
                    let curve = cubic(controls, t);
                    let local_x = if character == '{' {
                        curve.x
                    } else {
                        1.0 - curve.x
                    };
                    *point = Vec2::new(x + local_x * width, top + curve.y * height);
                }
                CURVE_POINTS
            }
            _ => {
                return Err(diagnostic(
                    FormulaDiagnosticCode::Unsupported,
                    "Unsupported stretchy formula delimiter",
                ));
            }
        };
        self.path(result, &points[..count], (em * 0.035).max(0.5))
    }

    fn lines(
        &mut self,
        kind: LineKind,
        rows: &[[Node; 2]],
        level: Level,
        upright: bool,
        depth: usize,
    ) -> Result<FormulaBox, FormulaDiagnostic> {
        if rows.len() > self.limits.max_rows.saturating_sub(self.budget.rows) {
            return Err(budget_error());
        }
        self.budget.rows += rows.len();
        let mut prepared = Vec::with_capacity(rows.len());
        let mut first_width: f32 = 0.0;
        let mut second_width: f32 = 0.0;
        for row in rows {
            let first = self.node(&row[0], level, upright, depth)?;
            let second = self.node(&row[1], level, upright, depth)?;
            first_width = first_width.max(first.bounds().width());
            second_width = second_width.max(second.bounds().width());
            prepared.push((first, second));
        }
        let em = self.em(level);
        let gap = if kind == LineKind::Cases {
            em * 0.8
        } else {
            em * 0.20
        };
        let row_gap = em * 0.30;
        let mut result = FormulaBox {
            advance: first_width + gap + second_width,
            ..Default::default()
        };
        let mut y = 0.0;
        for (index, (first, second)) in prepared.into_iter().enumerate() {
            let a = first.bounds();
            let b = second.bounds();
            let ascent = (-a.min.y).max(-b.min.y).max(em * 0.65);
            let descent = a.max.y.max(b.max.y).max(em * 0.15);
            if index > 0 {
                y += row_gap;
            }
            y += ascent;
            let first_x = if kind == LineKind::Aligned {
                first_width - a.max.x
            } else {
                -a.min.x
            };
            result.append_at(first, Vec2::new(first_x, y));
            result.append_at(second, Vec2::new(first_width + gap - b.min.x, y));
            y += descent;
        }
        if rows.is_empty() {
            return Ok(FormulaBox::default());
        }
        // The entire environment is centered on the surrounding math axis.
        let offset = Vec2::new(0.0, -y * 0.5 - em * 0.25);
        for item in &mut result.items {
            item.translate(offset);
        }
        result.ink = result.ink.map(|ink| translated(ink, offset));
        result.paint = result.paint.map(|paint| translated(paint, offset));
        result.ascent = y * 0.5 + em * 0.25;
        result.descent = (y * 0.5 - em * 0.25).max(0.0);
        if kind == LineKind::Cases {
            self.delimited(Some('{'), result, None, level)
        } else {
            Ok(result)
        }
    }

    fn rule(&mut self, result: &mut FormulaBox, rect: Rect) -> Result<(), FormulaDiagnostic> {
        self.budget.paint(0, 0)?;
        result.include_ink(rect);
        result.include_paint(expanded(rect, self.feather * 0.5));
        result.ascent = result.ascent.max(-rect.min.y);
        result.descent = result.descent.max(rect.max.y);
        result.items.push(FormulaPaint::Rule { rect });
        Ok(())
    }

    fn path(
        &mut self,
        result: &mut FormulaBox,
        points: &[Vec2],
        width: f32,
    ) -> Result<(), FormulaDiagnostic> {
        self.budget
            .paint(points.len(), std::mem::size_of_val(points))?;
        let Some(_) = points.first() else {
            return Ok(());
        };
        for &point in points {
            if !finite(point) {
                return Err(diagnostic(
                    FormulaDiagnosticCode::Layout,
                    "Non-finite formula decoration",
                ));
            }
        }
        // Reuse the renderer's miter math. AA padding is only a final paint envelope,
        // never another structural gap when radicals or delimiters are nested.
        let ink = cell_graphics::paint::open_polyline_aa_bounds(points, width, 0.0)
            .ok_or_else(|| diagnostic(FormulaDiagnosticCode::Layout, "Invalid formula stroke"))?;
        let paint = cell_graphics::paint::open_polyline_aa_bounds(points, width, self.feather)
            .ok_or_else(|| {
                diagnostic(FormulaDiagnosticCode::Layout, "Invalid formula AA stroke")
            })?;
        result.include_ink(ink);
        result.include_paint(paint);
        result.ascent = result.ascent.max(-ink.min.y);
        result.descent = result.descent.max(ink.max.y);
        result.items.push(FormulaPaint::Path {
            points: points.to_vec(),
            width,
        });
        Ok(())
    }
}

fn math_variable(character: char) -> bool {
    character.is_ascii_alphabetic()
        || ('α'..='ω').contains(&character)
        || matches!(character, 'ϑ' | 'ϕ' | 'ϖ' | 'ϱ' | 'ϵ')
}

fn atom_class(node: &Node) -> Option<AtomClass> {
    match node {
        Node::Space(_) => None,
        Node::Atom { class, .. } => Some(*class),
        Node::Scripts { base, .. } => atom_class(base),
        Node::Upright(body) => atom_class(body),
        _ => Some(AtomClass::Ordinary),
    }
}

fn atom_spacing(left: AtomClass, right: AtomClass, compact: bool) -> f32 {
    if compact || left == AtomClass::Open || right == AtomClass::Close {
        0.0
    } else if left == AtomClass::Relation || right == AtomClass::Relation {
        5.0 / 18.0
    } else if left == AtomClass::Binary || right == AtomClass::Binary {
        4.0 / 18.0
    } else if left == AtomClass::Punctuation {
        3.0 / 18.0
    } else {
        0.0
    }
}

fn diagnostic(code: FormulaDiagnosticCode, message: &str) -> FormulaDiagnostic {
    // The parser owns precise source spans; a preparation failure describes the
    // complete expression rather than inventing offsets absent from the tree.
    FormulaDiagnostic {
        code,
        span: 0..0,
        message: message.to_owned(),
    }
}

fn budget_error() -> FormulaDiagnostic {
    diagnostic(
        FormulaDiagnosticCode::Budget,
        "Formula preparation budget exceeded",
    )
}

fn union(a: Rect, b: Rect) -> Rect {
    Rect::from_min_max(
        Vec2::new(a.min.x.min(b.min.x), a.min.y.min(b.min.y)),
        Vec2::new(a.max.x.max(b.max.x), a.max.y.max(b.max.y)),
    )
}

fn translated(rect: Rect, offset: Vec2) -> Rect {
    Rect::from_min_max(rect.min + offset, rect.max + offset)
}

fn expanded(rect: Rect, padding: f32) -> Rect {
    let padding = Vec2::new(padding, padding);
    Rect::from_min_max(rect.min - padding, rect.max + padding)
}

fn finite(point: Vec2) -> bool {
    point.x.is_finite() && point.y.is_finite()
}

fn cubic(points: [Vec2; 4], t: f32) -> Vec2 {
    let u = 1.0 - t;
    points[0] * (u * u * u)
        + points[1] * (3.0 * u * u * t)
        + points[2] * (3.0 * u * t * t)
        + points[3] * (t * t * t)
}

#[cfg(test)]
mod tests;
