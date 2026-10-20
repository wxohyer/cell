//! Lightweight, bounded LaTeX mathematics using the shared Scene font atlas.
use super::widget::text_measure::with_active_font_atlas;
use crate::{
    font::{FontAtlas, FontFamilyList, FontRequest, TextLayoutOptions, translate_text_layout},
    formula::{
        FormulaDiagnostic, FormulaDiagnosticCode, FormulaLimits, MathStyle, Node,
        layout::{FormulaPaint, PreparedFormula, prepare_formula},
        parse_formula_source,
    },
    renderer::{Renderer, StrokeStyle},
    style::Theme,
    widgets::widget::{SemanticsRole, Widget, WidgetId, WidgetInvalidation, WidgetSemantics},
};
use math::{Color32, Rect, Vec2};
use std::{any::Any, cell::RefCell, rc::Rc};
use uuid::Uuid;

pub const MATH_FORMULA_MIN_FONT_SIZE: f32 = 8.0;
pub const MATH_FORMULA_MAX_FONT_SIZE: f32 = 128.0;
pub const MATH_FORMULA_MAX_SEMANTICS_LABEL_BYTES: usize = 512;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MathFormulaAlign {
    #[default]
    Start,
    Center,
    End,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathFormulaStatus {
    Empty,
    Unprepared,
    Ready,
    Error,
}
#[derive(Clone, Debug, PartialEq)]
pub struct MathFormulaStyle {
    pub color: Color32,
    pub font_size: f32,
    pub font_families: Option<FontFamilyList>,
    pub align: MathFormulaAlign,
}
impl MathFormulaStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            color: theme.palette.text,
            font_size: theme.typography.text.font_size,
            font_families: None,
            align: MathFormulaAlign::Start,
        }
    }
}
impl Default for MathFormulaStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}
struct PreparedCache {
    stamp: (Uuid, u64, u32),
    result: Result<Rc<PreparedFormula>, FormulaDiagnostic>,
}
/// A display-only formula. Source edits belong to the embedding application's command system.
pub struct MathFormula {
    id: WidgetId,
    text: Option<String>,
    input_len: usize,
    invalid_type: bool,
    tree: Result<Node, FormulaDiagnostic>,
    math_style: MathStyle,
    semantics_label: Option<String>,
    style: MathFormulaStyle,
    theme_managed: bool,
    declarative_managed: bool,
    bounds: Rect,
    cache: RefCell<Option<PreparedCache>>,
    preparation_error: RefCell<Option<FormulaDiagnostic>>,
    dirty: bool,
    layout_dirty: bool,
}
impl MathFormula {
    pub fn new(text: impl AsRef<str>) -> Self {
        let mut result = Self {
            id: Uuid::new_v4(),
            text: Some(String::new()),
            input_len: 0,
            invalid_type: false,
            tree: parse_formula_source("", FormulaLimits::default()),
            math_style: MathStyle::Display,
            semantics_label: None,
            style: MathFormulaStyle::default(),
            theme_managed: true,
            declarative_managed: false,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            cache: RefCell::new(None),
            preparation_error: RefCell::new(None),
            dirty: true,
            layout_dirty: true,
        };
        result.set_text(text);
        result
    }
    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }
    pub fn set_text(&mut self, text: impl AsRef<str>) {
        let text = text.as_ref();
        if self.text_matches(text) {
            return;
        }
        self.invalid_type = false;
        self.input_len = text.len();
        self.tree = parse_formula_source(text, FormulaLimits::default());
        self.text =
            (text.len() <= FormulaLimits::default().max_source_bytes).then(|| text.to_owned());
        self.invalidate_layout();
    }
    pub(crate) fn text_matches(&self, text: &str) -> bool {
        !self.invalid_type
            && match &self.text {
                Some(current) => current == text,
                None => {
                    text.len() > FormulaLimits::default().max_source_bytes
                        && text.len() == self.input_len
                }
            }
    }
    pub(crate) fn invalid_text_type(&self) -> bool {
        self.invalid_type
    }
    pub(crate) fn set_invalid_text_type(&mut self) {
        if self.invalid_type {
            return;
        }
        self.invalid_type = true;
        self.text = None;
        self.input_len = 0;
        self.tree = Err(diagnostic(
            FormulaDiagnosticCode::Unsupported,
            "formula binding requires Text",
        ));
        self.invalidate_layout();
    }
    pub fn math_style(&self) -> MathStyle {
        self.math_style
    }
    pub fn set_math_style(&mut self, value: MathStyle) {
        if self.math_style != value {
            self.math_style = value;
            self.invalidate_layout();
        }
    }
    pub fn style(&self) -> &MathFormulaStyle {
        &self.style
    }
    pub fn set_style(&mut self, style: MathFormulaStyle) -> Result<(), FormulaDiagnostic> {
        validate_style(&style)?;
        self.theme_managed = false;
        self.declarative_managed = false;
        self.apply_style(style);
        Ok(())
    }
    pub fn set_semantics_label(&mut self, label: Option<String>) -> Result<(), FormulaDiagnostic> {
        if label
            .as_ref()
            .is_some_and(|s| s.len() > MATH_FORMULA_MAX_SEMANTICS_LABEL_BYTES)
        {
            return Err(diagnostic(
                FormulaDiagnosticCode::Budget,
                "formula semantics label exceeds 512 bytes",
            ));
        }
        if self.semantics_label != label {
            self.semantics_label = label;
            self.dirty = true;
        }
        Ok(())
    }
    pub fn diagnostic(&self) -> Option<FormulaDiagnostic> {
        if let Err(e) = &self.tree {
            return Some(e.clone());
        }
        self.cache
            .borrow()
            .as_ref()
            .and_then(|c| c.result.as_ref().err().cloned())
            .or_else(|| self.preparation_error.borrow().clone())
    }
    pub fn status(&self) -> MathFormulaStatus {
        if self.diagnostic().is_some() {
            MathFormulaStatus::Error
        } else if self.text.as_deref() == Some("") {
            MathFormulaStatus::Empty
        } else if self.cache.borrow().is_some() {
            MathFormulaStatus::Ready
        } else {
            MathFormulaStatus::Unprepared
        }
    }
    /// Natural logical dimensions and baseline after the most recent successful preparation.
    pub fn formula_metrics(&self) -> Option<(Vec2, f32)> {
        self.cache
            .borrow()
            .as_ref()
            .and_then(|c| c.result.as_ref().ok().map(|p| (p.size, p.baseline)))
    }
    fn invalidate_layout(&mut self) {
        self.cache.get_mut().take();
        self.preparation_error.get_mut().take();
        self.dirty = true;
        self.layout_dirty = true;
    }
    fn apply_style(&mut self, style: MathFormulaStyle) {
        if self.style == style {
            return;
        }
        let layout = self.style.font_size != style.font_size
            || self.style.font_families != style.font_families;
        self.style = style;
        if layout {
            self.invalidate_layout();
        } else {
            self.dirty = true;
        }
    }
    pub(crate) fn set_declarative_style(&mut self, style: MathFormulaStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_style(style);
    }
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
    fn prepare(
        &self,
        atlas: &mut FontAtlas,
    ) -> Option<Result<Rc<PreparedFormula>, FormulaDiagnostic>> {
        if atlas.font_manager().database().is_empty() {
            return None;
        }
        let stamp = atlas.formula_metrics_stamp();
        if let Some(c) = self.cache.borrow().as_ref() {
            if c.stamp == stamp {
                return Some(c.result.clone());
            }
        }
        let result = validate_style(&self.style).and_then(|()| {
            let node = self.tree.as_ref().map_err(Clone::clone)?;
            prepare_formula(
                node,
                atlas,
                &FontRequest {
                    families: self.style.font_families.clone(),
                    ..Default::default()
                },
                self.style.font_size,
                self.math_style,
            )
            .map(Rc::new)
        });
        // Transient atlas failures must re-enter the Host's failure protocol on
        // subsequent attempts, rather than becoming a cached content error.
        if atlas.last_error().is_some() {
            self.cache.borrow_mut().take();
            *self.preparation_error.borrow_mut() = result.as_ref().err().cloned();
        } else {
            self.preparation_error.borrow_mut().take();
            *self.cache.borrow_mut() = Some(PreparedCache {
                stamp,
                result: result.clone(),
            });
        }
        Some(result)
    }
    fn desired(&self) -> Vec2 {
        with_active_font_atlas(|atlas| match self.prepare(atlas) {
            Some(Ok(p)) => p.size,
            Some(Err(_)) => Vec2::new(self.style.font_size * 4.0, self.style.font_size * 1.5),
            None => Vec2::ZERO,
        })
        .unwrap_or_else(|| self.formula_metrics().map(|m| m.0).unwrap_or(Vec2::ZERO))
    }
}
fn diagnostic(code: FormulaDiagnosticCode, message: &str) -> FormulaDiagnostic {
    FormulaDiagnostic {
        code,
        span: 0..0,
        message: message.to_owned(),
    }
}
fn validate_style(s: &MathFormulaStyle) -> Result<(), FormulaDiagnostic> {
    if !s.font_size.is_finite()
        || !(MATH_FORMULA_MIN_FONT_SIZE..=MATH_FORMULA_MAX_FONT_SIZE).contains(&s.font_size)
    {
        return Err(diagnostic(
            FormulaDiagnosticCode::Layout,
            "formula font size must be within 8..128",
        ));
    }
    Ok(())
}
impl Widget for MathFormula {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        self.desired()
    }
    fn layout_support(&self) -> crate::layout::LayoutSupport {
        crate::layout::LayoutSupport::Slot
    }
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        if input.validate().is_err() {
            return Vec2::ZERO;
        }
        let mut size = input.constraints.constrain(self.desired());
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        size
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
    }
    fn layout(&mut self, origin: Vec2, _max_size: Vec2) {
        let size = self.desired();
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn hit_test_visible(&self) -> bool {
        false
    }
    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }
    fn is_dirty(&self) -> bool {
        self.dirty
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }
    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_style(MathFormulaStyle::from_theme(theme));
        }
    }
    fn semantics(&self) -> WidgetSemantics {
        let label = if let Some(label) = &self.semantics_label {
            label.clone()
        } else if let Some(error) = self.diagnostic() {
            format!("公式错误: {}", error.message)
        } else {
            self.text
                .as_deref()
                .unwrap_or("公式错误")
                .chars()
                .take(256)
                .collect()
        };
        WidgetSemantics::with_role(SemanticsRole::Text).with_label(label)
    }
    fn render(&self, renderer: &mut Renderer) {
        let prepared = self.prepare(renderer.formula_font_atlas());
        renderer.push_clip(self.bounds);
        match prepared {
            Some(Ok(prepared)) => {
                let extra = (self.bounds.width() - prepared.size.x).max(0.0);
                let x = match self.style.align {
                    MathFormulaAlign::Start => 0.0,
                    MathFormulaAlign::Center => extra * 0.5,
                    MathFormulaAlign::End => extra,
                };
                let origin = self.bounds.min + Vec2::new(x, 0.0);
                for item in &prepared.items {
                    match item {
                        FormulaPaint::Text {
                            layout,
                            origin: offset,
                        } => {
                            let translated = translate_text_layout(layout, origin + *offset);
                            let _ = renderer.draw_text_layout(&translated, self.style.color);
                        }
                        FormulaPaint::Rule { rect } => renderer.draw_rect(
                            Rect::from_min_max(rect.min + origin, rect.max + origin),
                            Some(self.style.color),
                            None,
                        ),
                        FormulaPaint::Path { points, width } => {
                            let points: Vec<_> = points.iter().map(|p| *p + origin).collect();
                            renderer.draw_polyline_aa(
                                &points,
                                StrokeStyle {
                                    color: self.style.color,
                                    width: *width,
                                },
                            );
                        }
                    }
                }
            }
            Some(Err(_)) if renderer.formula_font_atlas().last_error().is_some() => {}
            Some(Err(_)) => {
                renderer.draw_text_with_request_and_options(
                    self.bounds.min,
                    "公式错误",
                    self.style.color,
                    self.style.font_size,
                    TextLayoutOptions::default(),
                    &FontRequest::default(),
                );
            }
            None => {}
        }
        renderer.pop_clip();
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
