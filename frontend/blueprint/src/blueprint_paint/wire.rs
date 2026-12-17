//! 常规、路由与拖动连线的曲线采样、裁剪和描边。
use crate::blueprint_theme::CanvasColors;
use blueprint_editor::{NodeId, PinDirection, PinType};
use eui::{Renderer, StrokeStyle};
use math::{Color32, Rect, Vec2};

use super::{BlueprintPaint, is_implicit_conversion};
use crate::blueprint_theme::BlueprintCanvasTheme;

const WIRE_MIN_SEGMENTS: usize = BlueprintCanvasTheme::DEFAULT.wire_min_segments;
const WIRE_MAX_SEGMENTS: usize = BlueprintCanvasTheme::DEFAULT.wire_max_segments;
const WIRE_TARGET_SEGMENT_LENGTH: f32 = BlueprintCanvasTheme::DEFAULT.wire_target_segment_length;
const WIRE_CORE_WIDTH: f32 = BlueprintCanvasTheme::DEFAULT.wire_core_width;
const WIRE_FEATHER_WIDTH: f32 = BlueprintCanvasTheme::DEFAULT.wire_feather_width;
const WIRE_FEATHER_ALPHA_SCALE: f32 = BlueprintCanvasTheme::DEFAULT.wire_feather_alpha_scale;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum WireEmphasis {
    Normal,
    Hover,
    Selected,
}

/// 拖线期间感应目标引脚的动态曲度对齐参数。
#[derive(Clone, Copy, Debug)]
pub(crate) struct DragWireSense {
    /// 目标引脚坐标（屏幕空间）。
    pub endpoint: Vec2,
    /// 目标引脚方向，用于确定理想入线切线方向。
    pub target_direction: PinDirection,
    /// 目标引脚是否与源引脚兼容。
    pub compatible: bool,
    /// 感应强度 `0.0..=1.0`，随距离平滑渐变以避免曲度突变。
    pub strength: f32,
}

/// 拖线自动避让的节点障碍矩形（屏幕空间）及跨中线防抖滞回偏好。
#[derive(Clone, Copy, Debug)]
pub(crate) struct WireObstacle {
    pub id: NodeId,
    pub rect: Rect,
    /// 上一帧绕行侧偏好（`Some(true)` = 上方，`Some(false)` = 下方）。
    pub prefer_above: Option<bool>,
}

/// 拖线避让与动态曲度求解结果。
#[derive(Clone, Debug)]
pub(crate) struct DragWireRouteResult {
    pub points: Vec<Vec2>,
    pub chosen_sides: Vec<(NodeId, bool)>,
}

impl BlueprintPaint {
    // Shrink with the canvas below 1:1 without losing a thin wire at overview
    // zoom. Zooming in should not turn the stroke into a wide ribbon.
    pub(crate) fn wire_scale(scale: f32) -> f32 {
        scale.clamp(0.32, 1.)
    }

    pub(crate) fn route_handle_radius(scale: f32, active: bool) -> f32 {
        if active {
            (4.5 * scale).clamp(3., 7.)
        } else {
            (3.5 * scale).min(5.)
        }
    }

    pub(crate) fn route_hit_radius(scale: f32) -> f32 {
        (Self::route_handle_radius(scale, true) + 1.5).clamp(5., 6.)
    }

    /// A route point is a through point, not a pair of horizontal pins. Use
    /// one shared tangent for both sides. Bound its reach by the shorter span,
    /// so adding a short segment never pulls a long neighbour into a loop.
    pub(crate) fn routed_span(anchors: &[Vec2], i: usize, scale: f32) -> Vec<Vec2> {
        let a = anchors[i];
        let b = anchors[i + 1];
        if anchors.len() == 2 {
            return Self::wire_points_at_scale(a, b, scale);
        }
        let length = a.distance(b);
        if length <= f32::EPSILON {
            return vec![a];
        }
        let tangent = |j: usize| {
            if j == 0 || j + 1 == anchors.len() {
                let forward = b.x - a.x;
                let reach = if forward > 0. {
                    (forward * 0.52).min(180. * scale)
                } else {
                    // No room for a long horizontal handle behind a pin.
                    (length * 0.25)
                        .min(32. * scale)
                        .min((b.y - a.y).abs() * 0.5)
                };
                return Vec2::new(reach, 0.);
            }
            let incoming = anchors[j] - anchors[j - 1];
            let outgoing = anchors[j + 1] - anchors[j];
            let (left, right) = (incoming.length(), outgoing.length());
            let reach = (left.min(right) / 3.).min(28. * scale);
            if reach <= f32::EPSILON {
                return Vec2::ZERO;
            }
            let axis = incoming / left + outgoing / right;
            if axis.length_squared() < 0.01 {
                // A hairpin needs a round tip, not two almost antiparallel
                // edges meeting in a miter. Keep the authored apex exact.
                return Vec2::new(-incoming.y, incoming.x) / left * reach;
            }
            axis / axis.length() * reach
        };
        let c1 = a + tangent(i);
        let c2 = b - tangent(i + 1);
        sample_wire_curve(a, c1, c2, b)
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
        Self::draw_themed_wire_at_scale(
            CanvasColors::default(),
            renderer,
            start,
            end,
            data_type,
            opacity,
            scale,
        );
    }

    pub(crate) fn draw_themed_wire_at_scale(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        start: Vec2,
        end: Vec2,
        data_type: PinType,
        opacity: f32,
        scale: f32,
    ) {
        let points = Self::wire_points_at_scale(start, end, scale);
        Self::draw_wire_stroke(colors, renderer, &points, data_type, opacity, scale);
    }

    /// 求解拖线期间的动态曲度对齐与节点障碍避让路径，返回裁剪到游标圆环边缘的平滑折线与本帧绕行侧。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn route_wire_drag(
        fixed: Vec2,
        pointer: Vec2,
        source_direction: PinDirection,
        scale: f32,
        sense: Option<DragWireSense>,
        obstacles: &[WireObstacle],
        end_trim: f32,
    ) -> DragWireRouteResult {
        let scale = if scale.is_finite() && scale > 0.05 {
            scale
        } else {
            1.0
        };
        let offset = pointer - fixed;
        let dist = offset.length();
        if !dist.is_finite() || dist <= 0.001 {
            return DragWireRouteResult {
                points: Vec::new(),
                chosen_sides: Vec::new(),
            };
        }

        let (c1, c2) = drag_wire_control_points(fixed, pointer, source_direction, scale, sense);
        let min_segments = if obstacles.is_empty() {
            WIRE_MIN_SEGMENTS
        } else {
            WIRE_MIN_SEGMENTS.max(28)
        };
        let mut points = sample_wire_curve_min(fixed, c1, c2, pointer, min_segments);
        let chosen_sides = if obstacles.is_empty() {
            Vec::new()
        } else {
            avoid_wire_obstacles(&mut points, fixed, pointer, scale, obstacles)
        };
        trim_polyline_end_at_circle(&mut points, pointer, end_trim);
        DragWireRouteResult {
            points,
            chosen_sides,
        }
    }

    /// 绘制带动态曲度对齐与节点避让的拖拽临时连线，返回本帧选定的障碍绕行侧供下一帧滞回防抖。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_wire_drag_routed(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        fixed: Vec2,
        pointer: Vec2,
        source_direction: PinDirection,
        data_type: PinType,
        scale: f32,
        sense: Option<DragWireSense>,
        obstacles: &[WireObstacle],
        end_trim: f32,
    ) -> Vec<(NodeId, bool)> {
        let route = Self::route_wire_drag(
            fixed,
            pointer,
            source_direction,
            scale,
            sense,
            obstacles,
            end_trim,
        );
        if route.points.len() >= 2 {
            Self::draw_wire_stroke(colors, renderer, &route.points, data_type, 0.9, scale);
        }
        route.chosen_sides
    }

    /// 使用与常规连线一致的羽化 + 核心描边绘制自定义折线（供连线收回等过渡动画复用）。
    pub(crate) fn draw_wire_polyline(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        points: &[Vec2],
        data_type: PinType,
        opacity: f32,
        scale: f32,
    ) {
        if points.len() < 2 || opacity <= 0.001 {
            return;
        }
        Self::draw_wire_stroke(colors, renderer, points, data_type, opacity, scale);
    }

    fn draw_wire_stroke(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        points: &[Vec2],
        data_type: PinType,
        opacity: f32,
        scale: f32,
    ) {
        let width = Self::wire_scale(scale);
        let base = colors.pin(data_type);
        let clamped_opacity = opacity.clamp(0.0, 1.0);
        let base_alpha = (base.a() as f32 * clamped_opacity).round() as u8;
        let feather_alpha =
            (base.a() as f32 * clamped_opacity * WIRE_FEATHER_ALPHA_SCALE).round() as u8;
        let core_color = base.with_alpha(base_alpha);
        let feather_color = base.with_alpha(feather_alpha);

        if scale > 0.35 {
            let fade = ((scale - 0.35) / 0.35).min(1.);
            let feather = feather_color.with_alpha((feather_alpha as f32 * fade).round() as u8);
            renderer.draw_polyline_aa(
                points,
                StrokeStyle::new(feather, WIRE_FEATHER_WIDTH * width),
            );
        }
        renderer.draw_polyline_aa(
            points,
            StrokeStyle::new(core_color, WIRE_CORE_WIDTH * width),
        );
    }

    pub fn draw_wire_hover(
        renderer: &mut Renderer<'_>,
        start: Vec2,
        end: Vec2,
        data_type: PinType,
    ) {
        Self::draw_routed_wire(
            renderer,
            start,
            end,
            data_type,
            None,
            (Vec2::ZERO, 1.),
            true,
        );
    }

    pub(crate) fn draw_pin_wire_highlight(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        (start, end): (Vec2, Vec2),
        data_type: PinType,
        route: Option<&blueprint_editor::WireRoute>,
        (origin, scale): (Vec2, f32),
        strength: f32,
    ) {
        let strength = strength.clamp(0., 1.);
        if strength <= 0. {
            return;
        }
        for path in crate::organization_view::wire_paths(start, end, route, origin, scale) {
            Self::draw_hover_stroke(renderer, &path, colors.pin(data_type), strength, scale);
        }
    }

    fn draw_hover_stroke(
        renderer: &mut Renderer<'_>,
        path: &[Vec2],
        color: Color32,
        strength: f32,
        scale: f32,
    ) {
        let width = Self::wire_scale(scale);
        // 同色外晕和线宽渐变突出连接，线芯始终保留输出端色值。
        renderer.draw_polyline_aa(
            path,
            StrokeStyle::new(
                color.with_alpha((52. * strength).round() as u8),
                (WIRE_FEATHER_WIDTH + 5. * strength) * width,
            ),
        );
        renderer.draw_polyline_aa(
            path,
            StrokeStyle::new(color, WIRE_CORE_WIDTH * width + 1.1 * strength),
        );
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
        Self::draw_themed_routed_wire(
            CanvasColors::default(),
            renderer,
            start,
            end,
            data_type,
            route,
            (origin, scale),
            if hover {
                WireEmphasis::Hover
            } else {
                WireEmphasis::Normal
            },
        );
    }

    pub(crate) fn draw_themed_routed_wire(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        start: Vec2,
        end: Vec2,
        data_type: PinType,
        route: Option<&blueprint_editor::WireRoute>,
        (origin, scale): (Vec2, f32),
        emphasis: WireEmphasis,
    ) {
        if route.is_none() && emphasis == WireEmphasis::Normal {
            Self::draw_themed_wire_at_scale(colors, renderer, start, end, data_type, 1., scale);
            return;
        }
        let color = colors.pin(data_type);
        let width = Self::wire_scale(scale);
        for path in crate::organization_view::wire_paths(start, end, route, origin, scale) {
            if emphasis == WireEmphasis::Hover {
                Self::draw_hover_stroke(renderer, &path, color, 1., scale);
                continue;
            }
            if emphasis == WireEmphasis::Selected {
                // 用画布色隔开线芯和外轮廓，蓝色类型的线也能辨认选中状态。
                renderer.draw_polyline_aa(
                    &path,
                    StrokeStyle::new(
                        colors.palette.accent.with_alpha(220),
                        (WIRE_CORE_WIDTH + 5.) * width.max(0.6),
                    ),
                );
                renderer.draw_polyline_aa(
                    &path,
                    StrokeStyle::new(
                        colors.grid_style().background,
                        (WIRE_CORE_WIDTH + 2.4) * width.max(0.6),
                    ),
                );
            }
            Self::draw_wire_stroke(colors, renderer, &path, data_type, 1., scale);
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
                        if colors.mode == eui::ThemeMode::Light {
                            colors.palette.text
                        } else {
                            color
                        },
                        11. * scale,
                        Some(180. * scale),
                    );
                }
            } else if emphasis != WireEmphasis::Normal || scale >= 0.45 {
                let active = emphasis != WireEmphasis::Normal;
                let radius = Self::route_handle_radius(scale, active);
                let border = if emphasis == WireEmphasis::Selected {
                    colors.palette.accent
                } else {
                    colors.grid_style().background
                };
                for point in &route.points {
                    let point = origin + Vec2::new(point[0], point[1]) * scale;
                    renderer.draw_circle(
                        point,
                        radius,
                        Some(color),
                        Some(StrokeStyle::new(border, if active { 1.4 } else { width })),
                    );
                }
            }
        }
    }

    /// 目标输入旁的菱形表示存在值转换；比例过小时给引脚留出空间。
    pub(crate) fn draw_conversion_mark(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        end: Vec2,
        source: PinType,
        target: PinType,
        scale: f32,
    ) {
        if scale < 0.55 || !is_implicit_conversion(source, target) {
            return;
        }
        let center = end - Vec2::new(15. * scale, 0.);
        let r = (4. * scale).clamp(3., 6.);
        let path = [
            Vec2::new(-r, 0.),
            Vec2::new(0., -r),
            Vec2::new(r, 0.),
            Vec2::new(0., r),
            Vec2::new(-r, 0.),
        ]
        .map(|p| center + p);
        renderer.draw_polyline_aa(&path, StrokeStyle::new(colors.grid_style().background, 4.));
        renderer.draw_polyline_aa(&path, StrokeStyle::new(colors.pin(target), 1.8));
    }
}

fn drag_wire_control_points(
    fixed: Vec2,
    pointer: Vec2,
    source_direction: PinDirection,
    scale: f32,
    sense: Option<DragWireSense>,
) -> (Vec2, Vec2) {
    let offset = pointer - fixed;
    let dist = offset.length();
    let src_sign = match source_direction {
        PinDirection::Output => 1.0,
        PinDirection::Input => -1.0,
    };
    let forward = offset.x * src_sign;
    let mid_x = offset.x * 0.5;
    let simple_c1 = fixed + Vec2::new(mid_x, 0.0);
    let simple_c2 = pointer - Vec2::new(mid_x, 0.0);
    // 极短拖拽保持在起终点包围盒内自然贴合，拉离引脚后再平滑过渡到带端口方向感的曲度。
    let long_blend = smoothstep01((dist - 16.0 * scale) / (36.0 * scale));

    // 自由拖拽：顺向保持优雅 S 弯；逆向回拉时先从源端口自然出线再折返，避免反穿源节点。
    let (dir_c1, dir_c2) = if forward >= 0.0 {
        let h = (offset.x.abs() * 0.5).clamp(24.0 * scale, 180.0 * scale);
        (
            fixed + Vec2::new(src_sign * h, 0.0),
            pointer - Vec2::new(src_sign * h, 0.0),
        )
    } else {
        let back_h = 34.0 * scale + (-forward).min(180.0 * scale) * 0.34 + offset.y.abs() * 0.12;
        let approach = if offset.y.abs() > 28.0 * scale {
            0.55
        } else {
            0.35
        };
        (
            fixed + Vec2::new(src_sign * back_h, 0.0),
            pointer + Vec2::new(src_sign * back_h * approach, 0.0),
        )
    };
    let free_c1 = simple_c1.lerp(dir_c1, long_blend);
    let free_c2 = simple_c2.lerp(dir_c2, long_blend);

    let Some(sense) = sense else {
        return (free_c1, free_c2);
    };
    let s = sense.strength.clamp(0.0, 1.0);
    if s <= 0.001 {
        return (free_c1, free_c2);
    }
    let align = s * s * (3.0 - 2.0 * s);
    if sense.compatible {
        // 感应兼容目标引脚时，平滑对齐至正式连线（wire_points_at_scale）的端口切线与曲度，松手无跳变。
        let tgt_sign = match sense.target_direction {
            PinDirection::Output => 1.0,
            PinDirection::Input => -1.0,
        };
        let ideal_h =
            offset.x.abs().max(90.0 * scale) * 0.52 * (dist / (24.0 * scale)).clamp(0.25, 1.0);
        let ideal_c1 = fixed + Vec2::new(src_sign * ideal_h, 0.0);
        let ideal_c2 = pointer + Vec2::new(tgt_sign * ideal_h, 0.0);
        (free_c1.lerp(ideal_c1, align), free_c2.lerp(ideal_c2, align))
    } else {
        // 感应不兼容引脚时，线身末端随排斥方向轻微弓离，呼应液化排斥手感。
        let away = (pointer - sense.endpoint).normalize_or_zero();
        (free_c1, free_c2 + away * (26.0 * scale * align))
    }
}

fn segment_intersects_rect(a: Vec2, b: Vec2, rect: Rect) -> bool {
    let d = b - a;
    let mut t_min = 0.0f32;
    let mut t_max = 1.0f32;
    for (p, q, min_b, max_b) in [
        (a.x, d.x, rect.min.x, rect.max.x),
        (a.y, d.y, rect.min.y, rect.max.y),
    ] {
        if q.abs() <= 1e-6 {
            if p < min_b || p > max_b {
                return false;
            }
        } else {
            let inv = 1.0 / q;
            let mut t1 = (min_b - p) * inv;
            let mut t2 = (max_b - p) * inv;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            t_min = t_min.max(t1);
            t_max = t_max.min(t2);
            if t_min > t_max {
                return false;
            }
        }
    }
    true
}

fn rect_contains_point(rect: Rect, p: Vec2) -> bool {
    p.x >= rect.min.x && p.x <= rect.max.x && p.y >= rect.min.y && p.y <= rect.max.y
}

fn smoothstep01(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 节点避让求解：对穿过障碍节点的折线施加统一绕行侧投影与拉普拉斯光顺，保证平滑无穿模且跨中线防抖。
fn avoid_wire_obstacles(
    points: &mut Vec<Vec2>,
    fixed: Vec2,
    pointer: Vec2,
    scale: f32,
    obstacles: &[WireObstacle],
) -> Vec<(NodeId, bool)> {
    let n = points.len();
    if n < 4 || obstacles.is_empty() {
        return Vec::new();
    }
    let pad = 16.0 * scale;
    let halo = 14.0 * scale;
    let hysteresis = 14.0 * scale;
    let endpoint_guard_sq = (8.0 * scale).powi(2);

    let mut active: Vec<(NodeId, Rect, bool)> = Vec::new();
    for obs in obstacles {
        let inflated = Rect::from_min_max(
            obs.rect.min - Vec2::splat(pad),
            obs.rect.max + Vec2::splat(pad),
        );
        // 若起点或终点已落在障碍节点自身安全区内部，跳过该障碍避免强行扯离引脚。
        if rect_contains_point(obs.rect, fixed) || rect_contains_point(obs.rect, pointer) {
            continue;
        }
        let mut hit = false;
        let mut sum_y = 0.0f32;
        let mut count_y = 0usize;
        for i in 0..(n - 1) {
            let a = points[i];
            let b = points[i + 1];
            let near_end = (a - fixed).length_squared() < endpoint_guard_sq
                || (b - pointer).length_squared() < endpoint_guard_sq;
            if !near_end && segment_intersects_rect(a, b, inflated) {
                hit = true;
            }
            if a.x >= inflated.min.x && a.x <= inflated.max.x {
                sum_y += a.y;
                count_y += 1;
            }
        }
        if !hit {
            continue;
        }
        let curve_y = if count_y > 0 {
            sum_y / count_y as f32
        } else {
            (fixed.y + pointer.y) * 0.5
        };
        let top_y = obs.rect.min.y - pad;
        let bot_y = obs.rect.max.y + pad;
        let cost_top =
            (curve_y - top_y).abs() + (fixed.y - top_y).abs() * 0.2 + (pointer.y - top_y).abs() * 0.2;
        let cost_bot =
            (curve_y - bot_y).abs() + (fixed.y - bot_y).abs() * 0.2 + (pointer.y - bot_y).abs() * 0.2;
        let go_above = match obs.prefer_above {
            Some(true) => cost_top <= cost_bot + hysteresis,
            Some(false) => cost_top + hysteresis < cost_bot,
            None => cost_top <= cost_bot,
        };
        active.push((obs.id, obs.rect, go_above));
    }

    if active.is_empty() {
        return Vec::new();
    }

    let t_start = points[1] - points[0];
    let t_end = points[n - 2] - points[n - 1];
    let mut scratch = points.clone();
    const ITERATIONS: usize = 16;

    for iter in 0..ITERATIONS {
        // 1. 软光晕 + 障碍清除投影（所有落入同一障碍的点统一推向选定绕行侧）。
        for p in points.iter_mut().take(n - 1).skip(1) {
            for &(_, rect, go_above) in &active {
                let x_inner_min = rect.min.x - pad;
                let x_inner_max = rect.max.x + pad;
                let x_outer_min = x_inner_min - halo;
                let x_outer_max = x_inner_max + halo;
                if p.x < x_outer_min || p.x > x_outer_max {
                    continue;
                }
                let wx = if p.x < x_inner_min {
                    smoothstep01((p.x - x_outer_min) / halo.max(1e-4))
                } else if p.x > x_inner_max {
                    smoothstep01((x_outer_max - p.x) / halo.max(1e-4))
                } else {
                    1.0
                };
                let target_y = if go_above {
                    rect.min.y - pad
                } else {
                    rect.max.y + pad
                };
                let gain = (0.62 * wx + if wx >= 0.999 { 0.38 } else { 0.0 }).clamp(0.0, 1.0);
                if go_above && p.y > target_y {
                    p.y += (target_y - p.y) * gain;
                } else if !go_above && p.y < target_y {
                    p.y += (target_y - p.y) * gain;
                }
            }
        }

        // 2. 拉普拉斯光顺（保持起终点固定并轻度保留端口出/入切线）。
        if iter + 1 < ITERATIONS {
            scratch[0] = fixed;
            scratch[n - 1] = pointer;
            for i in 1..(n - 1) {
                scratch[i] = points[i] * 0.36 + (points[i - 1] + points[i + 1]) * 0.32;
            }
            // 端口切线锚点：仅在未侵入障碍时保持自然水平出/入。
            scratch[1] = scratch[1].lerp(fixed + t_start, 0.28);
            scratch[n - 2] = scratch[n - 2].lerp(pointer + t_end, 0.28);
            points.copy_from_slice(&scratch);
        }
    }

    // 3. 终轮硬安全区钳制，确保折线不穿透任何障碍节点本体。
    let hard_pad = pad * 0.82;
    for p in points.iter_mut().take(n - 1).skip(1) {
        for &(_, rect, go_above) in &active {
            if p.x >= rect.min.x - hard_pad && p.x <= rect.max.x + hard_pad {
                if go_above {
                    p.y = p.y.min(rect.min.y - hard_pad);
                } else {
                    p.y = p.y.max(rect.max.y + hard_pad);
                }
            }
        }
    }

    active.into_iter().map(|(id, _, above)| (id, above)).collect()
}

fn sample_wire_curve(start: Vec2, c1: Vec2, c2: Vec2, end: Vec2) -> Vec<Vec2> {
    sample_wire_curve_min(start, c1, c2, end, WIRE_MIN_SEGMENTS)
}

fn sample_wire_curve_min(
    start: Vec2,
    c1: Vec2,
    c2: Vec2,
    end: Vec2,
    min_segments: usize,
) -> Vec<Vec2> {
    let control_polygon_length = (c1 - start).length() + (c2 - c1).length() + (end - c2).length();
    let segments = (control_polygon_length / WIRE_TARGET_SEGMENT_LENGTH)
        .ceil()
        .clamp(min_segments.max(WIRE_MIN_SEGMENTS) as f32, WIRE_MAX_SEGMENTS as f32) as usize;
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

#[cfg(test)]
mod tests {
    use super::super::REPULSION_TIP_RADIUS;
    use super::*;

    #[test]
    fn reroute_vertical_and_reverse_spans_do_not_sprout_horizontal_hooks() {
        for scale in [0.1, 0.25, 0.5, 1., 2., 8.] {
            let anchors = [
                (480., 0.),
                (200., 0.),
                (200., 132.),
                (-160., 132.),
                (-160., 240.),
            ]
            .map(|(x, y)| Vec2::new(x, y) * scale);
            for i in 0..anchors.len() - 1 {
                let span = BlueprintPaint::routed_span(&anchors, i, scale);
                let axis = anchors[i + 1] - anchors[i];
                assert_eq!(span[0], anchors[i]);
                assert_eq!(span.last(), Some(&anchors[i + 1]));
                assert!(span.windows(2).all(|p| (p[1] - p[0]).dot(axis) >= 0.));
                if i > 0 {
                    let prev = BlueprintPaint::routed_span(&anchors, i - 1, scale);
                    let incoming = span[0] - prev[prev.len() - 2];
                    let outgoing = span[1] - span[0];
                    assert!(incoming.dot(outgoing) > 0., "kink at {i}, zoom {scale}");
                }
            }
        }
        assert!(BlueprintPaint::wire_scale(0.15) * WIRE_CORE_WIDTH < 1.);
        assert_eq!(BlueprintPaint::wire_scale(1.), 1.);
        assert!(BlueprintPaint::route_hit_radius(0.1) >= 5.);
        assert!(BlueprintPaint::route_handle_radius(8., true) <= 7.);
    }

    #[test]
    fn hover_selection_and_conversion_keep_type_colors_in_both_modes() {
        let mut atlas = eui::FontAtlas::default();
        let end = Vec2::new(180., 90.);
        for theme in [eui::Theme::dark(), eui::Theme::light()] {
            let colors = CanvasColors::from_theme(&theme);
            for state in [
                WireEmphasis::Normal,
                WireEmphasis::Hover,
                WireEmphasis::Selected,
            ] {
                let mut r = Renderer::new(&mut atlas, None);
                BlueprintPaint::draw_themed_routed_wire(
                    colors,
                    &mut r,
                    Vec2::ZERO,
                    end,
                    PinType::Integer,
                    None,
                    (Vec2::ZERO, 1.),
                    state,
                );
                let mesh = r.into_mesh();
                let has = |ink| mesh.vertices.iter().any(|v| v.color == ink);
                assert!(has(colors.pin(PinType::Integer)));
                assert_eq!(
                    has(colors.grid_style().background),
                    state == WireEmphasis::Selected
                );
            }
            for (target, scale, visible) in [
                (PinType::Number, 1., true),
                (PinType::Number, 0.4, false),
                (PinType::Integer, 1., false),
                (PinType::Any, 1., false),
                (PinType::Flow, 1., false),
            ] {
                let mut r = Renderer::new(&mut atlas, None);
                BlueprintPaint::draw_conversion_mark(
                    colors,
                    &mut r,
                    end,
                    PinType::Integer,
                    target,
                    scale,
                );
                let mesh = r.into_mesh();
                assert_eq!(
                    mesh.vertices.iter().any(|v| v.color == colors.pin(target)),
                    visible
                );
            }
        }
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
    fn drag_wire_avoids_intermediate_node_obstacle_cleanly() {
        let fixed = Vec2::new(0.0, 100.0);
        let pointer = Vec2::new(420.0, 100.0);
        let obstacle_rect = Rect::from_min_max(Vec2::new(150.0, 50.0), Vec2::new(280.0, 150.0));
        let mut g = blueprint_editor::BlueprintEditor::new();
        let obs_id = g.add_node(blueprint_editor::NodeTemplate::Float, Vec2::ZERO);
        let obstacle = WireObstacle {
            id: obs_id,
            rect: obstacle_rect,
            prefer_above: None,
        };
        let route = BlueprintPaint::route_wire_drag(
            fixed,
            pointer,
            PinDirection::Output,
            1.0,
            None,
            &[obstacle],
            5.0,
        );
        assert!(route.points.len() >= 20);
        assert_eq!(route.chosen_sides, vec![(obs_id, true)]);
        for i in 0..(route.points.len() - 1) {
            assert!(
                !segment_intersects_rect(route.points[i], route.points[i + 1], obstacle_rect),
                "segment {i} penetrated obstacle rect: {:?} -> {:?}",
                route.points[i],
                route.points[i + 1]
            );
        }
        let min_y = route
            .points
            .iter()
            .map(|p| p.y)
            .fold(f32::INFINITY, f32::min);
        assert!(min_y <= obstacle_rect.min.y - 12.0);
    }

    #[test]
    fn drag_wire_obstacle_hysteresis_prevents_midline_flip() {
        let mut g = blueprint_editor::BlueprintEditor::new();
        let obs_id = g.add_node(blueprint_editor::NodeTemplate::Float, Vec2::ZERO);
        let fixed = Vec2::new(0.0, 104.0);
        let pointer = Vec2::new(420.0, 104.0);
        let obstacle_rect = Rect::from_min_max(Vec2::new(150.0, 50.0), Vec2::new(280.0, 150.0));
        // 略偏下侧（y=104 > center 100），但上一帧选择上方，滞回窗口内应维持上方绕行不抖动。
        let route = BlueprintPaint::route_wire_drag(
            fixed,
            pointer,
            PinDirection::Output,
            1.0,
            None,
            &[WireObstacle {
                id: obs_id,
                rect: obstacle_rect,
                prefer_above: Some(true),
            }],
            5.0,
        );
        assert_eq!(route.chosen_sides, vec![(obs_id, true)]);
    }

    #[test]
    fn drag_wire_curvature_aligns_smoothly_when_sensing_compatible_pin() {
        let fixed = Vec2::new(300.0, 100.0);
        let pointer = Vec2::new(120.0, 160.0);
        // 从 Output 逆向向左拉向另一节点的 Input：自由态 vs 满感应态曲度应平滑过渡，且满感应态与正式连线一致。
        let free = BlueprintPaint::route_wire_drag(
            fixed,
            pointer,
            PinDirection::Output,
            1.0,
            None,
            &[],
            0.0,
        );
        let mid = BlueprintPaint::route_wire_drag(
            fixed,
            pointer,
            PinDirection::Output,
            1.0,
            Some(DragWireSense {
                endpoint: pointer,
                target_direction: PinDirection::Input,
                compatible: true,
                strength: 0.5,
            }),
            &[],
            0.0,
        );
        let full = BlueprintPaint::route_wire_drag(
            fixed,
            pointer,
            PinDirection::Output,
            1.0,
            Some(DragWireSense {
                endpoint: pointer,
                target_direction: PinDirection::Input,
                compatible: true,
                strength: 1.0,
            }),
            &[],
            0.0,
        );
        // 自由态切入末端应与满感应态（从 Input 左侧水平接入）明显不同，且半感应态位于两者之间。
        let free_entry = free.points[free.points.len() - 1] - free.points[free.points.len() - 2];
        let full_entry = full.points[full.points.len() - 1] - full.points[full.points.len() - 2];
        assert!(
            full_entry.x > 0.0,
            "sensed Input pin must be approached horizontally from left (+X): {:?}",
            full_entry
        );
        assert!(free_entry.x < full_entry.x);
        let free_mid_pt = free.points[free.points.len() / 2];
        let half_mid_pt = mid.points[mid.points.len() / 2];
        let full_mid_pt = full.points[full.points.len() / 2];
        assert!(
            half_mid_pt.distance(free_mid_pt) > 1.0 && half_mid_pt.distance(full_mid_pt) > 1.0,
            "curvature alignment should transition continuously across sensing strength"
        );
    }

    #[test]
    fn drag_wire_repulsion_deflects_curve_away_from_incompatible_pin() {
        let fixed = Vec2::new(0.0, 100.0);
        let endpoint = Vec2::new(260.0, 100.0);
        let pointer = Vec2::new(240.0, 125.0);
        let neutral = BlueprintPaint::route_wire_drag(
            fixed,
            pointer,
            PinDirection::Output,
            1.0,
            None,
            &[],
            0.0,
        );
        let repelled = BlueprintPaint::route_wire_drag(
            fixed,
            pointer,
            PinDirection::Output,
            1.0,
            Some(DragWireSense {
                endpoint,
                target_direction: PinDirection::Input,
                compatible: false,
                strength: 0.9,
            }),
            &[],
            0.0,
        );
        let idx = neutral.points.len() * 3 / 4;
        assert!(
            repelled.points[idx].y > neutral.points[idx].y + 1.0,
            "incompatible repulsion should bow wire away from target pin"
        );
    }
}
