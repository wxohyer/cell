//! 复用 Scene 共享字体图集、具有明确资源上限的轻量 LaTeX 数学公式。
use crate::widgets::widget::WidgetSurface;
use super::widget::text_measure::with_font_measurement_service;
use crate::{
    font::{
        FontFamilyList, FontRequest, LogicalMeasurementService, MeasurementStamp, TextLayoutOptions,
    },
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

/// 指定公式在控件可用宽度内的水平对齐方式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MathFormulaAlign {
    #[default]
    Start,
    Center,
    End,
}
/// 报告公式为空、尚未准备、已就绪或准备失败的显示状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathFormulaStatus {
    Empty,
    Unprepared,
    Ready,
    Error,
}
/// 配置公式文字颜色、字号、字体族与水平对齐。
#[derive(Clone, Debug, PartialEq)]
pub struct MathFormulaStyle {
    pub color: Color32,
    pub font_size: f32,
    pub font_families: Option<FontFamilyList>,
    pub align: MathFormulaAlign,
}
impl MathFormulaStyle {
    /// 从主题解析公式文字的默认视觉参数，不修改控件状态。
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
/// 按字体测量标记缓存已准备公式或内容诊断，避免重复解析与测量。
struct PreparedCache {
    stamp: MeasurementStamp,
    result: Result<Rc<PreparedFormula>, FormulaDiagnostic>,
}
/// 仅显示公式并管理准备缓存；源码编辑由嵌入应用的命令系统负责。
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
    /// 按默认主题创建公式并立即执行有界解析，像素准备留到正式绘制路径。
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
    /// 静默解析新源码；超预算时不保留全文，更新诊断并清空布局准备缓存。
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
    /// 记录绑定类型错误并清空源码及布局缓存，不将非文本值隐式转为公式。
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
    /// 切换 display/text 数学排版样式，变化时清空准备缓存并请求布局。
    pub fn set_math_style(&mut self, value: MathStyle) {
        if self.math_style != value {
            self.math_style = value;
            self.invalidate_layout();
        }
    }
    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &MathFormulaStyle {
        &self.style
    }
    /// 先校验字号为 8..128 内有限值，再采用显式样式；校验失败不修改控件。
    pub fn set_style(&mut self, style: MathFormulaStyle) -> Result<(), FormulaDiagnostic> {
        validate_style(&style)?;
        self.theme_managed = false;
        self.declarative_managed = false;
        self.apply_style(style);
        Ok(())
    }
    /// 设置可选无障碍描述，超过 512 字节时拒绝且保留旧值；变化仅请求绘制。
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
    /// 优先返回源码解析诊断，其次返回当前准备失败信息。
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
    /// 综合源码、解析及准备缓存返回当前显示状态。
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
    /// 最近一次成功准备后的自然逻辑尺寸与基线。
    pub fn formula_metrics(&self) -> Option<(Vec2, f32)> {
        // 逻辑测量可能成功，但首次绘制仍可能被图集拒绝；
        // 不将该失败候选作为已就绪几何对外提供。
        if self.preparation_error.borrow().is_some() {
            return None;
        }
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
    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: MathFormulaStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_style(style);
    }
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
    fn prepare(
        &self,
        service: &LogicalMeasurementService,
    ) -> Option<Result<Rc<PreparedFormula>, FormulaDiagnostic>> {
        if service.is_empty() {
            return None;
        }
        let stamp = service.measurement_stamp();
        if let Some(c) = self.cache.borrow().as_ref() {
            if c.stamp == stamp
                && c.result
                    .as_ref()
                    .map_or(true, |prepared| prepared.is_reusable())
            {
                return Some(c.result.clone());
            }
        }
        let result = validate_style(&self.style).and_then(|()| {
            let node = self.tree.as_ref().map_err(Clone::clone)?;
            prepare_formula(
                node,
                service,
                &FontRequest {
                    families: self.style.font_families.clone(),
                    ..Default::default()
                },
                self.style.font_size,
                self.math_style,
            )
            .map(Rc::new)
        });
        // 图集的临时失败必须在后续尝试中重新进入 Host 失败协议，
        // 不能被缓存为内容错误。
        if service.last_error().is_some() {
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
        with_font_measurement_service(|service| match self.prepare(service) {
            Some(Ok(p)) => p.size,
            Some(Err(_)) => Vec2::new(self.style.font_size * 4.0, self.style.font_size * 1.5),
            None => Vec2::ZERO,
        })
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
    fn layout(&mut self, origin: Vec2, _max_size: Vec2) {
        let size = self.desired();
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn bounds(&self) -> Rect {
        self.bounds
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
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }
    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_style(MathFormulaStyle::from_theme(theme));
        }
    }
    fn render(&self, renderer: &mut Renderer) {
        let service = renderer.formula_font_atlas().measurement_service();
        let prepared = self.prepare(&service);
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
                let mut painted = true;
                for item in &prepared.items {
                    match item {
                        FormulaPaint::Text {
                            measured,
                            origin: offset,
                        } => {
                            if renderer
                                .draw_measured_text(measured, origin + *offset, self.style.color)
                                .is_err()
                            {
                                // 为下次尝试保留已测量公式；
                                // Host 仍从图集收到本次绘制失败，
                                // Renderer 拒绝整个候选网格。
                                painted = false;
                                *self.preparation_error.borrow_mut() = Some(diagnostic(
                                    FormulaDiagnosticCode::Layout,
                                    "Formula glyph preparation failed",
                                ));
                                break;
                            }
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
                if painted && renderer.formula_font_atlas().last_error().is_none() {
                    self.preparation_error.borrow_mut().take();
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
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            hit_test_visible: false,
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for MathFormula {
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
}

impl crate::widgets::widget::WidgetSurface for MathFormula {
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
}

#[cfg(test)]
mod tests {
    use crate::widgets::widget::WidgetSurface;
    use super::*;
    use crate::{FontAtlas, FontAtlasLimits, FontManager};

    fn draw(formula: &MathFormula, atlas: &mut FontAtlas) -> cell_graphics::UiMesh {
        let mut renderer = Renderer::new(atlas, None);
        formula.render(&mut renderer);
        renderer.into_mesh()
    }

    #[test]
    fn measurement_succeeds_without_pixels_then_paint_failure_retries_same_formula() {
        let mut formula = MathFormula::new("xyz");
        formula.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(500.0, 250.0)));
        let mut atlas = FontAtlas::with_manager(FontManager::new());
        atlas
            .set_limits(FontAtlasLimits {
                max_glyphs: 1,
                ..Default::default()
            })
            .unwrap();
        let version = atlas.texture_version();
        let pixels = atlas.texture_data().to_vec();
        let rasterizations = atlas.glyph_rasterizations();
        let logical = formula
            .prepare(&mut atlas.measurement_service())
            .unwrap()
            .unwrap();
        assert!(logical.size.x > 0.0);
        assert_eq!(atlas.texture_version(), version);
        assert_eq!(atlas.texture_data(), pixels);
        assert_eq!(atlas.glyph_rasterizations(), rasterizations);
        assert!(atlas.last_error().is_none());
        assert_eq!(formula.status(), MathFormulaStatus::Ready);
        assert!(formula.formula_metrics().is_some());

        for _ in 0..2 {
            let mesh = draw(&formula, &mut atlas);
            assert!(mesh.glyphs.is_empty());
            assert!(mesh.vertices.is_empty());
            assert!(atlas.take_error().is_some());
            assert_eq!(formula.status(), MathFormulaStatus::Error);
            assert!(formula.formula_metrics().is_none());
            let retry = formula
                .prepare(&mut atlas.measurement_service())
                .unwrap()
                .unwrap();
            assert!(Rc::ptr_eq(&logical, &retry));
            // 缓存命中成功不能掩盖绘制失败。
            assert_eq!(formula.status(), MathFormulaStatus::Error);
            assert!(formula.formula_metrics().is_none());
        }

        atlas.set_limits(FontAtlasLimits::default()).unwrap();
        assert!(!draw(&formula, &mut atlas).glyphs.is_empty());
        assert_eq!(formula.status(), MathFormulaStatus::Ready);
        assert!(formula.formula_metrics().is_some());
        assert!(atlas.last_error().is_none());
        assert!(Rc::ptr_eq(
            &logical,
            &formula
                .prepare(&mut atlas.measurement_service())
                .unwrap()
                .unwrap(),
        ));
    }

    #[test]
    fn formula_measures_from_scene_service_while_renderer_borrows_atlas() {
        use super::super::widget::text_measure::with_font_measurement_context;

        let mut formula = MathFormula::new(r"\frac{x^2}{1+x}");
        formula.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(500.0, 250.0)));
        let atlas = Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        with_font_measurement_context(&atlas, || {
            let mut atlas = atlas.borrow_mut();
            let version = atlas.texture_version();
            let rasterizations = atlas.glyph_rasterizations();
            let mut renderer = Renderer::new(&mut atlas, None);
            let size = formula.preferred_size();
            assert!(size.x > 0.0 && size.y > 0.0);
            let logical = formula
                .cache
                .borrow()
                .as_ref()
                .unwrap()
                .result
                .clone()
                .unwrap();
            assert_eq!(renderer.formula_font_atlas().texture_version(), version);
            assert_eq!(
                renderer.formula_font_atlas().glyph_rasterizations(),
                rasterizations
            );
            formula.render(&mut renderer);
            assert!(!renderer.into_mesh().glyphs.is_empty());
            assert_eq!(formula.formula_metrics().unwrap().0, size);
            assert!(Rc::ptr_eq(
                &logical,
                &formula
                    .cache
                    .borrow()
                    .as_ref()
                    .unwrap()
                    .result
                    .clone()
                    .unwrap(),
            ));
            assert!(atlas.last_error().is_none());
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn transient_formula_source_recovers_without_changing_measurement_stamp() {
        use crate::font::FontSourceRecoveryFixture;

        let fixture = FontSourceRecoveryFixture::new("formula-same-stamp-recovery");
        let mut formula = MathFormula::new(r"\frac{111}{111}");
        let mut style = formula.style().clone();
        style.font_size = 24.0;
        style.font_families = Some(FontSourceRecoveryFixture::families());
        formula.set_style(style).unwrap();
        formula.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(500.0, 250.0)));
        let mut atlas = FontAtlas::with_manager(fixture.manager.clone());
        let service = atlas.measurement_service();
        let stamp = service.measurement_stamp();
        let version = atlas.texture_version();
        let rasterizations = atlas.glyph_rasterizations();

        fixture.hide();
        let degraded = formula.prepare(&service).unwrap().unwrap();
        assert!(!degraded.is_reusable());
        assert!(degraded.items.iter().any(|item| {
            match item {
                FormulaPaint::Text { measured, .. } => measured
                    .source_diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.source == fixture.primary_source),
                _ => false,
            }
        }));
        assert_eq!(formula.status(), MathFormulaStatus::Ready);
        assert!(formula.formula_metrics().is_some());
        assert!(
            service.last_error().is_none(),
            "fallback remains renderable"
        );
        let retried = formula.prepare(&service).unwrap().unwrap();
        assert!(!Rc::ptr_eq(&degraded, &retried));
        assert!(!retried.is_reusable());
        assert_eq!(retried.size, degraded.size);
        assert_eq!(service.measurement_stamp(), stamp);

        // 将原 inode 移回不会改变来源身份或目录／DPR 标记，
        // 公式持有者仍必须重新测量。
        fixture.restore();
        let recovered = formula.prepare(&service).unwrap().unwrap();
        assert_eq!(service.measurement_stamp(), stamp);
        assert!(!Rc::ptr_eq(&retried, &recovered));
        assert!(recovered.is_reusable());
        for item in &recovered.items {
            if let FormulaPaint::Text { measured, .. } = item {
                assert!(measured.source_diagnostics.is_empty());
            }
        }
        assert!(
            (recovered.size.x - degraded.size.x).abs() > 0.01,
            "original monospace digits must replace the narrower fallback digits"
        );
        assert!(Rc::ptr_eq(
            &recovered,
            &formula.prepare(&service).unwrap().unwrap(),
        ));
        assert_eq!(atlas.texture_version(), version);
        assert_eq!(atlas.glyph_rasterizations(), rasterizations);
        assert!(!draw(&formula, &mut atlas).glyphs.is_empty());
        assert_eq!(formula.status(), MathFormulaStatus::Ready);
        assert_eq!(formula.formula_metrics().unwrap().0, recovered.size);
        assert!(atlas.last_error().is_none());
    }

    #[test]
    fn pixels_can_retire_without_relayout_but_dpr_catalog_and_context_cannot() {
        let mut formula = MathFormula::new(r"\frac{x^2}{1+x}");
        formula.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(500.0, 250.0)));
        let mut atlas = FontAtlas::with_manager(FontManager::new());
        let first = formula
            .prepare(&mut atlas.measurement_service())
            .unwrap()
            .unwrap();
        assert!(!draw(&formula, &mut atlas).glyphs.is_empty());
        atlas.trim_glyph_cache();
        let trimmed = formula
            .prepare(&mut atlas.measurement_service())
            .unwrap()
            .unwrap();
        assert!(Rc::ptr_eq(&first, &trimmed));
        assert!(!draw(&formula, &mut atlas).glyphs.is_empty());

        atlas.set_scale_factor(1.5);
        let scaled = formula
            .prepare(&mut atlas.measurement_service())
            .unwrap()
            .unwrap();
        assert!(!Rc::ptr_eq(&first, &scaled));
        let _ = atlas.font_manager_mut();
        let changed_catalog = formula
            .prepare(&mut atlas.measurement_service())
            .unwrap()
            .unwrap();
        assert!(!Rc::ptr_eq(&scaled, &changed_catalog));
        let mut other = FontAtlas::with_manager(FontManager::new());
        let foreign_context = formula
            .prepare(&mut other.measurement_service())
            .unwrap()
            .unwrap();
        assert!(!Rc::ptr_eq(&changed_catalog, &foreign_context));
    }
}
