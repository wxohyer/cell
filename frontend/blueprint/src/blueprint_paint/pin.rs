//! 共用的引脚位置、标记与标签。单独重绘端点不覆盖节点标签。
use crate::blueprint_theme::CanvasColors;
use blueprint_editor::{BlueprintNode, NodeTemplate, PinDirection, PinType};
use eui::{Renderer, Shadow, StrokeStyle};
use math::{Color32, Rect, Vec2};

use super::{
    BlueprintPaint, PIN_GAP, PIN_TOP, draw_zoomed_text,
    node::{Card, VisibleNode},
};

impl BlueprintPaint {
    pub fn pin_offset(node: &BlueprintNode, pin_index: usize) -> Option<Vec2> {
        let pin = node.pin(pin_index)?;
        let directional_index = (0..pin_index)
            .filter_map(|index| node.pin(index))
            .filter(|candidate| candidate.direction == pin.direction)
            .count() as f32;
        if node.template == NodeTemplate::MathExpression {
            return Some(Self::formula_pin_offset(
                node,
                pin.direction,
                directional_index,
            ));
        }
        if let Some(size) = Self::compact_size(node) {
            let output = pin.direction == PinDirection::Output;
            let y = if Self::is_set(node) {
                if pin.data_type == PinType::Flow {
                    16.
                } else {
                    Self::SET_DATA_Y
                }
            } else if output || node.template == NodeTemplate::Not {
                size.y * 0.5
            } else {
                16. + 28. * directional_index
            };
            return Some(Vec2::new(if output { size.x } else { 0. }, y));
        }
        let x = match pin.direction {
            PinDirection::Input => 0.0,
            PinDirection::Output => node.size.x,
        };
        let y = if Self::is_get(node) {
            Self::GET_HEIGHT * 0.5
        } else if Self::is_method_boundary(node.template) {
            let count = (0..node.pin_count())
                .filter_map(|index| node.pin(index))
                .filter(|candidate| candidate.direction == pin.direction)
                .count();
            Self::interface_pin_y(node.size.y, count, directional_index as usize)
        } else {
            PIN_TOP + directional_index * PIN_GAP
        };
        Some(Vec2::new(x, y))
    }

    pub fn pin_screen_position(
        node: &BlueprintNode,
        position: Vec2,
        pin_index: usize,
        origin: Vec2,
        scale: f32,
    ) -> Option<Vec2> {
        Self::pin_offset(node, pin_index).map(|offset| origin + (position + offset) * scale)
    }

    /// 返回已绘制 Pin 的覆盖范围，含保守描边留边；有意宽于命中区，使后续节点能遮住完整可见端点。
    pub fn pin_screen_bounds(
        node: &BlueprintNode,
        position: Vec2,
        pin_index: usize,
        origin: Vec2,
        scale: f32,
    ) -> Option<Rect> {
        let pin = node.pin(pin_index)?;
        let center = Self::pin_screen_position(node, position, pin_index, origin, scale)?;
        let half_extent = if pin.data_type == PinType::Flow {
            Vec2::new(11.0, 8.0) * scale
        } else {
            Vec2::splat(7.0 * scale)
        };
        Some(Rect::from_min_max(
            center - half_extent,
            center + half_extent,
        ))
    }

    /// 重绘单个 Pin 时保留调用方节点层次顺序；表面先检查后续节点主体是否覆盖，再作动态连线反馈。
    /// 若覆盖整节点，会使下层节点端点穿透上方节点。
    pub fn draw_pin_with_pin_state(
        renderer: &mut Renderer<'_>,
        connected: &std::collections::BTreeSet<(blueprint_editor::NodeId, usize)>,
        viewport: Rect,
        node: &BlueprintNode,
        position: Vec2,
        transform: (Vec2, f32),
        pin_index: usize,
    ) {
        Self::draw_themed_pin_with_pin_state(
            CanvasColors::default(),
            renderer,
            connected,
            viewport,
            node,
            position,
            transform,
            pin_index,
        );
    }

    pub(crate) fn draw_themed_pin_with_pin_state(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        connected: &std::collections::BTreeSet<(blueprint_editor::NodeId, usize)>,
        viewport: Rect,
        node: &BlueprintNode,
        position: Vec2,
        transform: (Vec2, f32),
        pin_index: usize,
    ) {
        let Some(view) = VisibleNode::new(viewport, node, position, transform) else {
            return;
        };
        view.draw_pin(
            colors,
            renderer,
            &|pin| connected.contains(&(node.id, pin)),
            pin_index,
            false,
            false,
        );
    }

    pub(crate) fn draw_pin_marker(
        colors: CanvasColors,
        renderer: &mut Renderer,
        center: Vec2,
        data_type: PinType,
        connected: bool,
        scale: f32,
        data_stroke: f32,
        hover: f32,
    ) {
        let color = colors.pin(data_type);
        if data_type == PinType::Flow {
            if hover > 0. {
                let rect = flow_pin_rect(center, scale);
                Self::draw_pin_glow(renderer, rect, FLOW_CORNER * scale, color, scale, hover);
            }
            draw_flow_pin(colors, renderer, center, scale, color, connected);
        } else {
            let radius = 5.5 * scale;
            let rect =
                Rect::from_min_max(center - Vec2::splat(radius), center + Vec2::splat(radius));
            if hover > 0. {
                Self::draw_pin_glow(renderer, rect, radius, color, scale, hover);
            }
            renderer.draw_rounded_rect(
                rect,
                radius,
                Some(if connected {
                    color
                } else {
                    colors.palette.surface
                }),
                Some(StrokeStyle::new(color, data_stroke * scale)),
            );
        }
    }

    pub(crate) fn draw_pin_glow(
        renderer: &mut Renderer,
        rect: Rect,
        radius: f32,
        color: Color32,
        scale: f32,
        strength: f32,
    ) {
        renderer.draw_rounded_rect_with_shadow(
            rect,
            radius,
            None,
            None,
            Some(Shadow {
                offset: Vec2::ZERO,
                spread: 1.4 * scale,
                blur: 7.0 * scale,
                color: color.with_alpha((185. * strength).round() as u8),
            }),
        );
    }
}

impl VisibleNode<'_> {
    pub(super) fn draw_pins(
        &self,
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        is_connected: impl Fn(usize) -> bool,
        skip_pins: Option<&std::collections::BTreeSet<(blueprint_editor::NodeId, usize)>>,
    ) {
        let node = self.node;
        let draw_labels = matches!(self.card, Card::Standard | Card::Method);
        for pin_index in 0..node.pin_count() {
            if BlueprintPaint::hidden_print_pin(node, pin_index) {
                continue;
            }
            let skip_marker = skip_pins.is_some_and(|set| set.contains(&(node.id, pin_index)));
            self.draw_pin(
                colors,
                renderer,
                &is_connected,
                pin_index,
                draw_labels,
                skip_marker,
            );
        }
    }

    fn draw_pin(
        &self,
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        is_connected: &impl Fn(usize) -> bool,
        pin_index: usize,
        draw_label: bool,
        skip_marker: bool,
    ) {
        let Self {
            node,
            position,
            origin,
            scale,
            rect,
            ..
        } = *self;
        let Some(pin) = node.pin(pin_index) else {
            return;
        };
        let Some(center) =
            BlueprintPaint::pin_screen_position(node, position, pin_index, origin, scale)
        else {
            return;
        };
        if !skip_marker {
            BlueprintPaint::draw_pin_marker(
                colors,
                renderer,
                center,
                pin.data_type,
                is_connected(pin_index),
                scale,
                2.3,
                0.,
            );
        }
        if !draw_label {
            return;
        }
        if self.card == Card::Method {
            BlueprintPaint::draw_interface_pin_label(
                colors,
                renderer,
                rect,
                center,
                pin.label.as_ref(),
                pin.data_type,
                scale,
            );
        } else {
            let font_size = 12.0 * scale;
            let label_y = center.y - font_size * 0.52;
            match pin.direction {
                PinDirection::Input => {
                    draw_zoomed_text(
                        renderer,
                        Vec2::new(center.x + 12.0 * scale, label_y),
                        pin.label.as_ref(),
                        colors.palette.text,
                        12.0,
                        scale,
                        Some(rect.width() * 0.72),
                    );
                }
                PinDirection::Output => {
                    let inset = if node.template == NodeTemplate::MathExpression {
                        (12. + BlueprintPaint::formula_output_width(&pin.label)) * scale
                    } else {
                        10. * scale + pin.label.chars().count() as f32 * font_size * 0.78
                    };
                    draw_zoomed_text(
                        renderer,
                        Vec2::new(center.x - inset, label_y),
                        pin.label.as_ref(),
                        colors.palette.text,
                        12.0,
                        scale,
                        Some(rect.width() * 0.44),
                    );
                }
            }
        }
    }
}

/// 执行端口绘制为带方向折线的紧凑胶囊；轮廓/实心连接态沿用蓝图惯例，
/// 圆角胶囊形成独特执行流形状，无需大型三角播放图标。
fn draw_flow_pin(
    colors: CanvasColors,
    renderer: &mut Renderer<'_>,
    center: Vec2,
    zoom: f32,
    color: Color32,
    connected: bool,
) {
    let interior = colors.palette.surface;
    let rect = flow_pin_rect(center, zoom);
    renderer.draw_rounded_rect(
        rect,
        FLOW_CORNER * zoom,
        Some(if connected { color } else { interior }),
        Some(StrokeStyle::new(color, FLOW_STROKE * zoom)),
    );

    let chevron = flow_chevron(center, zoom);
    renderer.draw_polyline(
        &chevron,
        StrokeStyle::new(if connected { interior } else { color }, 1.65 * zoom),
        false,
    );
}

pub(super) const FLOW_HALF: Vec2 = Vec2::new(10., 7.);
pub(super) const FLOW_CORNER: f32 = FLOW_HALF.y * 2. * 0.44;
pub(super) const FLOW_STROKE: f32 = 1.8;

fn flow_pin_rect(center: Vec2, zoom: f32) -> Rect {
    Rect::from_min_max(center - FLOW_HALF * zoom, center + FLOW_HALF * zoom)
}

pub(super) fn flow_chevron(center: Vec2, zoom: f32) -> [Vec2; 3] {
    let half_height = 3.0 * zoom;
    let left = center.x - 2.5 * zoom;
    let tip = center.x + 1.9 * zoom;
    [
        Vec2::new(left, center.y - half_height),
        Vec2::new(tip, center.y),
        Vec2::new(left, center.y + half_height),
    ]
}

#[cfg(test)]
mod tests {
    use super::super::pin_color;
    use super::*;
    #[test]
    fn hover_adds_one_type_colored_shadow_behind_the_original_pin() {
        let mut font = eui::FontAtlas::default();
        for kind in [PinType::Flow, PinType::Boolean, PinType::String] {
            for connected in [false, true] {
                let mut draw = |hovered| {
                    let mut renderer = Renderer::new(&mut font, None);
                    BlueprintPaint::draw_pin_marker(
                        Default::default(),
                        &mut renderer,
                        Vec2::ZERO,
                        kind,
                        connected,
                        1.0,
                        2.3,
                        hovered,
                    );
                    renderer.into_mesh().vertices
                };
                let normal = draw(0.);
                let hovered = draw(1.);
                let (shadow, face) = hovered.split_at(4);
                assert_eq!(face, normal);
                assert!(
                    shadow.iter().all(|v| v.mode == -3.
                        && v.color.to_rgba()[..3] == pin_color(kind).to_rgba()[..3])
                );
                assert_eq!(shadow[0].data[0] > shadow[0].data[1], kind == PinType::Flow);
            }
        }
    }

    #[test]
    fn flow_pin_chevron_points_in_execution_direction() {
        let center = Vec2::new(20.0, 30.0);
        let rect = flow_pin_rect(center, 1.0);
        let half_scale_rect = flow_pin_rect(center, 0.5);
        let points = flow_chevron(center, 1.0);

        assert!(rect.width() > rect.height());
        assert_eq!((rect.min + rect.max) * 0.5, center);
        assert_eq!(half_scale_rect.width(), rect.width() * 0.5);
        assert_eq!(half_scale_rect.height(), rect.height() * 0.5);
        assert!(points[1].x > points[0].x);
        assert_eq!(points[0].x, points[2].x);
        assert_eq!(points[1].y, center.y);
        assert!((points[0].y + points[2].y - center.y * 2.0).abs() < f32::EPSILON);
    }
}
