//! 数学表达式在原卡片内编辑。草稿只改变预览，确认仍由通用字段租约和属性命令处理。
use super::*;
use blueprint_editor::{MathExpression, math_expression_disconnected_wires};

pub(super) struct FormulaDraft {
    pub(super) source: String,
    pub(super) warning: Option<String>,
}

fn wire_warning(
    document: &BlueprintEditor,
    node: NodeId,
    expression: &MathExpression,
) -> Option<String> {
    let count = math_expression_disconnected_wires(document, node, expression);
    (count != 0).then(|| format!("确认将断开 {count} 条连线"))
}

impl BlueprintViews {
    pub(crate) fn formula_hint(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
        source: &str,
    ) -> Option<String> {
        let state = self.state.borrow();
        if state.author.context != Some(context) {
            return None;
        }
        match MathExpression::parse(source) {
            Ok(expr) => wire_warning(state.author.document.as_ref()?, node, &expr),
            Err(message) => Some(message),
        }
    }
}

// 延后完成的粘贴、剪切及辅助技术写入不一定经过字段的冒泡事件。
impl eui::ClipboardWidget for View {
    fn descendant_clipboard_edited(&mut self, source: WidgetId) -> eui::WidgetUpdate {
        if source == self.inline_editor.field_input.id()
            && let Some(field) = self.inline_editor.field
            && field.field == Field::MathExpression
        {
            self.update_formula(field);
            return eui::WidgetUpdate {
                layout_requested: true,
                ..Default::default()
            };
        }
        Default::default()
    }
}

impl View {
    pub(super) fn formula_draft(&self, id: NodeId) -> Option<&FormulaDraft> {
        let field = self.inline_editor.field?;
        if field.node != id || field.field != Field::MathExpression {
            return None;
        }
        self.inline_editor.formula.as_ref()
    }

    pub(super) fn update_formula(&mut self, field: FieldLease) {
        let inline = &mut self.inline_editor;
        let source = inline.field_input.text();
        if inline
            .formula
            .as_ref()
            .is_some_and(|draft| draft.source == source)
        {
            return;
        }
        inline.formula = None;
        inline.field_error = match MathExpression::parse(source) {
            Ok(expression) => {
                let warning = self
                    .state
                    .borrow()
                    .author
                    .document
                    .as_ref()
                    .and_then(|document| wire_warning(document, field.node, &expression));
                inline.formula = Some(FormulaDraft {
                    source: source.to_owned(),
                    warning,
                });
                None
            }
            Err(error) => Some(error),
        };
        if let Some(error) = &inline.field_error {
            inline.field_input.set_error(error);
        } else {
            inline.field_input.clear_error();
        }
        self.dirty = true;
    }

    pub(super) fn arrange_formula(&mut self, field: FieldLease, anchor: Rect) {
        let anchor = {
            let state = self.state.borrow();
            state
                .author
                .document
                .as_ref()
                .and_then(|doc| {
                    let node = doc.node(field.node)?;
                    let (origin, scale) = self.transform(doc);
                    Some(self.node_rect(node, origin, scale))
                })
                .unwrap_or(anchor)
        };
        // 节点自身绘制草稿，输入行贴近节点边缘，避免盖住公式或引脚。
        let size = Vec2::new(
            anchor.width().max(220.).min(self.bounds.width()),
            54_f32.min(self.bounds.height()),
        );
        let below = anchor.max.y + 4.;
        let above = anchor.min.y - size.y - 4.;
        let y = if below + size.y <= self.bounds.max.y || above < self.bounds.min.y {
            below
        } else {
            above
        };
        let min = Vec2::new(
            ((anchor.min.x + anchor.max.x - size.x) * 0.5).clamp(
                self.bounds.min.x,
                (self.bounds.max.x - size.x).max(self.bounds.min.x),
            ),
            y.clamp(
                self.bounds.min.y,
                (self.bounds.max.y - size.y).max(self.bounds.min.y),
            ),
        );
        let area = Rect::from_min_max(min, min + size);
        self.inline_editor.field_inline = Some(area);
        let input = Rect::from_min_max(Vec2::new(min.x, (area.max.y - 30.).max(min.y)), area.max);
        self.inline_editor.field_input.style_mut().min_size = input.size();
        self.inline_editor.field_input.arrange_in_slot(input);
    }

    pub(super) fn render_formula(&self, renderer: &mut Renderer, area: Rect) {
        let palette = self.colors().palette;
        let inline = &self.inline_editor;
        let (message, color) = if let Some(error) = &inline.field_error {
            (error.as_str(), palette.danger)
        } else if let Some(warning) = inline
            .formula
            .as_ref()
            .and_then(|draft| draft.warning.as_deref())
        {
            (warning, palette.warning)
        } else {
            ("Enter 确认 · Esc 取消", palette.muted)
        };
        renderer.draw_rounded_rect(area, 5., Some(palette.surface), None);
        renderer.push_clip(area);
        renderer.draw_text(
            area.min + Vec2::new(7., 4.),
            message,
            color,
            12.,
            Some((area.width() - 14.).max(0.)),
        );
        renderer.pop_clip();
        renderer.render_widget(&inline.field_input);
    }
}
