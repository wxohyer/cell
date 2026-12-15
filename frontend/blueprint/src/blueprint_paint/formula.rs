//! 公式只投影解析器给出的排版文本。程序式保留原文，避免把长变量名误解成字母乘积。
use super::{BlueprintPaint, PIN_GAP, PIN_TOP, draw_zoomed_text};
use blueprint_editor::{BlueprintNode, MathExpression, PinDirection};
use eui::{MathFormula, Renderer, Widget, WidgetSurface};
use math::{Color32, Rect, Vec2};
use std::{cell::RefCell, collections::VecDeque};

impl BlueprintPaint {
    pub(super) fn formula_rect(node: &BlueprintNode) -> Option<Rect> {
        let inputs = (0..node.pin_count())
            .filter_map(|i| node.pin(i))
            .filter(|pin| pin.direction == PinDirection::Input)
            .count();
        let last_pin = PIN_TOP + inputs.saturating_sub(1) as f32 * PIN_GAP;
        // 兼容较小的旧卡片，不覆盖 Pin，也不为显示公式修改作者尺寸。
        let bottom = node.size.y - 10.;
        let top = (last_pin + 14.).max(bottom - 84.);
        (node.size.x > 40. && bottom - top >= 16.)
            .then(|| Rect::from_min_max(Vec2::new(12., top), Vec2::new(node.size.x - 12., bottom)))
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
        entries[index].1.draw(renderer, source, rect, color, scale);
    }
}

pub(crate) struct FormulaDisplay(RefCell<Option<MathFormula>>);

impl FormulaDisplay {
    pub(crate) fn new(expression: Option<&MathExpression>) -> Self {
        Self(RefCell::new(
            expression
                .and_then(MathExpression::equation_latex)
                .map(MathFormula::new),
        ))
    }

    pub(crate) fn draw(
        &self,
        renderer: &mut Renderer,
        source: &str,
        rect: Rect,
        color: Color32,
        scale: f32,
    ) {
        let inset = Vec2::new(8., 4.) * scale;
        let content = Rect::from_min_max(rect.min + inset, rect.max - inset);
        if content.width() <= 0. || content.height() <= 0. || scale <= 0. {
            return;
        }
        if let Some(formula) = self.0.borrow_mut().as_mut() {
            // 与节点文字一样只用离散字号，连续缩放不创建无限多种字形。
            let lod = scale.log2().round().exp2().clamp(0.5, 4.);
            let mut style = formula.style().clone();
            style.color = color;
            style.font_size = 24. * lod;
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
        renderer.push_clip(content);
        draw_zoomed_text(
            renderer,
            Vec2::new(content.min.x, (rect.min.y + rect.max.y) * 0.5 - 9. * scale),
            source,
            color,
            14.,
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
