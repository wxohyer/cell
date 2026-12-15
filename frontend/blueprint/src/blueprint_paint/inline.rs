//! 行内值和动态执行引脚按钮。画布命中与绘制使用同一份字段资格和区域。
use crate::blueprint_theme::CanvasColors;
use blueprint_editor::inspector_schema::{self, Field, FieldSpec};
use blueprint_editor::{BlueprintNode, NodeProperty, NodeTemplate, PinDirection, PinType};
use eui::{Renderer, StrokeStyle};
use math::{Rect, Vec2};

use super::{BlueprintPaint, HEADER_HEIGHT, draw_zoomed_text};

impl BlueprintPaint {
    /// 节点内属性展示与命中共享此几何，避免画布接纳绘制值范围之外的编辑。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_value_label(
        colors: CanvasColors,
        renderer: &mut Renderer,
        node: &BlueprintNode,
        position: Vec2,
        origin: Vec2,
        scale: f32,
        label: &str,
        connected: impl Fn(usize) -> bool,
        formulas: Option<&super::FormulaCache>,
    ) {
        if let Some(size) = Self::constant_size(node) {
            let min = origin + position * scale;
            // Color and vector edits already have a typed pending projection.
            if !matches!(
                node.property,
                NodeProperty::Color(_) | NodeProperty::Vector(_)
            ) {
                Self::draw_constant(
                    colors,
                    renderer,
                    node,
                    Rect::from_min_max(min, min + size * scale),
                    scale,
                    Some(label),
                );
            }
            return;
        }
        if let Some(pill) = Self::value_rect(node, position, origin, scale) {
            if node.template != NodeTemplate::Branch {
                renderer.draw_rounded_rect(
                    pill,
                    4.0 * scale,
                    Some(colors.palette.field),
                    Some(StrokeStyle::new(colors.palette.border, scale)),
                );
            }
            if node.template == NodeTemplate::MathExpression {
                formulas.unwrap_or(&super::FormulaCache::default()).draw(
                    renderer,
                    label,
                    pill,
                    colors.palette.text,
                    scale,
                );
                return;
            }
            if let NodeProperty::Boolean(current) = &node.property {
                // 提交等待回执期间，开关和文字必须同时反映同一份预览。
                let checked = label.parse().unwrap_or(*current);
                Self::draw_boolean_switch(
                    colors,
                    renderer,
                    pill,
                    scale,
                    checked,
                    node.template == NodeTemplate::Branch,
                    Self::branch_driven(node, connected),
                );
                return;
            }
            let color_inset = crate::node_color_preview::paint(renderer, node, pill, scale);
            draw_zoomed_text(
                renderer,
                Vec2::new(
                    pill.min.x + 8.0 * scale + color_inset,
                    pill.min.y + 4.0 * scale,
                ),
                label,
                colors.palette.text,
                12.0,
                scale,
                Some(pill.width() - 16.0 * scale - color_inset),
            );
        }
    }

    pub(crate) fn boolean_switch_rect(row: Rect, scale: f32) -> Rect {
        let unit = scale.min(row.width() / 42.);
        let center_y = (row.min.y + row.max.y) * 0.5;
        let right = row.max.x - 6. * unit;
        Rect::from_min_max(
            Vec2::new(right - 30. * unit, center_y - 8. * unit),
            Vec2::new(right, center_y + 8. * unit),
        )
    }

    fn branch_driven(node: &BlueprintNode, connected: impl Fn(usize) -> bool) -> bool {
        node.template == NodeTemplate::Branch
            && (0..node.pin_count()).any(|index| {
                node.pin(index).is_some_and(|pin| {
                    pin.direction == PinDirection::Input && pin.data_type == PinType::Boolean
                }) && connected(index)
            })
    }

    pub(super) fn draw_boolean_switch(
        colors: CanvasColors,
        renderer: &mut Renderer,
        row: Rect,
        scale: f32,
        checked: bool,
        branch: bool,
        driven: bool,
    ) {
        let track = Self::boolean_switch_rect(row, scale);
        let unit = track.height() / 16.;
        let center_y = (track.min.y + track.max.y) * 0.5;
        let palette = colors.palette;
        let fill = if checked {
            palette.accent
        } else {
            palette.muted
        };
        renderer.draw_rounded_rect(track, 8. * unit, Some(fill), None);
        let knob_x = if checked {
            track.max.x - 8. * unit
        } else {
            track.min.x + 8. * unit
        };
        let center = Vec2::new(knob_x, center_y);
        let radius = 6. * unit;
        renderer.draw_rounded_rect(
            Rect::from_min_max(center - Vec2::splat(radius), center + Vec2::splat(radius)),
            radius,
            Some(palette.field),
            None,
        );
        let width = track.min.x - row.min.x - 16. * scale;
        if width >= 36. * scale {
            let text = match (branch && width >= 108. * scale, checked) {
                (true, true) if driven => "连线驱动 · 备用开",
                (true, false) if driven => "连线驱动 · 备用关",
                (false, _) if driven => "已接线",
                (true, true) => "条件默认值  true",
                (true, false) => "条件默认值  false",
                (false, true) => "true",
                (false, false) => "false",
            };
            draw_zoomed_text(
                renderer,
                row.min + Vec2::new(8., 4.) * scale,
                text,
                palette.text,
                12.,
                scale,
                Some(width),
            );
        }
    }

    pub(crate) fn inline_value_field(node: &BlueprintNode) -> Option<FieldSpec> {
        let field = match node.template {
            NodeTemplate::PrintString => Field::PrintText,
            NodeTemplate::MathExpression => Field::MathExpression,
            _ => Field::Value,
        };
        inspector_schema::field(node, field)
    }

    pub fn value_rect(
        node: &BlueprintNode,
        position: Vec2,
        origin: Vec2,
        scale: f32,
    ) -> Option<Rect> {
        if node.template == NodeTemplate::MathExpression {
            let rect = Self::formula_rect(node)?;
            let offset = origin + position * scale;
            return Some(Rect::from_min_max(
                offset + rect.min * scale,
                offset + rect.max * scale,
            ));
        }
        Self::inline_value_field(node)?;
        if let Some(size) = Self::constant_size(node) {
            let min = origin + position * scale;
            return Some(Self::constant_field(
                node,
                Rect::from_min_max(min, min + size * scale),
                scale,
            ));
        }
        let min_x = 12.0;
        let max_x = node.size.x - 12.0;
        let min_y = if node.template == NodeTemplate::PrintString {
            let key = (0..node.pin_count())
                .find(|&index| node.pin(index).is_some_and(|pin| pin.id == "key"))?;
            (Self::pin_offset(node, key)?.y + 17.0).min(node.size.y - 34.0)
        } else {
            node.size.y - 34.0
        };
        let max_y = min_y + 24.0;
        if max_x - min_x <= 16.0 || min_y < 0.0 || max_y > node.size.y - 4.0 {
            return None;
        }
        let min = origin + position * scale;
        Some(Rect::from_min_max(
            min + Vec2::new(min_x, min_y) * scale,
            min + Vec2::new(max_x, max_y) * scale,
        ))
    }

    /// 动态输出流程节点（Switch on Int / Switch on String / MultiGate / Sequence）底部右侧的「+ 添加引脚」画布按钮区域。
    pub fn flow_add_pin_rect(
        node: &BlueprintNode,
        position: Vec2,
        origin: Vec2,
        scale: f32,
    ) -> Option<Rect> {
        inspector_schema::field(node, Field::FlowAdd)?;
        let min_x = (node.size.x - 96.0).max(12.0);
        let max_x = node.size.x - 10.0;
        let min_y = node.size.y - 28.0;
        let max_y = node.size.y - 8.0;
        if max_x - min_x <= 24.0 || min_y < HEADER_HEIGHT + 4.0 {
            return None;
        }
        let min = origin + position * scale;
        Some(Rect::from_min_max(
            min + Vec2::new(min_x, min_y) * scale,
            min + Vec2::new(max_x, max_y) * scale,
        ))
    }

    /// 识别节点上可从画布右键菜单移除的动态执行输出引脚，返回 `(分支键, 显示标签)`。
    pub(crate) fn removable_flow_output_pin(
        node: &BlueprintNode,
        pin_index: usize,
    ) -> Option<(u32, String)> {
        let pin = node.pin(pin_index)?;
        if pin.direction != PinDirection::Output || pin.data_type != PinType::Flow {
            return None;
        }
        let blueprint_editor::NodeProperty::FlowOutputs(layout) = &node.property else {
            return None;
        };
        if !(node.template.is_flow_switch() || layout.outputs.len() > 1) {
            return None;
        }
        layout
            .outputs
            .iter()
            .enumerate()
            .find(|(_, output)| &*pin.id == output.role(node.template))
            .map(|(index, output)| {
                let label = layout
                    .pin_label(node.template, index)
                    .unwrap_or_else(|| pin.label.to_string());
                (output.key, label)
            })
    }

    /// 在动态输出流程节点右下角绘制与 UE 一致的「+ 添加引脚」按钮。
    pub(super) fn draw_flow_add_pin_button(
        colors: CanvasColors,
        renderer: &mut Renderer,
        node: &BlueprintNode,
        position: Vec2,
        origin: Vec2,
        scale: f32,
    ) {
        let Some(rect) = Self::flow_add_pin_rect(node, position, origin, scale) else {
            return;
        };
        let fill = if node.enabled {
            colors.palette.elevated
        } else {
            colors.palette.field
        };
        let border = colors.palette.border;
        let foreground = if node.enabled {
            colors.palette.accent
        } else {
            colors.palette.muted
        };
        renderer.draw_rounded_rect(
            rect,
            4.0 * scale,
            Some(fill),
            Some(StrokeStyle::new(border, scale)),
        );
        draw_zoomed_text(
            renderer,
            Vec2::new(rect.min.x + 8.0 * scale, rect.min.y + 3.0 * scale),
            "+ 添加引脚",
            foreground,
            11.5,
            scale,
            Some((rect.width() - 12.0 * scale).max(0.0)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::default_header_icon;
    use super::*;
    use blueprint_editor::BlueprintEditor;

    #[test]
    fn flow_add_pin_button_and_removable_pin_match_dynamic_flow_nodes() {
        let mut document = BlueprintEditor::new();
        for template in [
            NodeTemplate::SwitchOnInt,
            NodeTemplate::SwitchOnString,
            NodeTemplate::MultiGate,
            NodeTemplate::Sequence,
        ] {
            let id = document.add_node(template, Vec2::new(100.0, 120.0));
            let node = document.node(id).unwrap();
            let rect = BlueprintPaint::flow_add_pin_rect(node, node.position, Vec2::ZERO, 1.0)
                .expect("动态输出节点应显示添加引脚按钮");
            assert!(rect.min.x >= node.position.x + 12.0);
            assert!(rect.max.x <= node.position.x + node.size.x);
            assert!(rect.max.y <= node.position.y + node.size.y);
            // 按钮应位于最后一个引脚下方，避免遮挡引脚命中。
            let last_pin_y = (0..node.pin_count())
                .filter_map(|index| {
                    BlueprintPaint::pin_screen_position(node, node.position, index, Vec2::ZERO, 1.0)
                })
                .map(|point| point.y)
                .fold(0.0_f32, f32::max);
            assert!(rect.min.y >= last_pin_y + 10.0);

            let removable: Vec<_> = (0..node.pin_count())
                .filter_map(|index| BlueprintPaint::removable_flow_output_pin(node, index))
                .collect();
            if template.is_flow_switch() {
                // Switch 节点初始仅含 Default，默认无可移除的动态分支引脚。
                assert!(removable.is_empty());
            } else {
                // Sequence / MultiGate 默认自带 2 个可移除的动态执行输出引脚。
                assert_eq!(removable.len(), 2);
            }
            // 输入引脚不可被识别为可移除动态输出引脚。
            assert!(BlueprintPaint::removable_flow_output_pin(node, 0).is_none());
        }

        for fixed in [
            NodeTemplate::Branch,
            NodeTemplate::DoOnce,
            NodeTemplate::Gate,
        ] {
            let id = document.add_node(fixed, Vec2::new(100.0, 120.0));
            let node = document.node(id).unwrap();
            assert!(
                BlueprintPaint::flow_add_pin_rect(node, node.position, Vec2::ZERO, 1.0).is_none()
            );
            assert!(
                (0..node.pin_count())
                    .all(|index| BlueprintPaint::removable_flow_output_pin(node, index).is_none())
            );
        }
    }

    #[test]
    fn branch_driver_ignores_execution_connections() {
        let mut document = BlueprintEditor::new();
        let id = document.add_node(NodeTemplate::Branch, Vec2::ZERO);
        let branch = document.node(id).unwrap();
        assert!(!BlueprintPaint::branch_driven(branch, |pin| pin == 0));
        assert!(BlueprintPaint::branch_driven(branch, |pin| pin == 1));
    }

    #[test]
    fn math_expression_node_has_header_icon_and_non_overlapping_formula_pill() {
        let mut document = BlueprintEditor::new();
        let id = document.add_node(NodeTemplate::MathExpression, Vec2::new(100.0, 120.0));
        let node = document.node(id).unwrap();

        assert_eq!(
            default_header_icon(NodeTemplate::MathExpression),
            Some(cell_icons::builtin::editor::MATH_EXPRESSION)
        );
        let field =
            BlueprintPaint::inline_value_field(node).expect("数学表达式节点应支持内联公式字段");
        assert_eq!(field.field, Field::MathExpression);

        let pill = BlueprintPaint::value_rect(node, node.position, Vec2::ZERO, 1.0)
            .expect("数学表达式节点应绘制底部公式预览条");
        let last_pin_y = (0..node.pin_count())
            .filter_map(|index| {
                BlueprintPaint::pin_screen_position(node, node.position, index, Vec2::ZERO, 1.0)
            })
            .map(|point| point.y)
            .fold(0.0_f32, f32::max);
        assert!(
            pill.min.y >= last_pin_y + 10.0,
            "公式预览条不得遮挡任何引脚"
        );
        assert!(pill.max.y <= node.position.y + node.size.y - 4.0);
    }
}
