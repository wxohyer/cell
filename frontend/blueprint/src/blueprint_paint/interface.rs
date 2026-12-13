//! 方法和折叠区块共享的边界卡片、端口布局和双列标签。
use crate::blueprint_theme::CanvasColors;
use blueprint_editor::{BlueprintNode, NodeTemplate, PinType};
use eui::{Renderer, Shadow, StrokeStyle};
use math::{Color32, Rect, Vec2};

use super::{BlueprintPaint, draw_zoomed_text};
use crate::blueprint_theme::BlueprintCanvasTheme;

struct BoundaryCardSpec<'a> {
    rect: Rect,
    output: bool,
    role: &'a str,
    title: &'a str,
    selected: bool,
    enabled: bool,
    scale: f32,
}

impl BlueprintPaint {
    /// 方法边界卡片的标题与端口行几何；绘制、命中和跨边界连线共用。
    pub(crate) const INTERFACE_HEADER_HEIGHT: f32 =
        BlueprintCanvasTheme::DEFAULT.interface_header_height;
    pub(crate) const INTERFACE_PIN_TOP: f32 = BlueprintCanvasTheme::DEFAULT.interface_pin_top;
    pub(crate) const INTERFACE_PIN_GAP: f32 = BlueprintCanvasTheme::DEFAULT.interface_pin_gap;

    pub(crate) fn is_method_boundary(template: NodeTemplate) -> bool {
        matches!(template, NodeTemplate::FunctionEntry | NodeTemplate::Return)
    }

    pub(crate) fn boundary_icon(rect: Rect, output: bool, scale: f32) -> (eui::IconRef, Rect) {
        let icon = if output {
            cell_icons::builtin::editor::OUTPUT
        } else {
            cell_icons::builtin::editor::FUNCTION
        };
        let min = rect.min + Vec2::new(12.0, 11.0) * scale;
        (
            icon,
            Rect::from_min_max(min, min + Vec2::splat(18.0 * scale)),
        )
    }

    /// 小尺寸历史卡片保留原作者尺寸，只收敛展示标题与端口行距。
    pub(crate) fn interface_header_height(height: f32) -> f32 {
        Self::INTERFACE_HEADER_HEIGHT.min((height.max(0.0) - 36.0).max(0.0))
    }

    pub(crate) fn interface_pin_y(height: f32, count: usize, index: usize) -> f32 {
        let top = (Self::interface_header_height(height)
            + (Self::INTERFACE_PIN_TOP - Self::INTERFACE_HEADER_HEIGHT))
            .min((height.max(0.0) - 12.0).max(0.0));
        let gap = if count > 1 {
            Self::INTERFACE_PIN_GAP.min(((height - 12.0 - top) / (count - 1) as f32).max(0.0))
        } else {
            0.0
        };
        top + index as f32 * gap
    }

    /// 折叠区块接口使用同一边界表面；它只是原图 Pin 的展示，不创建方法或运行节点。
    pub(crate) fn draw_interface_card(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        rect: Rect,
        output: bool,
        title: &str,
        scale: f32,
    ) {
        Self::draw_boundary_card(
            colors,
            renderer,
            BoundaryCardSpec {
                rect,
                output,
                role: if output { "输出" } else { "输入" },
                title,
                selected: false,
                enabled: true,
                scale,
            },
        );
    }

    /// 单个接口端口沿用规范类型颜色和执行端口形状。
    pub(crate) fn draw_interface_pin(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        center: Vec2,
        data_type: PinType,
        connected: bool,
        scale: f32,
    ) {
        Self::draw_pin_marker(
            colors, renderer, center, data_type, connected, scale, 2.0, 0.,
        );
    }

    /// 名称、类型和端口分列；单行裁剪防止长名称覆盖下一行或另一列。
    pub(crate) fn draw_interface_pin_label(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        rect: Rect,
        center: Vec2,
        label: &str,
        data_type: PinType,
        scale: f32,
    ) {
        if data_type == PinType::Flow {
            return;
        }
        let left = rect.min.x + 14.0 * scale;
        let right = rect.max.x - 14.0 * scale;
        let type_width = (64.0 * scale).min(((right - left) * 0.45).max(0.0));
        let type_left = right - type_width;
        let label_right = (type_left - 8.0 * scale).max(left);
        let y = center.y - 7.0 * scale;
        let row = Rect::from_min_max(
            Vec2::new(left, y),
            Vec2::new(right.max(left), y + 20.0 * scale),
        );
        renderer.push_clip(rect);
        renderer.push_clip(Rect::from_min_max(
            row.min,
            Vec2::new(label_right, row.max.y),
        ));
        draw_zoomed_text(
            renderer,
            row.min,
            label,
            colors.text(Color32::from_rgb(214, 222, 234)),
            12.0,
            scale,
            None,
        );
        renderer.pop_clip();
        renderer.push_clip(Rect::from_min_max(Vec2::new(type_left, y), row.max));
        draw_zoomed_text(
            renderer,
            Vec2::new(type_left, y + 1.0 * scale),
            data_type.label(),
            colors.muted(Color32::from_rgb(145, 159, 179)),
            10.5,
            scale,
            None,
        );
        renderer.pop_clip();
        renderer.pop_clip();
    }

    pub(super) fn draw_method_card(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        node: &BlueprintNode,
        rect: Rect,
        selected: bool,
        scale: f32,
    ) {
        let output = node.template == NodeTemplate::Return;
        let title = node
            .title
            .strip_prefix("函数入口：")
            .or_else(|| node.title.strip_prefix("函数返回："))
            .unwrap_or(&node.title);
        Self::draw_boundary_card(
            colors,
            renderer,
            BoundaryCardSpec {
                rect,
                output,
                role: if output {
                    "方法输出"
                } else {
                    "方法输入"
                },
                title,
                selected,
                enabled: node.enabled,
                scale,
            },
        );
    }

    fn draw_boundary_card(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        spec: BoundaryCardSpec<'_>,
    ) {
        let BoundaryCardSpec {
            rect,
            output,
            role,
            title,
            selected,
            enabled,
            scale,
        } = spec;
        if !scale.is_finite() || scale <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
            return;
        }
        let template = if output {
            NodeTemplate::Return
        } else {
            NodeTemplate::FunctionEntry
        };
        let border_width = (if selected { 1.5 } else { 1.0 }) * scale;
        renderer.draw_rounded_rect_with_shadow(
            rect,
            6.0 * scale,
            Some(if enabled {
                colors.surface(Color32::from_rgb(25, 29, 37))
            } else {
                colors.field(Color32::from_rgb(29, 30, 34))
            }),
            Some(StrokeStyle::new(
                if selected {
                    colors.accent(Color32::from_rgb(91, 190, 241))
                } else {
                    colors.outline(Color32::from_rgb(66, 73, 86))
                },
                border_width,
            )),
            Some(Shadow {
                offset: Vec2::new(0.0, 3.0) * scale,
                spread: 0.0,
                blur: 6.0 * scale,
                color: colors.shadow(85),
            }),
        );
        let header_height = Self::interface_header_height(rect.height() / scale) * scale;
        let header =
            Rect::from_min_max(rect.min, Vec2::new(rect.max.x, rect.min.y + header_height));
        renderer.push_clip(rect);
        Self::draw_header_fill(
            renderer,
            header,
            6.0 * scale,
            border_width,
            colors.header(template, enabled),
        );
        // 历史极小尺寸仅保留表面和真实端口，不以反向裁剪矩形绘制标题。
        if header_height < 24.0 * scale || rect.width() < 64.0 * scale {
            renderer.pop_clip();
            return;
        }
        renderer.push_clip(header);
        let foreground = if enabled {
            colors.text(Color32::from_rgb(241, 237, 248))
        } else {
            colors.muted(Color32::from_rgb(151, 151, 164))
        };
        let (icon, icon_rect) = Self::boundary_icon(rect, output, scale);
        renderer.draw_icon(&icon, icon_rect, foreground);
        let text_left = rect.min.x + 40.0 * scale;
        let text_right = (rect.max.x - 12.0 * scale).max(text_left);
        renderer.push_clip(Rect::from_min_max(
            Vec2::new(text_left, rect.min.y + 5.0 * scale),
            Vec2::new(text_right, (rect.min.y + 29.0 * scale).min(header.max.y)),
        ));
        draw_zoomed_text(
            renderer,
            Vec2::new(text_left, rect.min.y + 8.0 * scale),
            role,
            foreground,
            14.5,
            scale,
            None,
        );
        renderer.pop_clip();
        renderer.push_clip(Rect::from_min_max(
            Vec2::new(text_left, (rect.min.y + 29.0 * scale).min(header.max.y)),
            Vec2::new(text_right, header.max.y),
        ));
        draw_zoomed_text(
            renderer,
            Vec2::new(text_left, rect.min.y + 31.0 * scale),
            title,
            colors.text(Color32::from_rgb(184, 173, 207)),
            11.0,
            scale,
            None,
        );
        renderer.pop_clip();
        renderer.pop_clip();
        renderer.pop_clip();
    }
}
