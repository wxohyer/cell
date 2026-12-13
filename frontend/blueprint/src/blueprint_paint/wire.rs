//! 常规、路由与拖动连线的曲线采样、裁剪和描边。
use crate::blueprint_theme::CanvasColors;
use blueprint_editor::PinType;
use eui::{Renderer, StrokeStyle};
use math::{Color32, Vec2};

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

impl BlueprintPaint {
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
        Self::draw_wire_stroke(colors, renderer, &points, data_type, opacity);
    }

    /// 绘制拖拽中的临时连线，并在自由端按指定半径裁剪折线，使线头准确停在空心圆环边缘而非穿入圆内。
    pub(crate) fn draw_wire_drag_trimmed(
        colors: CanvasColors,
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
        Self::draw_wire_stroke(colors, renderer, &points, data_type, 0.9);
    }

    /// 使用与常规连线一致的羽化 + 核心描边绘制自定义折线（供连线收回等过渡动画复用）。
    pub(crate) fn draw_wire_polyline(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        points: &[Vec2],
        data_type: PinType,
        opacity: f32,
    ) {
        if points.len() < 2 || opacity <= 0.001 {
            return;
        }
        Self::draw_wire_stroke(colors, renderer, points, data_type, opacity);
    }

    fn draw_wire_stroke(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        points: &[Vec2],
        data_type: PinType,
        opacity: f32,
    ) {
        let base = colors.pin(data_type);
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
            Self::draw_hover_stroke(renderer, &path, colors.pin(data_type), strength);
        }
    }

    fn draw_hover_stroke(
        renderer: &mut Renderer<'_>,
        path: &[Vec2],
        color: Color32,
        strength: f32,
    ) {
        // 同色外晕和线宽渐变突出连接，线芯始终保留输出端色值。
        renderer.draw_polyline_aa(
            path,
            StrokeStyle::new(
                color.with_alpha((52. * strength).round() as u8),
                WIRE_FEATHER_WIDTH + 5. * strength,
            ),
        );
        renderer.draw_polyline_aa(
            path,
            StrokeStyle::new(color, WIRE_CORE_WIDTH + 1.1 * strength),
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
        for path in crate::organization_view::wire_paths(start, end, route, origin, scale) {
            if emphasis == WireEmphasis::Hover {
                Self::draw_hover_stroke(renderer, &path, color, 1.);
                continue;
            }
            if emphasis == WireEmphasis::Selected {
                // 用画布色隔开线芯和外轮廓，蓝色类型的线也能辨认选中状态。
                renderer.draw_polyline_aa(
                    &path,
                    StrokeStyle::new(colors.palette.accent.with_alpha(220), WIRE_CORE_WIDTH + 5.),
                );
                renderer.draw_polyline_aa(
                    &path,
                    StrokeStyle::new(colors.grid_style().background, WIRE_CORE_WIDTH + 2.4),
                );
            }
            Self::draw_wire_stroke(colors, renderer, &path, data_type, 1.);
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

#[cfg(test)]
mod tests {
    use super::super::REPULSION_TIP_RADIUS;
    use super::*;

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
}
