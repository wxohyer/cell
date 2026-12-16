//! 公式只投影解析器给出的排版文本。程序式保留原文，避免把长变量名误解成字母乘积。
use super::{BlueprintPaint, HEADER_HEIGHT, PIN_GAP, draw_zoomed_text};
use blueprint_editor::{BlueprintNode, MathExpression, NodeProperty, NodeTemplate, PinDirection};
use eui::{MathFormula, Renderer, Widget, WidgetSurface};
use math::{Color32, Rect, Vec2};
use std::{cell::RefCell, collections::VecDeque};

const FONT_SIZE: f32 = 24.;
const TEXT_SIZE: f32 = 14.;
const PADDING: f32 = 6.;
const AUTO_MIN_WIDTH: f32 = 160.;

// 连线和命中也会在 Renderer 之外查询宽度。以逻辑字号测量，避免缩放改变节点和端点。
thread_local! {
    static MEASUREMENTS: FormulaCache = FormulaCache::default();
}

impl BlueprintPaint {
    pub(crate) const FORMULA_CHIP_WIDTH: f32 = 30.;

    pub(crate) fn formula_chip_x(label: &str) -> f32 {
        (20. + eui::widgets::widget::estimate_text_size(label, 12.).x).max(30.)
    }

    pub(super) fn formula_output_width(label: &str) -> f32 {
        eui::widgets::widget::estimate_text_size(label, 12.)
            .x
            .ceil()
    }

    // 两侧保留同宽的引脚列，鼠标移入显示数值按钮时公式不跳动。
    fn formula_margin(node: &BlueprintNode) -> f32 {
        (0..node.pin_count())
            .filter_map(|i| node.pin(i))
            .map(|pin| match pin.direction {
                PinDirection::Input => Self::formula_chip_x(&pin.label) + Self::FORMULA_CHIP_WIDTH,
                PinDirection::Output => 12. + Self::formula_output_width(&pin.label),
            })
            .fold(24., f32::max)
            .ceil()
    }

    pub(crate) fn headerless_formula(node: &BlueprintNode) -> bool {
        node.template == NodeTemplate::MathExpression
            && node.enabled
            && (node.title.is_empty() || node.title == node.template.title())
    }

    fn formula_header(node: &BlueprintNode) -> f32 {
        if Self::headerless_formula(node) {
            0.
        } else {
            HEADER_HEIGHT
        }
    }

    fn formula_metrics(node: &BlueprintNode) -> (Vec2, usize, usize) {
        let natural = match &node.property {
            NodeProperty::Text(source) => MEASUREMENTS
                .with(|cache| cache.with_display(source, |display| display.natural_size(source))),
            _ => Vec2::ZERO,
        };
        let inputs = (0..node.pin_count())
            .filter_map(|i| node.pin(i))
            .filter(|pin| pin.direction == PinDirection::Input)
            .count();
        (natural, inputs, node.pin_count() - inputs)
    }

    // 两列引脚各自对齐正文中线。最外侧的数值按钮和高分式都要留出内边距。
    fn formula_body_height(natural: Vec2, rows: usize) -> f32 {
        let pins = rows.saturating_sub(1) as f32 * PIN_GAP + 40.;
        pins.max(natural.y.ceil() + 24.).max(56.)
    }

    fn formula_width(node: &BlueprintNode, natural: Vec2, margin: f32) -> f32 {
        // 模板宽度表示自动排版，只有自定义宽度才作为作者指定的下限。
        let minimum = if node.size.x == node.template.default_size_array()[0] {
            AUTO_MIN_WIDTH
        } else {
            node.size.x
        };
        minimum.max(natural.x.ceil() + 2. * (margin + PADDING))
    }

    fn formula_layout(node: &BlueprintNode) -> (Vec2, Rect) {
        let (natural, inputs, outputs) = Self::formula_metrics(node);
        let margin = Self::formula_margin(node);
        let header = Self::formula_header(node);
        let width = Self::formula_width(node, natural, margin);
        let body = Self::formula_body_height(natural, inputs.max(outputs));
        let area = Rect::from_center_size(
            Vec2::new(width * 0.5, header + body * 0.5),
            Vec2::new(width - 2. * margin, (natural.y.ceil() + 12.).max(36.)),
        );
        (Vec2::new(width, header + body), area)
    }

    pub(super) fn formula_pin_offset(
        node: &BlueprintNode,
        direction: PinDirection,
        index: f32,
    ) -> Vec2 {
        let (natural, inputs, outputs) = Self::formula_metrics(node);
        let (x, count) = match direction {
            PinDirection::Input => (0., inputs),
            PinDirection::Output => (
                Self::formula_width(node, natural, Self::formula_margin(node)),
                outputs,
            ),
        };
        let center = Self::formula_header(node)
            + Self::formula_body_height(natural, inputs.max(outputs)) * 0.5;
        Vec2::new(
            x,
            center + (index - count.saturating_sub(1) as f32 * 0.5) * PIN_GAP,
        )
    }

    /// 公式保留作者指定的最小宽度，高度随内容收放，不回写作者图。
    pub(crate) fn projected_size(node: &BlueprintNode) -> Vec2 {
        if node.template == NodeTemplate::MathExpression {
            Self::formula_layout(node).0
        } else {
            node.size
        }
    }

    pub(super) fn formula_rect(node: &BlueprintNode) -> Rect {
        Self::formula_layout(node).1
    }
}

/// 在一个画布内按完整源码共享少量排版结果。字体目录变更由 MathFormula 自身失效。
#[derive(Default)]
pub(crate) struct FormulaCache(RefCell<VecDeque<(String, FormulaDisplay)>>);

impl FormulaCache {
    pub(crate) fn draw(
        &self,
        renderer: &mut Renderer,
        source: &str,
        rect: Rect,
        color: Color32,
        scale: f32,
    ) {
        self.with_display(source, |display| {
            display.draw(renderer, source, rect, color, scale)
        });
    }

    fn with_display<T>(&self, source: &str, use_display: impl FnOnce(&FormulaDisplay) -> T) -> T {
        let mut entries = self.0.borrow_mut();
        let index = entries
            .iter()
            .position(|(key, _)| key == source)
            .unwrap_or_else(|| {
                if entries.len() == 64 {
                    entries.pop_front();
                }
                let expression = MathExpression::parse(source).ok();
                entries.push_back((source.to_owned(), FormulaDisplay::new(expression.as_ref())));
                entries.len() - 1
            });
        use_display(&entries[index].1)
    }
}

struct FormulaDisplay(RefCell<Option<MathFormula>>);

impl FormulaDisplay {
    pub(crate) fn new(expression: Option<&MathExpression>) -> Self {
        Self(RefCell::new(
            expression
                .and_then(MathExpression::equation_latex)
                .map(MathFormula::new),
        ))
    }

    fn natural_size(&self, source: &str) -> Vec2 {
        if let Some(formula) = self.0.borrow_mut().as_mut() {
            if formula.style().font_size != FONT_SIZE {
                let mut style = formula.style().clone();
                style.font_size = FONT_SIZE;
                formula.set_style(style).expect("formula font size");
            }
            let size = formula.preferred_size();
            if formula.formula_metrics().is_some() && size.x > 0. && size.y > 0. {
                return size;
            }
        }
        eui::widgets::widget::estimate_text_size(source, TEXT_SIZE)
    }

    pub(crate) fn draw(
        &self,
        renderer: &mut Renderer,
        source: &str,
        rect: Rect,
        color: Color32,
        scale: f32,
    ) {
        let inset = Vec2::new(PADDING, 4.) * scale;
        let content = Rect::from_min_max(rect.min + inset, rect.max - inset);
        if content.width() <= 0. || content.height() <= 0. || scale <= 0. {
            return;
        }
        if let Some(formula) = self.0.borrow_mut().as_mut() {
            // 与节点文字一样只用离散字号，连续缩放不创建无限多种字形。
            let lod = scale.log2().round().exp2().clamp(0.5, 4.);
            let lod = renderer.zoom_text_lod(FONT_SIZE, lod);
            let mut style = formula.style().clone();
            style.color = color;
            style.font_size = FONT_SIZE * lod;
            formula.set_style(style).expect("bounded formula font size");
            let size = formula.preferred_size();
            if formula.formula_metrics().is_some() && size.x > 0. && size.y > 0. {
                let fit = (scale / lod)
                    .min(content.width() / size.x)
                    .min(content.height() / size.y);
                let origin = (rect.min + rect.max - size * fit) * 0.5;
                formula.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, size));
                if renderer
                    .render_scaled_translated_clipped(content, origin, fit, |r| {
                        formula.render(r);
                    })
                    .is_ok()
                {
                    return;
                }
            }
        }
        let text = eui::widgets::widget::estimate_text_size(source, TEXT_SIZE);
        renderer.push_clip(content);
        draw_zoomed_text(
            renderer,
            (rect.min + rect.max - text * scale) * 0.5,
            source,
            color,
            TEXT_SIZE,
            scale,
            None,
        );
        renderer.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn math_expression_fits_natural_width_and_stays_centered_at_every_zoom() {
        let mut graph = blueprint_editor::BlueprintEditor::new();
        let id = graph.add_node(NodeTemplate::MathExpression, Vec2::new(45., 15.));
        let node = graph.node_mut(id).unwrap();
        let authored = node.size;
        assert!(BlueprintPaint::projected_size(node).x < authored.x);
        assert!(BlueprintPaint::projected_size(node).y < authored.y);
        for source in [
            "y=a+b+a+b+a+b+a+b+a+b",
            "sin(myVariable) * 2 + cos(myVariable) * 3",
        ] {
            let expression = MathExpression::parse(source).unwrap();
            let width = FormulaDisplay::new(Some(&expression))
                .natural_size(source)
                .x;
            node.property = NodeProperty::Text(source.into());
            let size = BlueprintPaint::projected_size(node);
            assert!(size.x > authored.x);
            for scale in [0.25, 1., 2.] {
                let origin = Vec2::new(18., 73.);
                let area = BlueprintPaint::value_rect(node, node.position, origin, scale).unwrap();
                let center = origin + (node.position + size * 0.5) * scale;
                assert!(((area.min + area.max) * 0.5 - center).length() < 0.001);
                assert!(area.width() >= (width + 2. * PADDING) * scale - 0.001);
            }
            assert_eq!(node.size, authored);
        }
    }

    #[test]
    fn math_expression_short_comparison_is_compact_and_respects_manual_width() {
        let mut graph = blueprint_editor::BlueprintEditor::new();
        let id = graph.add_node(NodeTemplate::MathExpression, Vec2::ZERO);
        let node = graph.node_mut(id).unwrap();
        node.property = NodeProperty::Text("x<0".into());
        node.dynamic_pins = MathExpression::parse("x<0").unwrap().pin_definitions();
        let size = BlueprintPaint::projected_size(node);
        assert!((160.0..=172.0).contains(&size.x));
        let area = BlueprintPaint::formula_rect(node);
        assert!(
            area.min.x >= BlueprintPaint::formula_chip_x("x") + BlueprintPaint::FORMULA_CHIP_WIDTH
        );
        assert_eq!(BlueprintPaint::pin_offset(node, 1).unwrap().x, size.x);
        node.size.x = 230.;
        assert_eq!(BlueprintPaint::projected_size(node).x, 230.);
    }

    #[test]
    fn math_expression_centers_each_pin_column_and_grows_for_tall_content() {
        let mut graph = blueprint_editor::BlueprintEditor::new();
        let id = graph.add_node(NodeTemplate::MathExpression, Vec2::ZERO);
        let node = graph.node_mut(id).unwrap();
        let authored = node.size;
        let mut heights = Vec::new();
        for source in [
            "y=2",
            "y=x",
            "y=a+b",
            "y=ax^2+bx+c",
            r"y=\frac{1}{\sqrt{x}}",
        ] {
            let expression = MathExpression::parse(source).unwrap();
            node.property = NodeProperty::Text(source.into());
            node.dynamic_pins = expression.pin_definitions();
            let size = BlueprintPaint::projected_size(node);
            let area = BlueprintPaint::formula_rect(node);
            let natural = FormulaDisplay::new(Some(&expression)).natural_size(source);
            assert!(area.height() >= natural.y + 8.);
            assert!(area.min.y >= 6. && area.max.y <= size.y - 6.);
            let output = node.pin_count() - 1;
            assert_eq!(
                BlueprintPaint::pin_offset(node, output),
                Some(Vec2::new(size.x, size.y * 0.5))
            );
            for i in 0..output {
                let pin = BlueprintPaint::pin_offset(node, i).unwrap();
                let mirror = BlueprintPaint::pin_offset(node, output - 1 - i).unwrap();
                assert_eq!(pin.x, 0.);
                assert_eq!(pin.y + mirror.y, size.y);
                assert!(pin.y >= 20. && pin.y <= size.y - 20.);
                if i > 0 {
                    assert_eq!(
                        pin.y - BlueprintPaint::pin_offset(node, i - 1).unwrap().y,
                        PIN_GAP
                    );
                }
            }
            heights.push(size.y);
        }
        assert!(heights[3] > heights[2]);
        assert!(heights[4] > heights[1]);
        assert_eq!(node.size, authored);
    }

    #[test]
    fn math_expression_keeps_custom_titles_and_disabled_status_above_the_body() {
        let mut graph = blueprint_editor::BlueprintEditor::new();
        let id = graph.add_node(NodeTemplate::MathExpression, Vec2::ZERO);
        let node = graph.node_mut(id).unwrap();
        let size = BlueprintPaint::projected_size(node);
        let area = BlueprintPaint::formula_rect(node);
        let pin = BlueprintPaint::pin_offset(node, 2).unwrap();
        assert!(!BlueprintPaint::has_standard_header(node));
        for (title, enabled) in [("合计", true), (node.template.title(), false)] {
            node.title = title.into();
            node.enabled = enabled;
            assert!(BlueprintPaint::has_standard_header(node));
            assert_eq!(
                BlueprintPaint::projected_size(node).y,
                size.y + HEADER_HEIGHT
            );
            assert_eq!(
                BlueprintPaint::formula_rect(node).min.y,
                area.min.y + HEADER_HEIGHT
            );
            assert_eq!(
                BlueprintPaint::pin_offset(node, 2).unwrap().y,
                pin.y + HEADER_HEIGHT
            );
        }
    }

    #[test]
    fn math_expression_layout_uses_math_glyphs_and_stays_in_the_scaled_slot() {
        let mut atlas = eui::FontAtlas::default();
        for source in [
            "y=ax^2+bx+c",
            "y=a(x-h)^2+k",
            "y=a(x-x_1)(x-x_2)",
            r"y=\frac{\sin x}{\sqrt{x}}",
        ] {
            let expression = MathExpression::parse(source).unwrap();
            let display = FormulaDisplay::new(Some(&expression));
            for scale in [0.1, 0.69, 1., 1.5, 8.] {
                let min = Vec2::new(43., 51.);
                let rect = Rect::from_min_max(min, min + Vec2::new(260., 84.) * scale);
                let mut r = Renderer::new(&mut atlas, None);
                display.draw(&mut r, source, rect, Color32::white(), scale);
                let mesh = r.into_mesh();
                let formula = display.0.borrow();
                let widget = formula.as_ref().unwrap();
                assert_eq!(
                    widget.status(),
                    eui::MathFormulaStatus::Ready,
                    "{source}: {:?}",
                    widget.diagnostic()
                );
                assert!(!mesh.glyphs.is_empty(), "{source} @ {scale}");
                assert!(atlas.last_error().is_none());
                for glyph in &mesh.glyphs {
                    assert!(glyph.clip_min.x >= rect.min.x && glyph.clip_min.y >= rect.min.y);
                    assert!(glyph.clip_max.x <= rect.max.x && glyph.clip_max.y <= rect.max.y);
                }
                if source.contains("frac") {
                    assert!(!mesh.vertices.is_empty(), "分数线和根号必须绘制");
                }
            }
        }
        let program = MathExpression::parse("sin(myVar) * 2").unwrap();
        assert!(FormulaDisplay::new(Some(&program)).0.borrow().is_none());
    }
}
