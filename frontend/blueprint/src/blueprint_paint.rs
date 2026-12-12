//! 与现有蓝图应用一致的 CellEditor 蓝图绘制。坐标适配将视图局部相机和临时手势隔离在模型之外。
//! 节点几何与数据类型视觉归此层，使编辑模型独立于渲染器，并允许未来替换主题绘制。

use blueprint_editor::inspector_schema::{self, Field, FieldSpec};
use blueprint_editor::{BlueprintEditor, BlueprintNode, NodeTemplate, PinDirection, PinType};
use eui::{Renderer, Shadow, StrokeStyle, UiLiquifyBulgeBrush};
use math::{Color32, Rect, Vec2};

use crate::blueprint_theme::BlueprintCanvasTheme;
use crate::pin_effects::{PinEffectsTuning, PinFusionConfig, PinRepulsionConfig};

mod compact;
mod print;
mod repulsion;
pub(crate) use repulsion::{Contact, Repulsion};

pub(crate) const REPULSION_TIP_RADIUS: f32 = 5.5;

const HEADER_HEIGHT: f32 = BlueprintCanvasTheme::DEFAULT.node_header_height;
const PIN_TOP: f32 = BlueprintCanvasTheme::DEFAULT.node_pin_top;
const PIN_GAP: f32 = BlueprintCanvasTheme::DEFAULT.node_pin_gap;
const WIRE_MIN_SEGMENTS: usize = BlueprintCanvasTheme::DEFAULT.wire_min_segments;
const WIRE_MAX_SEGMENTS: usize = BlueprintCanvasTheme::DEFAULT.wire_max_segments;
const WIRE_TARGET_SEGMENT_LENGTH: f32 = BlueprintCanvasTheme::DEFAULT.wire_target_segment_length;
const WIRE_CORE_WIDTH: f32 = BlueprintCanvasTheme::DEFAULT.wire_core_width;
const WIRE_FEATHER_WIDTH: f32 = BlueprintCanvasTheme::DEFAULT.wire_feather_width;
const WIRE_FEATHER_ALPHA_SCALE: f32 = BlueprintCanvasTheme::DEFAULT.wire_feather_alpha_scale;
const WIRE_RING_WIDTH: f32 = BlueprintCanvasTheme::DEFAULT.wire_ring_width;

#[derive(Clone, Copy, Default)]
pub(crate) struct NodeHeader<'a> {
    pub icon: Option<&'a eui::IconRef>,
    pub title: Option<&'a str>,
}

/// 基于距离的形状融合及拖动/释放动画可见连接颈反馈。
pub(crate) struct WireFusion {
    pub cursor_radius: f32,
    pub target_radius: f32,
    pub softness: f32,
    pub strength: f32,
    pub connected: bool,
}
impl WireFusion {
    pub const RANGE: f32 = 48.;

    /// 感应距离以图坐标计，屏幕半径与画布同比缩放。
    pub fn range_for_scale(scale: f32) -> f32 {
        Self::scaled_range(Self::RANGE, scale)
    }

    pub fn scaled_range(range: f32, scale: f32) -> f32 {
        if !scale.is_finite() || scale <= 0. {
            return range;
        }
        range * scale
    }

    /// 当指针靠近兼容引脚时，返回带轻微平滑磁吸偏移的视觉端点；
    /// 连线预览与融合液滴共享此端点，避免松手瞬间跳变。
    #[cfg(test)]
    pub fn magnetic_tip(pointer: Vec2, endpoint: Vec2, scale: f32) -> Vec2 {
        Self::magnetic_tip_with_config(pointer, endpoint, scale, PinFusionConfig::DEFAULT)
    }

    pub fn magnetic_tip_with_config(
        pointer: Vec2,
        endpoint: Vec2,
        scale: f32,
        config: PinFusionConfig,
    ) -> Vec2 {
        let distance = pointer.distance(endpoint);
        if !distance.is_finite() || distance <= 0.001 * scale {
            return endpoint;
        }
        let shape = Self::at_with_config(distance, scale, config);
        if shape.strength <= 0. {
            return pointer;
        }
        let smooth = shape.strength * shape.strength * (3. - 2. * shape.strength);
        let pull = config.magnetic_pull * smooth;
        pointer.lerp(endpoint, pull)
    }

    #[cfg(test)]
    pub fn at(distance: f32, scale: f32) -> Self {
        Self::at_with_config(distance, scale, PinFusionConfig::DEFAULT)
    }

    pub fn at_with_config(distance: f32, scale: f32, config: PinFusionConfig) -> Self {
        // Keep magnetic pull, smooth union and the neck threshold in graph units.
        let scale = if scale.is_finite() && scale > 0. { scale } else { 1. };
        let distance = distance / scale;
        let range = config.range;
        let strength = (1. - distance / range).clamp(0., 1.);
        let t = (strength * config.growth_speed).clamp(0., 1.);
        let grow = t * t * (3. - 2. * t);
        let cursor_radius = config.cursor_radius;
        let base_radius = config.target_radius;
        // 光标靠近原 Pin 时吸附增量逐渐收回。
        let separation = (distance / (base_radius * 2.).max(0.001)).clamp(0., 1.);
        let target_radius = base_radius * (1. + config.target_growth * grow * separation);
        // 中心重合时 smooth-min 会增加 k/4，故 k 必须随距离收缩。
        let softness = (config.softness + config.softness_boost * strength)
            .min(distance * config.softness_distance_ratio)
            .clamp(0.1, config.softness_limit);
        // 可见连接颈阈值控制高亮强度；释放资格使用兼容感应范围，并通过动画完成融合。
        let saddle = (distance - cursor_radius - target_radius) * 0.5 - softness * 0.25;
        Self {
            cursor_radius: cursor_radius * scale,
            target_radius: target_radius * scale,
            softness: softness * scale,
            strength,
            connected: distance.is_finite() && distance <= range && saddle <= -1.,
        }
    }
}

/// 节点、Pin、连线和文字绘制的函数入口，不持有作品或运行状态。
pub struct BlueprintPaint;

struct BoundaryCardSpec<'a> {
    rect: Rect,
    output: bool,
    role: &'a str,
    title: &'a str,
    selected: bool,
    enabled: bool,
    scale: f32,
}

struct PinDrawParams<'a> {
    viewport: Rect,
    node: &'a BlueprintNode,
    position: Vec2,
    origin: Vec2,
    scale: f32,
    pin_index: usize,
    draw_label: bool,
    skip_marker: bool,
}

impl BlueprintPaint {
    const GET_HEIGHT: f32 = 28.0;
    const SET_DATA_Y: f32 = 46.0;

    pub(crate) fn variable_data_offset(template: NodeTemplate) -> Vec2 {
        if matches!(template, NodeTemplate::GetVariable | NodeTemplate::GetLocal) {
            Vec2::new(template.default_size_array()[0], Self::GET_HEIGHT * 0.5)
        } else {
            Vec2::new(0., Self::SET_DATA_Y)
        }
    }

    pub(super) fn is_get(node: &BlueprintNode) -> bool {
        matches!(
            node.template,
            NodeTemplate::GetVariable | NodeTemplate::GetLocal
        )
    }

    fn get_name<'a>(node: &'a BlueprintNode, title: Option<&'a str>) -> &'a str {
        let name = title
            .and_then(|s| s.strip_prefix("Get "))
            .unwrap_or(&node.title);
        name.lines().next().unwrap_or_default()
    }

    // The output is the stable anchor. Renaming a variable only changes the
    // left edge, so retained wires and hit testing never need a font atlas.
    pub(super) fn get_rect(
        node: &BlueprintNode,
        title: Option<&str>,
        min: Vec2,
        scale: f32,
    ) -> Rect {
        let right = min.x + node.size.x * scale;
        let label = Self::get_name(node, title);
        let width = (eui::widgets::widget::estimate_text_size(label, 13.).x + 40.)
            .ceil()
            .max(76.)
            .min(node.size.x);
        Rect::from_min_max(
            Vec2::new(right - width * scale, min.y),
            Vec2::new(right, min.y + Self::GET_HEIGHT * scale),
        )
    }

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
        renderer: &mut Renderer<'_>,
        rect: Rect,
        output: bool,
        title: &str,
        scale: f32,
    ) {
        Self::draw_boundary_card(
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
        renderer: &mut Renderer<'_>,
        center: Vec2,
        data_type: PinType,
        connected: bool,
        scale: f32,
    ) {
        Self::draw_pin_marker(renderer, center, data_type, connected, scale, 2.0, 0.);
    }

    pub(super) fn draw_pin_marker(
        renderer: &mut Renderer,
        center: Vec2,
        data_type: PinType,
        connected: bool,
        scale: f32,
        data_stroke: f32,
        hover: f32,
    ) {
        let color = pin_color(data_type);
        if data_type == PinType::Flow {
            if hover > 0. {
                let rect = flow_pin_rect(center, scale);
                Self::draw_pin_glow(renderer, rect, FLOW_CORNER * scale, color, scale, hover);
            }
            draw_flow_pin(renderer, center, scale, color, connected);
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
                    Color32::from_rgb(18, 21, 26)
                }),
                Some(StrokeStyle::new(color, data_stroke * scale)),
            );
        }
    }

    pub(super) fn draw_pin_glow(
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

    /// 名称、类型和端口分列；单行裁剪防止长名称覆盖下一行或另一列。
    pub(crate) fn draw_interface_pin_label(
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
            Color32::from_rgb(214, 222, 234),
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
            Color32::from_rgb(145, 159, 179),
            10.5,
            scale,
            None,
        );
        renderer.pop_clip();
        renderer.pop_clip();
    }

    fn draw_boundary_card(renderer: &mut Renderer<'_>, spec: BoundaryCardSpec<'_>) {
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
                Color32::from_rgb(25, 29, 37)
            } else {
                Color32::from_rgb(29, 30, 34)
            }),
            Some(StrokeStyle::new(
                if selected {
                    Color32::from_rgb(91, 190, 241)
                } else {
                    Color32::from_rgb(66, 73, 86)
                },
                border_width,
            )),
            Some(Shadow {
                offset: Vec2::new(0.0, 3.0) * scale,
                spread: 0.0,
                blur: 6.0 * scale,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 85),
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
            template_color(template, enabled),
        );
        // 历史极小尺寸仅保留表面和真实端口，不以反向裁剪矩形绘制标题。
        if header_height < 24.0 * scale || rect.width() < 64.0 * scale {
            renderer.pop_clip();
            return;
        }
        renderer.push_clip(header);
        let foreground = if enabled {
            Color32::from_rgb(241, 237, 248)
        } else {
            Color32::from_rgb(151, 151, 164)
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
            Color32::from_rgb(184, 173, 207),
            11.0,
            scale,
            None,
        );
        renderer.pop_clip();
        renderer.pop_clip();
        renderer.pop_clip();
    }

    /// 节点内属性展示与命中共享此几何，避免画布接纳绘制值范围之外的编辑。
    pub(super) fn draw_value_label(
        renderer: &mut Renderer,
        node: &BlueprintNode,
        position: Vec2,
        origin: Vec2,
        scale: f32,
        label: &str,
    ) {
        let label = label;
        if let Some(pill) = Self::value_rect(node, position, origin, scale) {
            renderer.draw_rounded_rect(
                pill,
                4.0 * scale,
                Some(Color32::from_rgb(17, 19, 24)),
                Some(StrokeStyle::new(Color32::from_rgb(53, 58, 67), scale)),
            );
            let color_inset = crate::node_color_preview::paint(renderer, node, pill, scale);
            draw_zoomed_text(
                renderer,
                Vec2::new(
                    pill.min.x + 8.0 * scale + color_inset,
                    pill.min.y + 4.0 * scale,
                ),
                label,
                Color32::from_rgb(190, 198, 210),
                12.0,
                scale,
                Some(pill.width() - 16.0 * scale - color_inset),
            );
        }
    }

    pub(super) fn inline_value_field(node: &BlueprintNode) -> Option<FieldSpec> {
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
        Self::inline_value_field(node)?;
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
    fn draw_flow_add_pin_button(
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
            Color32::from_rgb(34, 41, 52)
        } else {
            Color32::from_rgb(33, 35, 39)
        };
        let border = if node.enabled {
            Color32::from_rgb(76, 90, 110)
        } else {
            Color32::from_rgb(64, 67, 73)
        };
        let foreground = if node.enabled {
            Color32::from_rgb(220, 229, 240)
        } else {
            Color32::from_rgb(148, 152, 160)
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

    pub fn pin_offset(node: &BlueprintNode, pin_index: usize) -> Option<Vec2> {
        let pin = node.pin(pin_index)?;
        let directional_index = (0..pin_index)
            .filter_map(|index| node.pin(index))
            .filter(|candidate| candidate.direction == pin.direction)
            .count() as f32;
        if let Some(size) = Self::compact_size(node) {
            let output = pin.direction == PinDirection::Output;
            let y = if Self::is_set(node) {
                if pin.data_type == PinType::Flow { 16. } else { Self::SET_DATA_Y }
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

    pub fn wire_points(start: Vec2, end: Vec2) -> Vec<Vec2> {
        Self::wire_points_at_scale(start, end, 1.)
    }

    /// 端点为屏幕坐标，最小控制柄长度为画布单位；四个贝塞尔点同比缩放可保持相机缩放时曲线形状。
    pub fn wire_points_at_scale(start: Vec2, end: Vec2, scale: f32) -> Vec<Vec2> {
        let distance = (end.x - start.x).abs().max(90. * scale) * 0.52;
        sample_wire_curve(
            start,
            Vec2::new(start.x + distance, start.y),
            Vec2::new(end.x - distance, end.y),
            end,
        )
    }

    pub fn draw_wire(
        renderer: &mut Renderer<'_>,
        start: Vec2,
        end: Vec2,
        data_type: PinType,
        opacity: f32,
    ) {
        Self::draw_wire_at_scale(renderer, start, end, data_type, opacity, 1.);
    }

    pub fn draw_wire_at_scale(
        renderer: &mut Renderer<'_>,
        start: Vec2,
        end: Vec2,
        data_type: PinType,
        opacity: f32,
        scale: f32,
    ) {
        let points = Self::wire_points_at_scale(start, end, scale);
        Self::draw_wire_stroke(renderer, &points, data_type, opacity);
    }

    /// 绘制拖拽中的临时连线，并在自由端按指定半径裁剪折线，使线头准确停在空心圆环边缘而非穿入圆内。
    pub(super) fn draw_wire_drag_trimmed(
        renderer: &mut Renderer<'_>,
        fixed: Vec2,
        pointer: Vec2,
        data_type: PinType,
        end_trim: f32,
    ) {
        if fixed == pointer {
            return;
        }
        // 自由端跟随指针。控制点留在两端之间，避免短线反折，也避免指针跨过 Pin 时跳变。
        let offset = pointer - fixed;
        let mid_x = offset.x * 0.5;
        let mut points = sample_wire_curve(
            Vec2::ZERO,
            Vec2::new(mid_x, 0.),
            Vec2::new(mid_x, offset.y),
            offset,
        );
        for point in &mut points {
            *point += fixed;
        }
        trim_polyline_end_at_circle(&mut points, pointer, end_trim);
        if points.len() < 2 {
            return;
        }
        Self::draw_wire_stroke(renderer, &points, data_type, 0.9);
    }

    /// 使用与常规连线一致的羽化 + 核心描边绘制自定义折线（供连线收回等过渡动画复用）。
    pub(crate) fn draw_wire_polyline(
        renderer: &mut Renderer<'_>,
        points: &[Vec2],
        data_type: PinType,
        opacity: f32,
    ) {
        if points.len() < 2 || opacity <= 0.001 {
            return;
        }
        Self::draw_wire_stroke(renderer, points, data_type, opacity);
    }

    fn draw_wire_stroke(
        renderer: &mut Renderer<'_>,
        points: &[Vec2],
        data_type: PinType,
        opacity: f32,
    ) {
        let base = pin_color(data_type);
        let clamped_opacity = opacity.clamp(0.0, 1.0);
        let base_alpha = (base.a() as f32 * clamped_opacity).round() as u8;
        let feather_alpha =
            (base.a() as f32 * clamped_opacity * WIRE_FEATHER_ALPHA_SCALE).round() as u8;
        let core_color = base.with_alpha(base_alpha);
        let feather_color = base.with_alpha(feather_alpha);

        renderer.draw_polyline_aa(points, StrokeStyle::new(feather_color, WIRE_FEATHER_WIDTH));
        renderer.draw_polyline_aa(points, StrokeStyle::new(core_color, WIRE_CORE_WIDTH));
    }

    pub fn draw_wire_hover(
        renderer: &mut Renderer<'_>,
        start: Vec2,
        end: Vec2,
        data_type: PinType,
    ) {
        let points = Self::wire_points(start, end);
        let color = pin_color(data_type);
        renderer.draw_polyline_aa(
            &points,
            StrokeStyle::new(color.with_alpha(54), WIRE_FEATHER_WIDTH + 5.),
        );
        renderer.draw_polyline_aa(
            &points,
            StrokeStyle::new(Color32::white().with_alpha(205), WIRE_CORE_WIDTH + 1.6),
        );
        renderer.draw_polyline_aa(
            &points,
            StrokeStyle::new(color.with_alpha(245), WIRE_CORE_WIDTH),
        );
    }

    pub(super) fn draw_pin_wire_highlight(
        renderer: &mut Renderer<'_>,
        (start, end): (Vec2, Vec2),
        data_type: PinType,
        route: Option<&blueprint_editor::WireRoute>,
        (origin, scale): (Vec2, f32),
        strength: f32,
    ) {
        let alpha = (strength * 180.).round() as u8;
        if alpha == 0 {
            return;
        }
        let base = pin_color(data_type);
        let brighten = |channel: u8| channel + ((255. - f32::from(channel)) * 0.16).round() as u8;
        let color = Color32::from_rgba_unmultiplied(
            brighten(base.r()),
            brighten(base.g()),
            brighten(base.b()),
            alpha,
        );
        for path in crate::organization_view::wire_paths(start, end, route, origin, scale) {
            renderer.draw_polyline_aa(&path, StrokeStyle::new(color, WIRE_CORE_WIDTH + 0.35));
        }
    }

    pub fn draw_routed_wire(
        renderer: &mut Renderer<'_>,
        start: Vec2,
        end: Vec2,
        data_type: PinType,
        route: Option<&blueprint_editor::WireRoute>,
        (origin, scale): (Vec2, f32),
        hover: bool,
    ) {
        if route.is_none() && !hover {
            Self::draw_wire_at_scale(renderer, start, end, data_type, 1., scale);
            return;
        }
        let color = pin_color(data_type);
        for path in crate::organization_view::wire_paths(start, end, route, origin, scale) {
            if hover {
                renderer.draw_polyline_aa(
                    &path,
                    StrokeStyle::new(Color32::white().with_alpha(205), WIRE_CORE_WIDTH + 1.6),
                );
            }
            renderer.draw_polyline_aa(
                &path,
                StrokeStyle::new(color.with_alpha(48), WIRE_FEATHER_WIDTH),
            );
            renderer.draw_polyline_aa(&path, StrokeStyle::new(color, WIRE_CORE_WIDTH));
        }
        if let Some(route) = route {
            if let Some(name) = &route.name {
                for point in [
                    start + Vec2::new(54., 0.) * scale,
                    end - Vec2::new(54., 0.) * scale,
                ] {
                    renderer.draw_circle(point, 4. * scale, Some(color), None);
                    renderer.draw_text(
                        point + Vec2::new(0., -20.) * scale,
                        name,
                        color,
                        11. * scale,
                        Some(180. * scale),
                    );
                }
            } else {
                for point in &route.points {
                    let point = origin + Vec2::new(point[0], point[1]) * scale;
                    renderer.draw_circle(
                        point,
                        (4. * scale).max(3.),
                        Some(color),
                        Some(StrokeStyle::new(Color32::white(), 1.)),
                    );
                }
            }
        }
    }

    /// 只用距离改变光标与目标的联合形状，不显示周期性目标光环。
    pub fn draw_wire_fusion_overlay(
        renderer: &mut Renderer<'_>,
        pointer: Vec2,
        endpoint: Vec2,
        compatible: Option<bool>,
        scale: f32,
        data_type: PinType,
    ) {
        Self::draw_wire_fusion_fade(
            renderer, pointer, endpoint, compatible, scale, data_type, 1.,
        );
    }

    /// 在所有引脚覆层之上绘制隐式类型转换提示胶囊，避免被上方引脚或连线遮挡。
    pub(crate) fn draw_wire_conversion_badge(
        renderer: &mut Renderer<'_>,
        pointer: Vec2,
        endpoint: Vec2,
        from_ty: PinType,
        to_ty: PinType,
        scale: f32,
        tuning: PinEffectsTuning,
    ) {
        if !is_implicit_conversion(from_ty, to_ty) {
            return;
        }
        let shape = WireFusion::at_with_config(pointer.distance(endpoint), scale, tuning.fusion);
        draw_implicit_conversion_badge(
            renderer,
            pointer.lerp(endpoint, 0.5),
            from_ty,
            to_ty,
            scale,
            0.55 + 0.45 * shape.strength,
        );
    }

    /// 带目标类型与隐式转换提示的拖拽融合覆盖层。
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_wire_fusion_overlay_with_conversion(
        renderer: &mut Renderer<'_>,
        pointer: Vec2,
        endpoint: Vec2,
        compatible: Option<bool>,
        scale: f32,
        data_type: PinType,
        target_type: Option<PinType>,
        conversion: Option<(PinType, PinType)>,
    ) {
        Self::draw_wire_fusion_fade_with_tuning(
            renderer,
            pointer,
            endpoint,
            compatible,
            scale,
            data_type,
            target_type,
            conversion,
            1.,
            PinEffectsTuning::DEFAULT,
        );
    }

    pub fn draw_wire_fusion_fade(
        renderer: &mut Renderer<'_>,
        pointer: Vec2,
        endpoint: Vec2,
        compatible: Option<bool>,
        scale: f32,
        data_type: PinType,
        opacity: f32,
    ) {
        Self::draw_wire_fusion_fade_with_tuning(
            renderer, pointer, endpoint, compatible, scale, data_type, None, None, opacity,
            PinEffectsTuning::DEFAULT,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_wire_fusion_fade_with_tuning(
        renderer: &mut Renderer<'_>,
        pointer: Vec2,
        endpoint: Vec2,
        compatible: Option<bool>,
        scale: f32,
        data_type: PinType,
        target_type: Option<PinType>,
        conversion: Option<(PinType, PinType)>,
        opacity: f32,
        tuning: PinEffectsTuning,
    ) {
        let distance = pointer.distance(endpoint);
        let fusion = tuning.fusion.for_pin(data_type);
        let shape = WireFusion::at_with_config(distance, scale, fusion);
        let clamped_opacity = opacity.clamp(0., 1.);
        if compatible == Some(true) {
            let base_color = pin_color(data_type);
            let fusion_color = match target_type {
                Some(target) if target != data_type => blend_color(
                    base_color,
                    pin_color(target),
                    fusion.target_color_mix * shape.strength,
                ),
                _ => base_color,
            };
            renderer.draw_sdf_fusion(
                pointer,
                endpoint,
                shape.cursor_radius,
                shape.target_radius,
                shape.softness,
                fusion_color.with_alpha(
                    ((if shape.connected {
                        fusion.joined_alpha
                    } else {
                        fusion.open_alpha
                            + (fusion.joined_alpha - fusion.open_alpha) * shape.strength
                    }) * clamped_opacity) as u8,
                ),
            );
            // 执行流引脚为带方向折线的胶囊，融合期间在目标端保留方向箭头避免形态跳变。
            if data_type == PinType::Flow {
                let interior = Color32::from_rgb(18, 21, 26);
                let target_alpha = ((0.55 + 0.45 * shape.strength) * clamped_opacity * 255.)
                    .round() as u8;
                if target_alpha > 0 {
                    let chevron = flow_chevron(endpoint, scale);
                    renderer.draw_polyline(
                        &chevron,
                        StrokeStyle::new(interior.with_alpha(target_alpha), 1.65 * scale),
                        false,
                    );
                }
                let separation = (distance / (11.0 * scale).max(0.001)).clamp(0., 1.);
                let cursor_alpha = (separation * shape.strength * clamped_opacity * 220.)
                    .round() as u8;
                if shape.connected && cursor_alpha > 0 {
                    let chevron = flow_chevron(pointer, scale);
                    renderer.draw_polyline(
                        &chevron,
                        StrokeStyle::new(interior.with_alpha(cursor_alpha), 1.5 * scale),
                        false,
                    );
                }
            }
            if let Some((from_ty, to_ty)) = conversion
                && is_implicit_conversion(from_ty, to_ty)
                && clamped_opacity > 0.05
            {
                draw_implicit_conversion_badge(
                    renderer,
                    pointer.lerp(endpoint, 0.5),
                    from_ty,
                    to_ty,
                    scale,
                    clamped_opacity * (0.55 + 0.45 * shape.strength),
                );
            }
        } else if compatible == Some(false) {
            let _ = Self::draw_wire_repulsion_overlay(
                renderer,
                Repulsion::new(
                    pointer,
                    (endpoint, target_type.unwrap_or(data_type)),
                    None,
                    scale,
                    tuning.repulsion,
                ),
                scale,
                data_type,
                clamped_opacity,
                tuning.repulsion,
            );
        } else {
            let color = pin_color(data_type);
            renderer.draw_circle(
                pointer,
                shape.cursor_radius,
                Some(color.with_alpha(22)),
                Some(StrokeStyle::new(
                    color.with_alpha(180),
                    WIRE_RING_WIDTH * scale,
                )),
            );
        }
    }

    /// 线条、端点和液化笔刷共用同一份互斥间距计算结果。
    pub(crate) fn draw_wire_repulsion_overlay(
        renderer: &mut Renderer<'_>,
        effect: Repulsion,
        scale: f32,
        data_type: PinType,
        opacity: f32,
        config: PinRepulsionConfig,
    ) -> Option<UiLiquifyBulgeBrush> {
        let color = pin_color(data_type);
        let opacity = opacity.clamp(0.0, 1.0);
        let radius = REPULSION_TIP_RADIUS * scale;
        let half = Vec2::splat(radius);
        renderer.draw_rounded_rect(
            Rect::from_min_max(effect.tip - half, effect.tip + half),
            radius,
            Some(color.with_alpha((28.0 * opacity).round() as u8)),
            Some(StrokeStyle::new(
                color.with_alpha((200.0 * opacity).round() as u8),
                WIRE_RING_WIDTH * scale,
            )),
        );

        if opacity <= 0.0 {
            return None;
        }
        Self::push_repulsion_brush(renderer, effect, scale, config)
    }

    pub(crate) fn push_repulsion_brush(
        renderer: &mut Renderer<'_>,
        effect: Repulsion,
        scale: f32,
        config: PinRepulsionConfig,
    ) -> Option<UiLiquifyBulgeBrush> {
        if effect.strength <= 0. {
            return None;
        }

        // 让膨胀集中在相向的轮廓。大画笔跨过整个 Pin 会同时放大背面和两翼。
        let local_radius = if config.brush_limit == 0. {
            config.brush_size
        } else {
            config.brush_size / (config.brush_size / config.brush_limit).hypot(1.)
        };
        let brush = UiLiquifyBulgeBrush {
            pos: effect.center,
            radius: local_radius * scale,
            pressure: config.brush_pressure / 100.0 * effect.strength,
            coefficient: config.coefficient,
            iterations: config.iterations as u32,
        };
        if !brush.is_effective() {
            return None;
        }
        renderer.push_liquify_bulge(brush);
        Some(brush)
    }

    pub(crate) fn draw_repulsion_brush_guide(renderer: &mut Renderer<'_>, brush: UiLiquifyBulgeBrush) {
        let ring = Rect::from_center_size(brush.pos, Vec2::splat(2.0 * brush.radius));
        let guide = Color32::from_rgb(224, 247, 255);
        let outline = Color32::from_rgb(21, 32, 44);
        let width = 1.5_f32.min(brush.radius * 0.3);
        // 径向液化保持半径边界和中心位置。描边置于解析圆上，小圆点标记中心。
        renderer.draw_rounded_rect(
            ring,
            brush.radius,
            None,
            Some(StrokeStyle::new(outline, width * 2.0)),
        );
        renderer.draw_rounded_rect(
            ring,
            brush.radius,
            None,
            Some(StrokeStyle::new(guide, width)),
        );
        let dot = 1.75_f32.min(brush.radius * 0.18);
        renderer.draw_circle(brush.pos, dot, Some(guide), None);
    }

    pub fn draw_node(
        renderer: &mut Renderer<'_>,
        editor: &BlueprintEditor,
        viewport: Rect,
        node: &BlueprintNode,
        selected: bool,
        position: Vec2,
        transform: (Vec2, f32),
    ) {
        Self::draw_node_with_header(
            renderer,
            editor,
            viewport,
            node,
            selected,
            position,
            transform,
            NodeHeader::default(),
        );
    }

    pub(crate) fn draw_node_with_header(
        renderer: &mut Renderer<'_>,
        editor: &BlueprintEditor,
        viewport: Rect,
        node: &BlueprintNode,
        selected: bool,
        position: Vec2,
        transform: (Vec2, f32),
        header: NodeHeader<'_>,
    ) {
        let (origin, scale) = transform;
        Self::draw_node_with_connectivity(
            renderer,
            |pin| {
                editor.connections.iter().any(|edge| {
                    (edge.from_node == node.id && edge.from_pin == pin)
                        || (edge.to_node == node.id && edge.to_pin == pin)
                })
            },
            viewport,
            node,
            selected,
            position,
            (origin, scale),
            header,
            None,
        );
    }

    pub fn draw_node_with_pin_state(
        renderer: &mut Renderer<'_>,
        connected: &std::collections::BTreeSet<(blueprint_editor::NodeId, usize)>,
        viewport: Rect,
        node: &BlueprintNode,
        selected: bool,
        position: Vec2,
        transform: (Vec2, f32),
    ) {
        Self::draw_node_with_pin_state_and_header(
            renderer,
            connected,
            viewport,
            node,
            selected,
            position,
            transform,
            NodeHeader::default(),
        );
    }

    pub(crate) fn draw_node_with_pin_state_and_header(
        renderer: &mut Renderer<'_>,
        connected: &std::collections::BTreeSet<(blueprint_editor::NodeId, usize)>,
        viewport: Rect,
        node: &BlueprintNode,
        selected: bool,
        position: Vec2,
        transform: (Vec2, f32),
        header: NodeHeader<'_>,
    ) {
        Self::draw_node_with_pin_state_and_header_skipping(
            renderer, connected, viewport, node, selected, position, transform, header, None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_node_with_pin_state_and_header_skipping(
        renderer: &mut Renderer<'_>,
        connected: &std::collections::BTreeSet<(blueprint_editor::NodeId, usize)>,
        viewport: Rect,
        node: &BlueprintNode,
        selected: bool,
        position: Vec2,
        transform: (Vec2, f32),
        header: NodeHeader<'_>,
        skip_pins: Option<&std::collections::BTreeSet<(blueprint_editor::NodeId, usize)>>,
    ) {
        let (origin, scale) = transform;
        Self::draw_node_with_connectivity(
            renderer,
            |pin| connected.contains(&(node.id, pin)),
            viewport,
            node,
            selected,
            position,
            (origin, scale),
            header,
            skip_pins,
        );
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
        let (origin, scale) = transform;
        let is_connected = |pin| connected.contains(&(node.id, pin));
        Self::draw_pin_with_connectivity(
            renderer,
            &is_connected,
            PinDrawParams {
                viewport,
                node,
                position,
                origin,
                scale,
                pin_index,
                draw_label: false,
                skip_marker: false,
            },
        );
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

    #[allow(clippy::too_many_arguments)]
    fn draw_node_with_connectivity(
        renderer: &mut Renderer<'_>,
        is_connected: impl Fn(usize) -> bool,
        viewport: Rect,
        node: &BlueprintNode,
        selected: bool,
        position: Vec2,
        transform: (Vec2, f32),
        heading: NodeHeader<'_>,
        skip_pins: Option<&std::collections::BTreeSet<(blueprint_editor::NodeId, usize)>>,
    ) {
        let (origin, scale) = transform;
        let min = origin + position * scale;
        let size = Self::compact_size(node).unwrap_or(node.size) * scale;
        let rect = Rect::from_min_max(min, min + size);
        // 裁剪留出阴影和突出端口的空间，动态与保留绘制共用。
        let margin = 24. * scale + 1.;
        if rect.max.x + margin < viewport.min.x
            || rect.max.y + margin < viewport.min.y
            || rect.min.x - margin > viewport.max.x
            || rect.min.y - margin > viewport.max.y
        {
            return;
        }

        if Self::compact_size(node).is_some() {
            Self::draw_compact(renderer, node, rect, heading.title, selected, scale);
            Self::draw_pins_with_connectivity(
                renderer, is_connected, viewport, node, position, transform, false, skip_pins,
            );
            return;
        }
        if Self::is_get(node) {
            let rect = Self::get_rect(node, heading.title, min, scale);
            let stroke = if selected {
                Color32::from_rgb(81, 202, 237)
            } else if node.enabled {
                Color32::from_rgb(76, 92, 110)
            } else {
                Color32::from_rgb(64, 68, 76)
            };
            renderer.draw_rounded_rect_with_shadow(
                rect,
                rect.height() * 0.5,
                Some(if node.enabled {
                    Color32::from_rgb(25, 33, 43)
                } else {
                    Color32::from_rgb(31, 32, 36)
                }),
                Some(StrokeStyle::new(
                    stroke,
                    if selected { 2. * scale } else { scale },
                )),
                Some(Shadow {
                    offset: Vec2::new(0., 2.) * scale,
                    spread: 0.,
                    blur: 5. * scale,
                    color: Color32::from_rgba_unmultiplied(0, 0, 0, 88),
                }),
            );
            let name = Self::get_name(node, heading.title);
            let available = (rect.width() / scale - 30.).max(1.);
            let measure = |r: &mut Renderer<'_>, text: &str| {
                r.layout_text(text, 13., Vec2::ZERO, None).bounds.width()
            };
            let mut short;
            let label = if measure(renderer, name) > available {
                short = name.chars().take(64).collect::<String>();
                loop {
                    short.push('…');
                    if measure(renderer, &short) <= available || short == "…" {
                        break;
                    }
                    short.pop();
                    short.pop();
                }
                short.as_str()
            } else {
                name
            };
            let x = ((rect.width() - measure(renderer, label) * scale) * 0.5 - 3. * scale)
                .max(8. * scale);
            draw_zoomed_text(
                renderer,
                rect.min + Vec2::new(x, 6. * scale),
                label,
                if node.enabled {
                    Color32::from_rgb(233, 240, 248)
                } else {
                    Color32::from_rgb(137, 145, 155)
                },
                13.,
                scale,
                Some(available * scale),
            );
            Self::draw_pins_with_connectivity(
                renderer,
                is_connected,
                viewport,
                node,
                position,
                transform,
                false,
                skip_pins,
            );
            return;
        }

        if Self::is_method_boundary(node.template) {
            let output = node.template == NodeTemplate::Return;
            let title = node
                .title
                .strip_prefix("函数入口：")
                .or_else(|| node.title.strip_prefix("函数返回："))
                .unwrap_or(&node.title);
            Self::draw_boundary_card(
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
            Self::draw_pins_with_connectivity(
                renderer,
                is_connected,
                viewport,
                node,
                position,
                (origin, scale),
                true,
                skip_pins,
            );
            return;
        }

        let stroke_color = if selected {
            Color32::from_rgb(81, 202, 237)
        } else if !node.enabled {
            Color32::from_rgb(78, 82, 90)
        } else {
            Color32::from_rgb(58, 64, 74)
        };
        let border_width = (if selected { 2.0 } else { 1.2 }) * scale;
        renderer.draw_rounded_rect_with_shadow(
            rect,
            7.0 * scale,
            Some(if node.enabled {
                Color32::from_rgb(25, 28, 34)
            } else {
                Color32::from_rgb(30, 30, 31)
            }),
            Some(StrokeStyle::new(stroke_color, border_width)),
            Some(Shadow {
                offset: Vec2::new(0.0, 3.0) * scale,
                spread: 0.0,
                blur: 6.0 * scale,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 90),
            }),
        );

        let header = Rect::from_min_max(
            rect.min,
            Vec2::new(rect.max.x, rect.min.y + HEADER_HEIGHT * scale),
        );
        Self::draw_header_fill(
            renderer,
            header,
            7.0 * scale,
            border_width,
            template_color(node.template, node.enabled),
        );

        let icon_slot = if let Some(icon) = heading
            .icon
            .cloned()
            .or_else(|| default_header_icon(node.template))
        {
            let min = rect.min + Vec2::new(11.0, 7.0) * scale;
            renderer.draw_icon(
                &icon,
                Rect::from_min_max(min, min + Vec2::new(16.0, 16.0) * scale),
                if node.enabled {
                    Color32::white()
                } else {
                    Color32::from_rgb(156, 160, 168)
                },
            );
            22.0 * scale
        } else {
            0.0
        };
        draw_zoomed_text(
            renderer,
            Vec2::new(
                rect.min.x + 13.0 * scale + icon_slot,
                rect.min.y + 6.0 * scale,
            ),
            heading.title.unwrap_or(&node.title),
            if node.enabled {
                Color32::from_rgb(242, 246, 252)
            } else {
                Color32::from_rgb(156, 160, 168)
            },
            14.5,
            scale,
            Some((rect.width() - 26.0 * scale - icon_slot).max(0.0)),
        );

        if node.template == NodeTemplate::PrintString
            && !Self::PRINT_ADVANCED.clone().any(&is_connected)
        {
            Self::draw_print_toggle(renderer, rect, scale, node);
        }
        Self::draw_value_label(
            renderer,
            node,
            position,
            origin,
            scale,
            &node.property.display_value(),
        );

        Self::draw_flow_add_pin_button(renderer, node, position, origin, scale);

        Self::draw_pins_with_connectivity(
            renderer,
            is_connected,
            viewport,
            node,
            position,
            (origin, scale),
            true,
            skip_pins,
        );

        if !node.enabled {
            draw_zoomed_text(
                renderer,
                Vec2::new(rect.max.x - 58.0 * scale, rect.min.y + 10.0 * scale),
                "禁用",
                Color32::from_rgb(172, 176, 184),
                11.0,
                scale,
                Some(48.0 * scale),
            );
        }
    }

    fn draw_header_fill(
        renderer: &mut Renderer,
        header: Rect,
        radius: f32,
        border_width: f32,
        color: Color32,
    ) {
        // EUI 描边以轮廓为中心，填充边缘贴合描边的内沿。
        let inset = border_width * 0.5;
        let inner = Rect::from_min_max(
            header.min + Vec2::splat(inset),
            header.max - Vec2::new(inset, 0.0),
        );
        if inner.width() > 0.0 && inner.height() > 0.0 {
            let radius = (radius - inset).max(0.0);
            renderer.draw_rounded_rect(inner, radius, Some(color), None);
            // 用同宽的色块展平底角，避免缓存网格携带额外的局部裁剪。
            if inner.height() >= 2.0 * radius {
                let bottom =
                    Rect::from_min_max(Vec2::new(inner.min.x, inner.max.y - radius), inner.max);
                renderer.draw_rect(bottom, Some(color), None);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_pins_with_connectivity(
        renderer: &mut Renderer<'_>,
        is_connected: impl Fn(usize) -> bool,
        viewport: Rect,
        node: &BlueprintNode,
        position: Vec2,
        transform: (Vec2, f32),
        draw_labels: bool,
        skip_pins: Option<&std::collections::BTreeSet<(blueprint_editor::NodeId, usize)>>,
    ) {
        let (origin, scale) = transform;
        let min = origin + position * scale;
        let size = Self::compact_size(node).unwrap_or(node.size) * scale;
        let rect = Rect::from_min_max(min, min + size);
        let margin = 24. * scale + 1.;
        if rect.max.x + margin < viewport.min.x
            || rect.max.y + margin < viewport.min.y
            || rect.min.x - margin > viewport.max.x
            || rect.min.y - margin > viewport.max.y
        {
            return;
        }

        for pin_index in 0..node.pin_count() {
            if Self::hidden_print_pin(node, pin_index) {
                continue;
            }
            let skip_marker = skip_pins.is_some_and(|set| set.contains(&(node.id, pin_index)));
            Self::draw_pin_with_connectivity(
                renderer,
                &is_connected,
                PinDrawParams {
                    viewport,
                    node,
                    position,
                    origin,
                    scale,
                    pin_index,
                    draw_label: draw_labels,
                    skip_marker,
                },
            );
        }
    }

    fn draw_pin_with_connectivity(
        renderer: &mut Renderer<'_>,
        is_connected: &impl Fn(usize) -> bool,
        params: PinDrawParams<'_>,
    ) {
        let PinDrawParams {
            viewport,
            node,
            position,
            origin,
            scale,
            pin_index,
            draw_label,
            skip_marker,
        } = params;
        let min = origin + position * scale;
        let size = Self::compact_size(node).unwrap_or(node.size) * scale;
        let rect = Rect::from_min_max(min, min + size);
        let margin = 24. * scale + 1.;
        if rect.max.x + margin < viewport.min.x
            || rect.max.y + margin < viewport.min.y
            || rect.min.x - margin > viewport.max.x
            || rect.min.y - margin > viewport.max.y
        {
            return;
        }
        let Some(pin) = node.pin(pin_index) else {
            return;
        };
        let Some(center) = Self::pin_screen_position(node, position, pin_index, origin, scale)
        else {
            return;
        };
        if !skip_marker {
            Self::draw_pin_marker(
                renderer,
                center,
                pin.data_type,
                is_connected(pin_index),
                scale,
                2.3,
                0.,
            );
        }

        if Self::is_get(node) || Self::compact_size(node).is_some() {
            return;
        }
        if draw_label && Self::is_method_boundary(node.template) {
            Self::draw_interface_pin_label(
                renderer,
                rect,
                center,
                pin.label.as_ref(),
                pin.data_type,
                scale,
            );
        } else if draw_label {
            let font_size = 12.0 * scale;
            let label_y = center.y - font_size * 0.52;
            match pin.direction {
                PinDirection::Input => {
                    draw_zoomed_text(
                        renderer,
                        Vec2::new(center.x + 12.0 * scale, label_y),
                        pin.label.as_ref(),
                        Color32::from_rgb(184, 191, 202),
                        12.0,
                        scale,
                        Some(rect.width() * 0.72),
                    );
                }
                PinDirection::Output => {
                    let approximate_width = pin.label.chars().count() as f32 * font_size * 0.78;
                    draw_zoomed_text(
                        renderer,
                        Vec2::new(center.x - 10.0 * scale - approximate_width, label_y),
                        pin.label.as_ref(),
                        Color32::from_rgb(184, 191, 202),
                        12.0,
                        scale,
                        Some(rect.width() * 0.44),
                    );
                }
            }
        }
    }

    /// 调试当前执行节点的环绕流光边框（参考 Scrolltide 卡片边框流光）：
    /// 保留柔和底框，沿圆角矩形真实等弧长周长绘制顺时针滑行的高亮光束，
    /// 尾部平滑拖尾、前锋高光发白并带柔光外晕，拐角处速度严格均匀。
    pub(crate) fn draw_debug_flowing_border(
        renderer: &mut Renderer<'_>,
        rect: Rect,
        corner_radius: f32,
        scale: f32,
        phase: f32,
    ) {
        if !scale.is_finite() || scale <= 0.0 {
            return;
        }
        let width = rect.width();
        let height = rect.height();
        if !width.is_finite() || !height.is_finite() || width <= 1.0 || height <= 1.0 {
            return;
        }
        let radius = corner_radius
            .max(0.0)
            .min(width * 0.5)
            .min(height * 0.5);
        let perimeter = rounded_rect_perimeter_length(rect, radius);
        if perimeter <= 1.0 {
            return;
        }

        // 1. 细腻低透明绿色圆角底框，完整勾勒当前调试节点轮廓。
        let base_width = (1.15 * scale).clamp(1.0, 2.2);
        renderer.draw_rounded_rect(
            rect,
            radius,
            None,
            Some(StrokeStyle::new(
                Color32::from_rgba_unmultiplied(94, 226, 168, 46),
                base_width,
            )),
        );

        // 2. 沿圆角矩形周长等弧长采样一条占比 38% 的顺时针流光弧段。
        const SEGMENTS: usize = 48;
        const BEAM_FRACTION: f32 = 0.38;
        let normalized_phase = if phase.is_finite() {
            phase.rem_euclid(1.0)
        } else {
            0.0
        };
        let head_s = normalized_phase * perimeter;
        let beam_len = perimeter * BEAM_FRACTION;
        let tail_s = head_s - beam_len;

        let mut samples = [Vec2::ZERO; SEGMENTS + 1];
        for (i, slot) in samples.iter_mut().enumerate() {
            let u = i as f32 / SEGMENTS as f32;
            let s = (tail_s + u * beam_len).rem_euclid(perimeter);
            *slot = sample_rounded_rect_perimeter(rect, radius, s);
        }

        let outer_width = (6.4 * scale).clamp(4.4, 12.0);
        let mid_width = (2.8 * scale).clamp(2.0, 5.0);
        let core_width = (1.45 * scale).clamp(1.1, 2.6);

        let emerald = Color32::from_rgb(36, 198, 158);
        let mint = Color32::from_rgb(94, 226, 168);
        let aqua = Color32::from_rgb(148, 252, 220);
        let specular = Color32::from_rgb(234, 255, 248);

        // 亮度包络：长拖尾平滑渐亮，前锋峰值后柔和收尖，避免硬切端点。
        let envelope = |u: f32| -> f32 {
            let rise = (u / 0.84).clamp(0.0, 1.0).powf(2.0);
            let tip = if u > 0.84 {
                let t = ((1.0 - u) / 0.16).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            } else {
                1.0
            };
            rise * tip
        };

        // 逐层绘制：外层柔光 -> 中层主光束 -> 锐利高光核心。
        for i in 0..SEGMENTS {
            let u_mid = (i as f32 + 0.5) / SEGMENTS as f32;
            let intensity = envelope(u_mid);
            if intensity <= 0.01 {
                continue;
            }
            let seg = [samples[i], samples[i + 1]];

            let outer_alpha = (intensity * 44.0).round() as u8;
            if outer_alpha > 0 {
                let color = blend_color(emerald, mint, u_mid).with_alpha(outer_alpha);
                renderer.draw_polyline_aa(&seg, StrokeStyle::new(color, outer_width));
            }

            let mid_alpha = (intensity * 198.0).round() as u8;
            if mid_alpha > 0 {
                let color = blend_color(mint, aqua, u_mid).with_alpha(mid_alpha);
                renderer.draw_polyline_aa(&seg, StrokeStyle::new(color, mid_width));
            }

            if u_mid > 0.30 {
                let core_t = ((u_mid - 0.30) / 0.70).clamp(0.0, 1.0);
                let core_alpha = (intensity * 252.0).round() as u8;
                if core_alpha > 0 {
                    let color = blend_color(mint, specular, core_t).with_alpha(core_alpha);
                    renderer.draw_polyline_aa(&seg, StrokeStyle::new(color, core_width));
                }
            }
        }

        // 3. 流光最亮前锋处的局部柔光辉晕，增强边框反光质感。
        let peak_s = (head_s - 0.14 * beam_len).rem_euclid(perimeter);
        let peak = sample_rounded_rect_perimeter(rect, radius, peak_s);
        let dot_radius = (1.6 * scale).clamp(1.0, 3.0);
        let peak_rect = Rect::from_min_max(
            peak - Vec2::splat(dot_radius),
            peak + Vec2::splat(dot_radius),
        );
        renderer.draw_rounded_rect_with_shadow(
            peak_rect,
            dot_radius,
            None,
            None,
            Some(Shadow {
                offset: Vec2::ZERO,
                spread: (0.8 * scale).clamp(0.6, 1.8),
                blur: (7.5 * scale).clamp(4.5, 13.0),
                color: Color32::from_rgba_unmultiplied(142, 255, 222, 118),
            }),
        );
    }

    /// 在执行跳转连线路径上绘制 0.2s 流光脉冲（`progress` ∈ `[0.0, 1.0]`），
    /// 光束沿连线真实等弧长从起点引脚高速滑向终点引脚。
    pub(crate) fn draw_wire_execution_pulse(
        renderer: &mut Renderer<'_>,
        points: &[Vec2],
        progress: f32,
        scale: f32,
    ) {
        if points.len() < 2 || !progress.is_finite() || !scale.is_finite() || scale <= 0.0 {
            return;
        }
        let mut cum = Vec::with_capacity(points.len());
        cum.push(0.0_f32);
        for pair in points.windows(2) {
            let step = pair[0].distance(pair[1]);
            cum.push(cum.last().copied().unwrap_or(0.0) + if step.is_finite() { step } else { 0.0 });
        }
        let total_len = *cum.last().unwrap_or(&0.0);
        if total_len <= 1.0 {
            return;
        }

        let p = progress.clamp(0.0, 1.0);
        let beam_len = (total_len * 0.34)
            .clamp(18.0 * scale, 180.0 * scale)
            .min(total_len * 0.75);
        let head_s = p * (total_len + beam_len);
        let tail_s = head_s - beam_len;
        let vis_start = tail_s.max(0.0);
        let vis_end = head_s.min(total_len);
        if vis_end - vis_start <= 0.5 {
            return;
        }

        const SEGMENTS: usize = 24;
        let mut samples = [Vec2::ZERO; SEGMENTS + 1];
        for (i, slot) in samples.iter_mut().enumerate() {
            let t = i as f32 / SEGMENTS as f32;
            let s = vis_start + (vis_end - vis_start) * t;
            *slot = sample_polyline_at_distance(points, &cum, s);
        }

        let outer_width = (6.2 * scale).clamp(4.0, 11.0);
        let mid_width = (3.0 * scale).clamp(2.2, 5.2);
        let core_width = (1.55 * scale).clamp(1.1, 2.8);

        let emerald = Color32::from_rgb(36, 198, 158);
        let mint = Color32::from_rgb(94, 226, 168);
        let aqua = Color32::from_rgb(156, 255, 224);
        let specular = Color32::from_rgb(245, 255, 252);

        let envelope = |u: f32| -> f32 {
            let rise = (u / 0.84).clamp(0.0, 1.0).powf(2.0);
            let tip = if u > 0.84 {
                let t = ((1.0 - u) / 0.16).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            } else {
                1.0
            };
            rise * tip
        };

        for i in 0..SEGMENTS {
            let s_mid = vis_start + (vis_end - vis_start) * ((i as f32 + 0.5) / SEGMENTS as f32);
            let u_mid = ((s_mid - tail_s) / beam_len).clamp(0.0, 1.0);
            let intensity = envelope(u_mid);
            if intensity <= 0.01 {
                continue;
            }
            let seg = [samples[i], samples[i + 1]];

            let outer_alpha = (intensity * 58.0).round() as u8;
            if outer_alpha > 0 {
                let color = blend_color(emerald, mint, u_mid).with_alpha(outer_alpha);
                renderer.draw_polyline_aa(&seg, StrokeStyle::new(color, outer_width));
            }

            let mid_alpha = (intensity * 220.0).round() as u8;
            if mid_alpha > 0 {
                let color = blend_color(mint, aqua, u_mid).with_alpha(mid_alpha);
                renderer.draw_polyline_aa(&seg, StrokeStyle::new(color, mid_width));
            }

            if u_mid > 0.28 {
                let core_t = ((u_mid - 0.28) / 0.72).clamp(0.0, 1.0);
                let core_alpha = (intensity * 255.0).round() as u8;
                if core_alpha > 0 {
                    let color = blend_color(aqua, specular, core_t).with_alpha(core_alpha);
                    renderer.draw_polyline_aa(&seg, StrokeStyle::new(color, core_width));
                }
            }
        }

        let peak_s = head_s - 0.14 * beam_len;
        if peak_s >= 0.0 && peak_s <= total_len {
            let peak = sample_polyline_at_distance(points, &cum, peak_s);
            let dot_radius = (1.6 * scale).clamp(1.0, 2.8);
            let peak_rect = Rect::from_min_max(
                peak - Vec2::splat(dot_radius),
                peak + Vec2::splat(dot_radius),
            );
            renderer.draw_rounded_rect_with_shadow(
                peak_rect,
                dot_radius,
                None,
                None,
                Some(Shadow {
                    offset: Vec2::ZERO,
                    spread: (0.7 * scale).clamp(0.5, 1.5),
                    blur: (6.0 * scale).clamp(3.8, 10.0),
                    color: Color32::from_rgba_unmultiplied(156, 255, 224, 130),
                }),
            );
        }
    }
}

/// 按累积弧长表 `cum` 在折线上线性插值采样距离 `distance` 处的坐标。
fn sample_polyline_at_distance(points: &[Vec2], cum: &[f32], distance: f32) -> Vec2 {
    if points.is_empty() {
        return Vec2::ZERO;
    }
    if points.len() == 1 || distance <= 0.0 {
        return points[0];
    }
    let total = *cum.last().unwrap_or(&0.0);
    if distance >= total {
        return *points.last().unwrap();
    }
    let idx = cum.partition_point(|&d| d < distance).saturating_sub(1);
    let next = (idx + 1).min(points.len() - 1);
    let seg_len = (cum[next] - cum[idx]).max(f32::EPSILON);
    let t = ((distance - cum[idx]) / seg_len).clamp(0.0, 1.0);
    points[idx].lerp(points[next], t)
}

/// 返回圆角矩形轮廓的总周长，供等弧长流光采样使用。
fn rounded_rect_perimeter_length(rect: Rect, radius: f32) -> f32 {
    let w = (rect.width() - 2.0 * radius).max(0.0);
    let h = (rect.height() - 2.0 * radius).max(0.0);
    2.0 * (w + h) + std::f32::consts::TAU * radius
}

/// 按顺时针弧长 `distance` 在圆角矩形周长上采样坐标（起点为顶边左端圆角切点）。
fn sample_rounded_rect_perimeter(rect: Rect, radius: f32, distance: f32) -> Vec2 {
    let r = radius
        .max(0.0)
        .min(rect.width() * 0.5)
        .min(rect.height() * 0.5);
    let straight_w = (rect.width() - 2.0 * r).max(0.0);
    let straight_h = (rect.height() - 2.0 * r).max(0.0);
    let quarter = std::f32::consts::FRAC_PI_2 * r;
    let total = 2.0 * (straight_w + straight_h) + 4.0 * quarter;
    if total <= f32::EPSILON {
        return rect.min;
    }
    let mut d = distance.rem_euclid(total);

    // 1. 顶边（左 -> 右）
    if d <= straight_w {
        return Vec2::new(rect.min.x + r + d, rect.min.y);
    }
    d -= straight_w;

    // 2. 右上圆角（-PI/2 -> 0）
    if d <= quarter && r > 0.0 {
        let angle = -std::f32::consts::FRAC_PI_2 + d / r;
        let center = Vec2::new(rect.max.x - r, rect.min.y + r);
        return center + Vec2::new(angle.cos(), angle.sin()) * r;
    }
    d -= quarter;

    // 3. 右边（上 -> 下）
    if d <= straight_h {
        return Vec2::new(rect.max.x, rect.min.y + r + d);
    }
    d -= straight_h;

    // 4. 右下圆角（0 -> PI/2）
    if d <= quarter && r > 0.0 {
        let angle = d / r;
        let center = Vec2::new(rect.max.x - r, rect.max.y - r);
        return center + Vec2::new(angle.cos(), angle.sin()) * r;
    }
    d -= quarter;

    // 5. 底边（右 -> 左）
    if d <= straight_w {
        return Vec2::new(rect.max.x - r - d, rect.max.y);
    }
    d -= straight_w;

    // 6. 左下圆角（PI/2 -> PI）
    if d <= quarter && r > 0.0 {
        let angle = std::f32::consts::FRAC_PI_2 + d / r;
        let center = Vec2::new(rect.min.x + r, rect.max.y - r);
        return center + Vec2::new(angle.cos(), angle.sin()) * r;
    }
    d -= quarter;

    // 7. 左边（下 -> 上）
    if d <= straight_h {
        return Vec2::new(rect.min.x, rect.max.y - r - d);
    }
    d -= straight_h;

    // 8. 左上圆角（PI -> 3*PI/2）
    if r > 0.0 {
        let angle = std::f32::consts::PI + (d / r).min(std::f32::consts::FRAC_PI_2);
        let center = Vec2::new(rect.min.x + r, rect.min.y + r);
        return center + Vec2::new(angle.cos(), angle.sin()) * r;
    }
    Vec2::new(rect.min.x + r, rect.min.y)
}

/// 画布文字只按少量二次幂 LOD 光栅化，再将几何变换到精确画布比例。
/// 连续捏合若每帧创建新字号会使共享图集无界增长；行内值编辑的动态重绘会将其放大为进程级内存峰值。
pub(crate) fn draw_zoomed_text(
    renderer: &mut Renderer<'_>,
    origin: Vec2,
    text: &str,
    color: Color32,
    base_font_size: f32,
    canvas_scale: f32,
    max_width: Option<f32>,
) {
    if text.is_empty()
        || !origin.x.is_finite()
        || !origin.y.is_finite()
        || !base_font_size.is_finite()
        || base_font_size <= 0.0
        || !canvas_scale.is_finite()
        || canvas_scale <= 0.0
    {
        return;
    }
    let raster_scale = canvas_scale.log2().round().exp2().clamp(0.125, 8.0);
    let desired_font_size = base_font_size * canvas_scale;
    renderer.draw_text_with_raster_lod(
        origin,
        text,
        color,
        desired_font_size,
        max_width,
        base_font_size * raster_scale,
    );
}

fn sample_wire_curve(start: Vec2, c1: Vec2, c2: Vec2, end: Vec2) -> Vec<Vec2> {
    let control_polygon_length = (c1 - start).length() + (c2 - c1).length() + (end - c2).length();
    let segments = (control_polygon_length / WIRE_TARGET_SEGMENT_LENGTH)
        .ceil()
        .clamp(WIRE_MIN_SEGMENTS as f32, WIRE_MAX_SEGMENTS as f32) as usize;
    let mut points = Vec::with_capacity(segments + 1);
    for index in 0..=segments {
        let t = index as f32 / segments as f32;
        let u = 1.0 - t;
        points.push(
            start * (u * u * u)
                + c1 * (3.0 * u * u * t)
                + c2 * (3.0 * u * t * t)
                + end * (t * t * t),
        );
    }
    points
}

/// 将折线自由端裁剪到以 `center` 为圆心、`radius` 为半径的圆周上，避免线头伸入空心游标圆环内部。
fn trim_polyline_end_at_circle(points: &mut Vec<Vec2>, center: Vec2, radius: f32) {
    if !radius.is_finite() || radius <= 0. || points.len() < 2 {
        return;
    }
    let radius_sq = radius * radius;
    while points.len() >= 2 {
        let end = *points.last().unwrap();
        let prev = points[points.len() - 2];
        if (end - center).length_squared() >= radius_sq {
            return;
        }
        if (prev - center).length_squared() < radius_sq {
            points.pop();
            continue;
        }
        let d = end - prev;
        let f = prev - center;
        let a = d.length_squared();
        if a <= f32::EPSILON {
            points.pop();
            return;
        }
        let b = 2.0 * f.dot(d);
        let c = f.length_squared() - radius_sq;
        let disc = (b * b - 4.0 * a * c).max(0.0).sqrt();
        let t = ((-b - disc) / (2.0 * a)).clamp(0.0, 1.0);
        *points.last_mut().unwrap() = prev + d * t;
        return;
    }
    points.clear();
}

/// 执行端口绘制为带方向折线的紧凑胶囊；轮廓/实心连接态沿用蓝图惯例，
/// 圆角胶囊形成独特执行流形状，无需大型三角播放图标。
fn draw_flow_pin(
    renderer: &mut Renderer<'_>,
    center: Vec2,
    zoom: f32,
    color: Color32,
    connected: bool,
) {
    let interior = Color32::from_rgb(18, 21, 26);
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

const FLOW_HALF: Vec2 = Vec2::new(10., 7.);
const FLOW_CORNER: f32 = FLOW_HALF.y * 2. * 0.44;
const FLOW_STROKE: f32 = 1.8;

fn flow_pin_rect(center: Vec2, zoom: f32) -> Rect {
    Rect::from_min_max(center - FLOW_HALF * zoom, center + FLOW_HALF * zoom)
}

fn flow_chevron(center: Vec2, zoom: f32) -> [Vec2; 3] {
    let half_height = 3.0 * zoom;
    let left = center.x - 2.5 * zoom;
    let tip = center.x + 1.9 * zoom;
    [
        Vec2::new(left, center.y - half_height),
        Vec2::new(tip, center.y),
        Vec2::new(left, center.y + half_height),
    ]
}

/// 判定两个兼容引脚之间是否发生了具体类型的隐式转换（排除通配 `Any`）。
pub(crate) fn is_implicit_conversion(from: PinType, to: PinType) -> bool {
    from != to && !matches!(from, PinType::Any) && !matches!(to, PinType::Any)
}

fn blend_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0., 1.);
    let mix = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// 在拖拽隐式转换连线时于液桥上方绘制紧凑类型转换提示胶囊（如「整数 → 字符串」）。
fn draw_implicit_conversion_badge(
    renderer: &mut Renderer<'_>,
    anchor: Vec2,
    from: PinType,
    to: PinType,
    scale: f32,
    opacity: f32,
) {
    let clamped = opacity.clamp(0., 1.);
    if clamped <= 0.02 {
        return;
    }
    let label = format!("{} → {}", from.label(), to.label());
    let badge_scale = scale.clamp(0.75, 1.35);
    let font_size = 10.5 * badge_scale;
    let pad_x = 7.0 * badge_scale;
    let height = 20.0 * badge_scale;
    let approx_width = label
        .chars()
        .map(|ch| if ch.is_ascii() { 0.58 } else { 1.08 })
        .sum::<f32>()
        * font_size;
    let width = approx_width + pad_x * 2.0 + 4.0 * badge_scale;
    let center = anchor + Vec2::new(0., -(20.0 * badge_scale + height * 0.5));
    let rect = Rect::from_center_size(center, Vec2::new(width, height));
    let accent = pin_color(to);
    let bg = Color32::from_rgba_unmultiplied(19, 23, 30, (242. * clamped).round() as u8);
    let border = accent.with_alpha((205. * clamped).round() as u8);
    let text_color = Color32::from_rgba_unmultiplied(232, 238, 248, (250. * clamped).round() as u8);
    renderer.draw_rounded_rect(
        rect,
        height * 0.45,
        Some(bg),
        Some(StrokeStyle::new(border, 1.1 * badge_scale)),
    );
    renderer.draw_text(
        Vec2::new(rect.min.x + pad_x, rect.min.y + 3.5 * badge_scale),
        &label,
        text_color,
        font_size,
        None,
    );
}

pub fn pin_color(data_type: PinType) -> Color32 {
    match data_type {
        PinType::Flow => Color32::from_rgb(245, 245, 245),
        PinType::Boolean => Color32::from_rgb(176, 0, 16),
        PinType::Integer => Color32::from_rgb(0, 152, 170),
        PinType::Number => Color32::from_rgb(74, 174, 42),
        PinType::String => Color32::from_rgb(232, 0, 174),
        PinType::Text => Color32::from_rgb(214, 67, 160),
        PinType::Color => Color32::from_rgb(0, 111, 216),
        PinType::Name => Color32::from_rgb(198, 113, 255),
        PinType::Vector => Color32::from_rgb(225, 170, 41),
        PinType::Object => Color32::from_rgb(71, 126, 219),
        PinType::Any => Color32::from_rgb(82, 176, 230),
        PinType::Handle => Color32::from_rgb(166, 120, 226),
        PinType::Resource => Color32::from_rgb(220, 172, 87),
        PinType::Bytes => Color32::from_rgb(103, 197, 196),
        PinType::NamedType(_) | PinType::LibraryType { .. } => Color32::from_rgb(56, 184, 166),
        PinType::ImportedType { .. } | PinType::ImportedLibraryType { .. } => {
            Color32::from_rgb(111, 197, 185)
        }
    }
}

/// 同一节点在节点库、画布、层级和属性面板使用同一流程符号。
pub(crate) fn flow_control_icon(template: NodeTemplate) -> Option<eui::IconRef> {
    use cell_icons::builtin::editor as icons;
    Some(match template {
        NodeTemplate::SwitchOnInt => icons::SWITCH_ON_INT,
        NodeTemplate::SwitchOnString => icons::SWITCH_ON_STRING,
        NodeTemplate::DoN => icons::DO_N,
        NodeTemplate::DoOnce => icons::DO_ONCE,
        NodeTemplate::FlipFlop => icons::FLIP_FLOP,
        NodeTemplate::ForLoop => icons::FOR_LOOP,
        NodeTemplate::ForLoopWithBreak => icons::FOR_LOOP_WITH_BREAK,
        NodeTemplate::Gate => icons::GATE,
        NodeTemplate::MultiGate => icons::MULTI_GATE,
        NodeTemplate::Sequence => icons::SEQUENCE,
        NodeTemplate::WhileLoop => icons::WHILE_LOOP,
        _ => return None,
    })
}

pub(crate) fn default_header_icon(template: NodeTemplate) -> Option<eui::IconRef> {
    use cell_icons::builtin::editor as icons;
    match template {
        NodeTemplate::BeginPlay => Some(icons::NODE),
        NodeTemplate::InputEvent => Some(icons::INPUT_KEYBOARD),
        NodeTemplate::Timeline => Some(icons::DELAY),
        NodeTemplate::MathExpression => Some(icons::MATH_EXPRESSION),
        _ => flow_control_icon(template),
    }
}

pub fn template_color(template: NodeTemplate, enabled: bool) -> Color32 {
    let color = match template {
        NodeTemplate::ArrayMake
        | NodeTemplate::ArrayGet
        | NodeTemplate::ArraySet
        | NodeTemplate::StructMake
        | NodeTemplate::StructGet
        | NodeTemplate::StructSet
        | NodeTemplate::EnumConst
        | NodeTemplate::EnumIs => Color32::from_rgb(56, 115, 127),
        NodeTemplate::BeginPlay | NodeTemplate::InputEvent => Color32::from_rgb(121, 49, 60),
        NodeTemplate::Branch
        | NodeTemplate::ForEach
        | NodeTemplate::SwitchOnInt
        | NodeTemplate::SwitchOnString
        | NodeTemplate::DoN
        | NodeTemplate::DoOnce
        | NodeTemplate::FlipFlop
        | NodeTemplate::ForLoop
        | NodeTemplate::ForLoopWithBreak
        | NodeTemplate::Gate
        | NodeTemplate::MultiGate
        | NodeTemplate::Sequence
        | NodeTemplate::WhileLoop => Color32::from_rgb(52, 71, 94),
        NodeTemplate::Boolean => Color32::from_rgb(94, 54, 57),
        NodeTemplate::Integer => Color32::from_rgb(34, 102, 111),
        NodeTemplate::Float => Color32::from_rgb(37, 111, 101),
        NodeTemplate::String | NodeTemplate::Text | NodeTemplate::Name => {
            Color32::from_rgb(88, 55, 107)
        }
        NodeTemplate::Color => Color32::from_rgb(35, 77, 131),
        NodeTemplate::Vector => Color32::from_rgb(117, 85, 32),
        NodeTemplate::Object => Color32::from_rgb(47, 76, 129),
        NodeTemplate::Add | NodeTemplate::Multiply | NodeTemplate::MathExpression => {
            Color32::from_rgb(37, 88, 95)
        }
        NodeTemplate::PrintString => Color32::from_rgb(88, 61, 106),
        NodeTemplate::Delay => Color32::from_rgb(118, 82, 37),
        NodeTemplate::Timeline => Color32::from_rgb(133, 76, 30),
        NodeTemplate::FormatText | NodeTemplate::Append => Color32::from_rgb(53, 103, 138),
        NodeTemplate::GetLocal
        | NodeTemplate::SetLocal
        | NodeTemplate::GetVariable
        | NodeTemplate::SetVariable => Color32::from_rgb(37, 111, 101),
        NodeTemplate::SelfValue | NodeTemplate::OwnerValue | NodeTemplate::GetBinding => {
            Color32::from_rgb(47, 76, 129)
        }
        NodeTemplate::EventParameter | NodeTemplate::EmitEvent => Color32::from_rgb(121, 49, 60),
        NodeTemplate::WaitEvent => Color32::from_rgb(118, 82, 37),
        NodeTemplate::FunctionEntry | NodeTemplate::Return => Color32::from_rgb(84, 57, 116),
        NodeTemplate::Yield => Color32::from_rgb(52, 71, 94),
        NodeTemplate::Convert
        | NodeTemplate::Compare
        | NodeTemplate::Subtract
        | NodeTemplate::Divide
        | NodeTemplate::Not => Color32::from_rgb(37, 88, 95),
        NodeTemplate::HostQuery | NodeTemplate::HostCommand | NodeTemplate::HostTask => {
            Color32::from_rgb(53, 103, 138)
        }
        NodeTemplate::LibraryCall
        | NodeTemplate::CallFunction
        | NodeTemplate::CallTask
        | NodeTemplate::PublicCall => Color32::from_rgb(88, 61, 106),
        NodeTemplate::GetPublicProperty | NodeTemplate::SetPublicProperty => {
            Color32::from_rgb(74, 100, 65)
        }
        NodeTemplate::SubscribePublicSignal => Color32::from_rgb(124, 61, 77),
    };
    if enabled {
        color
    } else {
        Color32::from_rgb(
            (color.r() as f32 * 0.48) as u8,
            (color.g() as f32 * 0.48) as u8,
            (color.b() as f32 * 0.48) as u8,
        )
    }
}

/// 复用现有蓝图应用的 GPU 网格渲染器与 shader；每个文档独立持有目标，分屏互不覆盖。
pub struct BlueprintGrid {
    pub image: cell_graphics::paint_image::ExternalImageId,
    device: Option<std::sync::Arc<wgpu::Device>>,
    renderer: Option<render::UiGridRenderer>,
    format: Option<wgpu::TextureFormat>,
}
impl Default for BlueprintGrid {
    fn default() -> Self {
        Self {
            image: cell_graphics::paint_image::ExternalImageId::new(),
            device: None,
            renderer: None,
            format: None,
        }
    }
}
pub fn grid_style() -> render::UiGridStyle {
    render::UiGridStyle {
        background: Color32::from_rgb(40, 49, 59),
        minor_line: Color32::from_rgb(70, 81, 94),
        major_line: Color32::from_rgb(113, 128, 146),
        axis_x: Color32::from_rgba_unmultiplied(0, 0, 0, 0),
        axis_y: Color32::from_rgba_unmultiplied(0, 0, 0, 0),
        minor_opacity: 0.24,
        major_opacity: 0.34,
        axis_opacity: 0.0,
        major_interval: 4.0,
        minor_line_width: 0.48,
        minor_line_total_width: 0.9,
        major_line_width: 0.68,
        major_line_total_width: 1.4,
    }
}
/// 蓝图画布 GPU 编码帧上下文，使蓝图前端不依赖具体窗口宿主（如 `eui_winit`）。
pub struct BlueprintGpuFrame<'a, 'ctx> {
    pub context: &'a render::core::context::RenderContext<'ctx>,
    pub encoder: &'a mut wgpu::CommandEncoder,
    pub pins: &'a mut render::core::resource_budget::FramePins,
    pub images: &'a mut render::ui::external_image::ExternalImageRegistry,
    pub resources: &'a mut render::core::frame_resources::FrameResourceBudget,
    pub scale_factor: f32,
}

impl BlueprintGrid {
    pub fn encode_with_mesh(
        &mut self,
        frame: &mut BlueprintGpuFrame<'_, '_>,
        bounds: Rect,
        origin: Vec2,
        scale: f32,
        mesh: Option<&render::UiMeshRenderer>,
    ) -> Result<(), String> {
        let size = bounds.size();
        if size.x <= 0. || size.y <= 0. || !scale.is_finite() || scale <= 0. {
            return Ok(());
        }
        let format = frame
            .context
            .surface_config()
            .ok_or("网格需要已配置的绘图表面")?
            .format;
        let device = frame.context.shared_device();
        if self
            .device
            .as_ref()
            .is_none_or(|old| !std::sync::Arc::ptr_eq(old, &device))
            || self.format != Some(format)
        {
            self.renderer = Some(render::UiGridRenderer::new(frame.context));
            self.device = Some(device);
            self.format = Some(format);
        }
        let width = (size.x * frame.scale_factor).ceil().max(1.) as u32;
        let height = (size.y * frame.scale_factor).ceil().max(1.) as u32;
        use render::ui::external_image::ExternalImageEncoding;
        // 缓存与动态路径使用同一 Host 混合空间；不透明 Unorm 层含显示编码像素，须标记来源，sRGB 附件采样时已自动解码。
        let encoding = if format.is_srgb() {
            ExternalImageEncoding::LinearPremultiplied
        } else {
            ExternalImageEncoding::SrgbEncodedOpaque
        };
        let target = match frame.images.get(self.image) {
            Some(target)
                if target.size() == (width, height)
                    && target.format() == format
                    && target.encoding() == encoding =>
            {
                target.clone()
            }
            _ => frame
                .images
                .create_target_with_encoding(self.image, width, height, format, encoding)
                .map_err(|e| e.to_string())?,
        };
        let grid = self.renderer.as_mut().ok_or("网格渲染器未初始化")?;
        grid.set_srgb_encoded_output(encoding == ExternalImageEncoding::SrgbEncodedOpaque);
        grid.update_state(
            frame.context,
            render::UiGridState::new(
                Rect::from_min_max(Vec2::ZERO, Vec2::new(width as f32, height as f32)),
                (bounds.min - origin) / scale,
                scale * frame.scale_factor,
            )
            .with_style(grid_style())
            .with_device_scale_factor(frame.scale_factor),
        );
        if let Some(mesh) = mesh {
            // 单个不透明目标保留网格→连线→节点顺序，避免额外 Alpha 合成层或第二张视口尺寸纹理。
            mesh.encode_to_view_with_grid(
                frame.encoder,
                target.view(),
                wgpu::Color::TRANSPARENT,
                Some(grid),
            );
            return Ok(());
        }
        let mut pass = frame
            .encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cell-editor.blueprint-grid"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target.view(),
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        grid.draw(&mut pass);
        Ok(())
    }
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analytic_data_pin_keeps_its_hit_center_radius_color_and_stroke_at_every_zoom() {
        let mut document = BlueprintEditor::new();
        let id = document.add_node(NodeTemplate::PrintString, Vec2::new(12., 34.));
        let node = document.node(id).unwrap();
        let mut font = eui::FontAtlas::default();
        for scale in [0.16, 1., 2.] {
            let origin = Vec2::new(23., 41.);
            let mut r = Renderer::new(&mut font, None);
            BlueprintPaint::draw_node(
                &mut r,
                &document,
                Rect::from_min_max(Vec2::splat(-1000.), Vec2::splat(2000.)),
                node,
                false,
                node.position,
                (origin, scale),
            );
            let mesh = r.into_mesh();
            let outline: Vec<_> = mesh
                .vertices
                .iter()
                .filter(|v| v.color == pin_color(PinType::String) && v.mode == -2.)
                .collect();
            assert_eq!(outline.len(), 4, "one analytic outline quad per data pin");
            let center = outline.iter().fold(Vec2::ZERO, |sum, v| sum + v.pos) * 0.25;
            assert!(
                (center
                    - BlueprintPaint::pin_screen_position(node, node.position, 1, origin, scale)
                        .unwrap())
                .length()
                    < 0.0001
            );
            for v in outline {
                for (actual, expected) in
                    v.data
                        .into_iter()
                        .zip([5.5 * scale, 5.5 * scale, 5.5 * scale, 2.3 * scale])
                {
                    assert!((actual - expected).abs() < 0.0001);
                }
            }
        }
    }

    #[test]
    fn variable_get_capsules_share_the_output_anchor_across_renames_and_zoom() {
        for template in [NodeTemplate::GetVariable, NodeTemplate::GetLocal] {
            let mut document = BlueprintEditor::new();
            let id = document.add_node(template, Vec2::new(30., 10.));
            // A bound Get receives its data output from the declaration signature.
            document.node_mut(id).unwrap().dynamic_pins = NodeTemplate::Float.pins().to_vec();
            let node = document.node(id).unwrap();
            let mut font = eui::FontAtlas::default();
            let mut renderer = Renderer::new(&mut font, None);
            BlueprintPaint::draw_node_with_header(
                &mut renderer,
                &document,
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(800.)),
                node,
                true,
                node.position,
                (Vec2::ZERO, 1.),
                NodeHeader {
                    title: Some("Get 速度"),
                    icon: None,
                },
            );
            let mesh = renderer.into_mesh();
            assert!(
                mesh.vertices
                    .iter()
                    .any(|v| v.color == Color32::from_rgb(81, 202, 237))
            );
            assert!(
                !mesh
                    .vertices
                    .iter()
                    .any(|v| v.color == template_color(template, true))
            );
            assert_eq!(BlueprintPaint::get_name(node, Some("Get 速度")), "速度");
            for scale in [0.5, 1., 2.] {
                let bounds =
                    |name| BlueprintPaint::get_rect(node, Some(name), node.position * scale, scale);
                let short = bounds("Get X");
                let long = bounds("Get HorizontalSpeed");
                assert!(short.width() < long.width());
                assert_eq!(short.max, long.max);
                assert_eq!(short.height(), 28. * scale);
                let output =
                    BlueprintPaint::pin_screen_position(node, node.position, 0, Vec2::ZERO, scale)
                        .unwrap();
                assert_eq!(output, Vec2::new(short.max.x, short.min.y + 14. * scale));
            }
        }
    }

    #[test]
    fn selected_node_has_distinct_perimeter_and_inset_header() {
        let mut document = BlueprintEditor::new();
        let id = document.add_node(NodeTemplate::Float, Vec2::new(12., 34.));
        let node = document.node(id).unwrap();
        let mut font = eui::FontAtlas::default();
        let normal_perimeter = Color32::from_rgb(58, 64, 74);
        let selected_perimeter = Color32::from_rgb(81, 202, 237);
        let mut has_normal_perimeter = [false, false];
        let mut has_selected_perimeter = [false, false];
        for (index, selected) in [false, true].into_iter().enumerate() {
            let mut renderer = Renderer::new(&mut font, None);
            BlueprintPaint::draw_node(
                &mut renderer,
                &document,
                Rect::from_min_max(Vec2::splat(-1000.), Vec2::splat(2000.)),
                node,
                selected,
                node.position,
                (Vec2::new(23., 41.), 1.),
            );
            let mesh = renderer.into_mesh();
            let header = mesh
                .vertices
                .iter()
                .find(|v| v.color == template_color(node.template, node.enabled))
                .unwrap();
            let half = Vec2::new(header.data[0], header.data[1]);
            let fill_min = header.pos - header.uv - half;
            let node_min = Vec2::new(23., 41.) + node.position;
            let inset = if selected { 1.0 } else { 0.6 };
            assert!((fill_min - node_min - Vec2::splat(inset)).length() < 0.001);
            assert!((half.x * 2.0 - (node.size.x - 2.0 * inset)).abs() < 0.001);
            has_normal_perimeter[index] = mesh
                .vertices
                .iter()
                .any(|vertex| vertex.mode == -2. && vertex.color == normal_perimeter);
            has_selected_perimeter[index] = mesh
                .vertices
                .iter()
                .any(|vertex| vertex.mode == -2. && vertex.color == selected_perimeter);
        }
        assert!(has_normal_perimeter[0]);
        assert!(!has_selected_perimeter[0]);
        assert!(!has_normal_perimeter[1]);
        assert!(has_selected_perimeter[1]);
    }

    #[test]
    fn hover_adds_one_type_colored_shadow_behind_the_original_pin() {
        let mut font = eui::FontAtlas::default();
        for kind in [PinType::Flow, PinType::Boolean, PinType::String] {
            for connected in [false, true] {
                let mut draw = |hovered| {
                    let mut renderer = Renderer::new(&mut font, None);
                    BlueprintPaint::draw_pin_marker(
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
    fn fusion_and_release_keep_the_source_pin_type_color() {
        let mut font = eui::FontAtlas::default();
        for kind in [
            PinType::String,
            PinType::Text,
            PinType::Boolean,
            PinType::Number,
        ] {
            let mut renderer = Renderer::new(&mut font, None);
            BlueprintPaint::draw_wire_fusion_overlay(
                &mut renderer,
                Vec2::new(20., 20.),
                Vec2::new(32., 20.),
                Some(true),
                1.,
                kind,
            );
            BlueprintPaint::draw_wire_fusion_fade(
                &mut renderer,
                Vec2::new(32., 20.),
                Vec2::new(32., 20.),
                Some(true),
                1.,
                kind,
                0.5,
            );
            let mesh = renderer.into_mesh();
            let expected = pin_color(kind).to_rgba();
            assert_eq!(mesh.vertices.len(), 8);
            assert!(
                mesh.vertices
                    .iter()
                    .all(|v| v.color.to_rgba()[..3] == expected[..3])
            );
        }
    }

    #[test]
    fn coincident_fusion_matches_original_pin_including_smooth_min_expansion() {
        for scale in [0.25, 0.5, 1., 2.] {
            let shape = WireFusion::at(0., scale);
            assert_eq!(shape.cursor_radius, 5.5 * scale);
            assert_eq!(shape.target_radius, 5.5 * scale);
            // 相同圆盘中心重合时，GPU 场半径为 r + k/4。
            let actual_radius = shape.target_radius + shape.softness * 0.25;
            assert!((actual_radius / scale - 5.5).abs() < 0.03);
            assert!(shape.connected);
        }
    }

    #[test]
    fn default_fusion_joins_at_close_range_and_limits_growth_to_fourteen_percent() {
        let near = WireFusion::at(12., 1.);
        assert!(near.connected);
        assert!(!WireFusion::at(18.5, 1.).connected);
        for i in 0..=37 {
            let shape = WireFusion::at(i as f32 * 0.5, 1.);
            assert!(shape.target_radius <= 5.5 * 1.14);
        }
        assert!((near.target_radius / 5.5 - 1.14).abs() < 0.0001);
    }

    #[test]
    fn fusion_range_adapts_to_zoom_and_magnetic_tip_pulls_smoothly() {
        assert_eq!(WireFusion::range_for_scale(1.0), 48.0);
        assert_eq!(WireFusion::range_for_scale(0.5), 24.0);
        assert_eq!(WireFusion::range_for_scale(0.2), 9.6);
        assert_eq!(WireFusion::range_for_scale(2.0), 96.0);
        assert_eq!(WireFusion::range_for_scale(3.0), 144.0);

        let endpoint = Vec2::new(100.0, 50.0);
        let far = endpoint + Vec2::new(48.0, 0.0);
        assert_eq!(WireFusion::magnetic_tip(far, endpoint, 1.0), far);

        let mid = endpoint + Vec2::new(10.0, 0.0);
        let pulled = WireFusion::magnetic_tip(mid, endpoint, 1.0);
        assert!(pulled.x < mid.x && pulled.x > endpoint.x);
        assert_eq!(pulled.y, endpoint.y);

        assert_eq!(WireFusion::magnetic_tip(endpoint, endpoint, 1.0), endpoint);
    }

    #[test]
    fn flow_fusion_preserves_chevron_and_implicit_conversion_blends_with_badge() {
        let mut font = eui::FontAtlas::default();
        // Flow 融合除 SDF Quad 外，应叠加执行流方向折线避免圆形吞掉箭头。
        let mut flow_renderer = Renderer::new(&mut font, None);
        BlueprintPaint::draw_wire_fusion_overlay_with_conversion(
            &mut flow_renderer,
            Vec2::new(20.0, 20.0),
            Vec2::new(34.0, 20.0),
            Some(true),
            1.0,
            PinType::Flow,
            Some(PinType::Flow),
            None,
        );
        let flow_mesh = flow_renderer.into_mesh();
        assert!(flow_mesh.vertices.iter().any(|v| v.mode < -3.5));
        assert!(
            flow_mesh.vertices.len() > 4,
            "Flow fusion should preserve directional chevron strokes"
        );

        // 隐式转换（Integer -> String）应触发颜色混合并绘制转换提示胶囊与文字。
        assert!(is_implicit_conversion(PinType::Integer, PinType::String));
        assert!(!is_implicit_conversion(PinType::Integer, PinType::Integer));
        assert!(!is_implicit_conversion(PinType::Any, PinType::String));

        let mut conv_renderer = Renderer::new(&mut font, None);
        BlueprintPaint::draw_wire_fusion_overlay_with_conversion(
            &mut conv_renderer,
            Vec2::new(20.0, 20.0),
            Vec2::new(34.0, 20.0),
            Some(true),
            1.0,
            PinType::Integer,
            Some(PinType::String),
            Some((PinType::Integer, PinType::String)),
        );
        let conv_mesh = conv_renderer.into_mesh();
        let sdf_vertex = conv_mesh
            .vertices
            .iter()
            .find(|v| v.mode < -3.5)
            .expect("should emit SDF fusion quad");
        assert_ne!(
            sdf_vertex.color.to_rgba()[..3],
            pin_color(PinType::Integer).to_rgba()[..3],
            "implicit conversion should blend source and target pin colors"
        );
        assert!(
            !conv_mesh.glyphs.is_empty(),
            "implicit conversion should render a type conversion badge"
        );
    }

    #[test]
    fn incompatible_pin_uses_one_zoom_scaled_midpoint_brush() {
        let endpoint = Vec2::new(100.0, 50.0);
        let mut font = eui::FontAtlas::default();
        for (scale, separation) in [(0.5, 8.0), (1.0, 16.0), (3.0, 48.0), (1.0, 0.0)] {
            let pointer = endpoint + Vec2::new(separation, 0.0);
            let mut renderer = Renderer::new(&mut font, None);
            BlueprintPaint::draw_wire_fusion_overlay(
                &mut renderer,
                pointer,
                endpoint,
                Some(false),
                scale,
                PinType::Integer,
            );
            let mesh = renderer.into_mesh();
            assert!(!mesh.vertices.is_empty());
            assert!(mesh.vertices.iter().all(|v| v.mode < 13.5));
            let [eui::UiPostProcessEffect::LiquifyBulge(brushes)] =
                mesh.post_process.effects.as_slice()
            else {
                panic!("expected a radial liquify effect");
            };
            assert_eq!(brushes.len(), 1);
            let brush = brushes[0];
            let offset = if separation == 0. {
                -6.65 * scale
            } else {
                separation * 0.5
            };
            assert!(brush.pos.distance(endpoint + Vec2::new(offset, 0.)) < 0.001);
            // 用户设定的平滑上限应限制实际半径。
            assert!((brush.radius / scale - 38. / (38_f32 / 15.083334).hypot(1.)).abs() < 0.001);
            assert!(brush.pressure > 0. && brush.pressure <= 0.67);
            assert_eq!(brush.coefficient, 0.77);
            assert_eq!(brush.iterations, 2);
        }
    }

    #[test]
    fn repulsion_brush_limit_changes_radius_without_moving_the_brush() {
        let mut font = eui::FontAtlas::default();
        let mut tuning = PinEffectsTuning::DEFAULT;
        let effect = Repulsion::new(
            Vec2::new(12., 0.),
            (Vec2::ZERO, PinType::Boolean),
            None,
            1.,
            tuning.repulsion,
        );
        let mut previous = 0.;
        for limit in [4., 26. / 3., 16., 0.] {
            tuning.set(
                crate::pin_effects::PinEffectParameter::RepulsionBrushLimit,
                limit,
            );
            let mut renderer = Renderer::new(&mut font, None);
            let brush =
                BlueprintPaint::push_repulsion_brush(&mut renderer, effect, 1., tuning.repulsion)
                    .unwrap();
            assert_eq!(brush.pos, effect.center);
            assert!(brush.radius > previous);
            if limit == 0. {
                assert_eq!(brush.radius, tuning.repulsion.brush_size);
            } else {
                assert!(brush.radius < limit);
            }
            previous = brush.radius;
        }
    }

    #[test]
    fn disabled_repulsion_leaves_the_same_raw_tip_and_skips_post_processing() {
        use crate::pin_effects::PinEffectParameter;

        let endpoint = Vec2::new(100.0, 50.0);
        let pointer = endpoint + Vec2::new(16.0, 0.0);
        let mut font = eui::FontAtlas::default();
        let mut draw = |target, tuning: PinEffectsTuning| {
            let mut renderer = Renderer::new(&mut font, None);
            BlueprintPaint::draw_wire_repulsion_overlay(
                &mut renderer,
                Repulsion::new(
                    pointer,
                    (target, PinType::Integer),
                    None,
                    1.,
                    tuning.repulsion,
                ),
                1.0,
                PinType::Integer,
                1.0,
                tuning.repulsion,
            );
            renderer.into_mesh()
        };

        let baseline = draw(endpoint, PinEffectsTuning::DEFAULT);
        assert!(!baseline.post_process.is_empty());
        let (min, max) = baseline
            .vertices
            .iter()
            .fold((pointer, pointer), |(min, max), vertex| {
                let pos = vertex.pos;
                (
                    Vec2::new(min.x.min(pos.x), min.y.min(pos.y)),
                    Vec2::new(max.x.max(pos.x), max.y.max(pos.y)),
                )
            });
        let center = min.lerp(max, 0.5);
        assert!(center.distance(pointer) < 0.001);
        for &parameter in PinEffectParameter::ALL.iter().filter(|parameter| {
            parameter.group() == crate::pin_effects::PinEffectGroup::Repulsion
                && **parameter != PinEffectParameter::RepulsionRange
                && **parameter != PinEffectParameter::RepulsionBrushLimit
                && **parameter != PinEffectParameter::RepulsionMinGap
                && **parameter != PinEffectParameter::RepulsionFusionPressure
        }) {
            let mut tuning = PinEffectsTuning::DEFAULT;
            assert!(tuning.set(parameter, 0.0));
            let mesh = draw(endpoint, tuning);
            assert_eq!(mesh.vertices, baseline.vertices);
            assert!(mesh.post_process.is_empty());
        }

        let far = draw(endpoint - Vec2::new(64.0, 0.0), PinEffectsTuning::DEFAULT);
        assert!(far.post_process.is_empty());
    }

    #[test]
    fn dragging_wire_stops_at_its_raw_tip_circle() {
        let pointer = Vec2::new(100.0, 50.0);
        let mut points = vec![Vec2::new(0.0, 50.0), Vec2::new(50.0, 50.0), pointer];
        trim_polyline_end_at_circle(&mut points, pointer, REPULSION_TIP_RADIUS);
        let trimmed_end = *points.last().unwrap();
        assert!((trimmed_end.distance(pointer) - REPULSION_TIP_RADIUS).abs() < 0.001);
        assert!(trimmed_end.x < pointer.x);
    }

    #[test]
    fn ue_pin_palette_keeps_data_types_visually_distinct() {
        let colors = [
            pin_color(PinType::Flow),
            pin_color(PinType::Boolean),
            pin_color(PinType::Integer),
            pin_color(PinType::Number),
            pin_color(PinType::String),
            pin_color(PinType::Text),
            pin_color(PinType::Color),
            pin_color(PinType::Name),
            pin_color(PinType::Vector),
            pin_color(PinType::Object),
        ];
        for (index, color) in colors.iter().enumerate() {
            assert!(!colors[..index].contains(color));
        }
        assert_eq!(pin_color(PinType::Flow), Color32::from_rgb(245, 245, 245));
        assert_eq!(pin_color(PinType::Boolean), Color32::from_rgb(176, 0, 16));
        assert_eq!(pin_color(PinType::Integer), Color32::from_rgb(0, 152, 170));
        assert_eq!(pin_color(PinType::Number), Color32::from_rgb(74, 174, 42));
        assert_eq!(pin_color(PinType::String), Color32::from_rgb(232, 0, 174));
        assert_eq!(pin_color(PinType::Text), Color32::from_rgb(214, 67, 160));
        assert_eq!(pin_color(PinType::Color), Color32::from_rgb(0, 111, 216));
        assert_eq!(pin_color(PinType::Name), Color32::from_rgb(198, 113, 255));
        assert_eq!(pin_color(PinType::Vector), Color32::from_rgb(225, 170, 41));
        assert_eq!(pin_color(PinType::Object), Color32::from_rgb(71, 126, 219));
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

    #[test]
    fn short_wire_shape_is_invariant_under_zoom() {
        let start = Vec2::new(120., 20.);
        let end = Vec2::new(150., 220.);
        let handle = 90. * 0.52;
        let c1 = start + Vec2::new(handle, 0.);
        let c2 = end - Vec2::new(handle, 0.);
        let origin = Vec2::new(320., 140.);
        for scale in [0.1, 0.5, 1., 2., 8.] {
            let points = BlueprintPaint::wire_points_at_scale(
                origin + start * scale,
                origin + end * scale,
                scale,
            );
            let segments = points.len() - 1;
            for (index, point) in points.iter().enumerate() {
                let t = index as f32 / segments as f32;
                let u = 1. - t;
                let expected = start * (u * u * u)
                    + c1 * (3. * u * u * t)
                    + c2 * (3. * u * t * t)
                    + end * (t * t * t);
                assert!(((*point - origin) / scale).distance(expected) < 0.002);
            }
        }
    }

    #[test]
    fn wire_curve_sampling_adapts_to_screen_length() {
        let short = sample_wire_curve(
            Vec2::ZERO,
            Vec2::new(30.0, 0.0),
            Vec2::new(60.0, 20.0),
            Vec2::new(90.0, 20.0),
        );
        let long = sample_wire_curve(
            Vec2::ZERO,
            Vec2::new(260.0, 0.0),
            Vec2::new(540.0, 180.0),
            Vec2::new(800.0, 180.0),
        );

        assert_eq!(short.len(), WIRE_MIN_SEGMENTS + 1);
        assert!(long.len() > short.len());
        assert!(long.len() <= WIRE_MAX_SEGMENTS + 1);
        assert_eq!(short.first().copied(), Some(Vec2::ZERO));
        assert_eq!(short.last().copied(), Some(Vec2::new(90.0, 20.0)));
    }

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

        for fixed in [NodeTemplate::Branch, NodeTemplate::DoOnce, NodeTemplate::Gate] {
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
    fn math_expression_node_has_header_icon_and_non_overlapping_formula_pill() {
        let mut document = BlueprintEditor::new();
        let id = document.add_node(NodeTemplate::MathExpression, Vec2::new(100.0, 120.0));
        let node = document.node(id).unwrap();

        assert_eq!(
            default_header_icon(NodeTemplate::MathExpression),
            Some(cell_icons::builtin::editor::MATH_EXPRESSION)
        );
        let field = BlueprintPaint::inline_value_field(node).expect("数学表达式节点应支持内联公式字段");
        assert_eq!(field.field, Field::MathExpression);

        let pill = BlueprintPaint::value_rect(node, node.position, Vec2::ZERO, 1.0)
            .expect("数学表达式节点应绘制底部公式预览条");
        let last_pin_y = (0..node.pin_count())
            .filter_map(|index| {
                BlueprintPaint::pin_screen_position(node, node.position, index, Vec2::ZERO, 1.0)
            })
            .map(|point| point.y)
            .fold(0.0_f32, f32::max);
        assert!(pill.min.y >= last_pin_y + 10.0, "公式预览条不得遮挡任何引脚");
        assert!(pill.max.y <= node.position.y + node.size.y - 4.0);
    }
}
