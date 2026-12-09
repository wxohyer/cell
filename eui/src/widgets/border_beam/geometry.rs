//! 圆角遮罩中心线与移动方形渐变求交；只复用 Renderer 的连续 AA 路径提交。

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use math::{Color32, CornerRadii, Rect, Vec2};

use super::{BorderBeam, BorderBeamColor};
use crate::{
    Renderer,
    widgets::visual::{lerp_color, multiply_alpha},
};

/// 直线或顺时针圆弧，保存解析长度以获得匀速路径与精确方形交点。
#[derive(Clone, Copy)]
enum Segment {
    Line {
        from: Vec2,
        to: Vec2,
        length: f32,
    },
    Arc {
        center: Vec2,
        radius: f32,
        angle: f32,
    },
}

impl Segment {
    /// 计算解析弧长，不使用相邻采样点的弦长估计。
    fn length(self) -> f32 {
        match self {
            Self::Line { length, .. } => length,
            Self::Arc { radius, .. } => radius * FRAC_PI_2,
        }
    }

    /// 在本段按弧长采样位置与单位切线，不对圆角使用插值速度近似。
    fn sample(self, fraction: f32) -> (Vec2, Vec2) {
        match self {
            Self::Line { from, to, length } => (from.lerp(to, fraction), (to - from) / length),
            Self::Arc {
                center,
                radius,
                angle,
            } => {
                let angle = angle + fraction * FRAC_PI_2;
                let (sin, cos) = angle.sin_cos();
                (center + Vec2::new(cos, sin) * radius, Vec2::new(-sin, cos))
            }
        }
    }

    /// 将直线平面与本段相交的位置追加到有界采样表，包含临界点两侧以保留硬遮罩边缘。
    fn intersections(self, axis: Vec2, offset: f32, start: f32, result: &mut Vec<f32>) {
        let length = self.length();
        let mut add = |fraction: f32| {
            if (0.0..=1.0).contains(&fraction) {
                let distance = start + fraction * length;
                result.push(distance);
                // 0.01px 两侧区分方形内外，避免将硬边错误地插值到下一个远处轮廓点。
                if fraction * length > 0.01 {
                    result.push(distance - 0.01);
                }
                if (1.0 - fraction) * length > 0.01 {
                    result.push(distance + 0.01);
                }
            }
        };
        match self {
            Self::Line { from, to, .. } => {
                let denominator = dot(to - from, axis);
                if denominator.abs() > 1.0e-6 {
                    add((offset - dot(from, axis)) / denominator);
                }
            }
            Self::Arc {
                center,
                radius,
                angle,
            } => {
                let value = (offset - dot(center, axis)) / radius;
                if (-1.0..=1.0).contains(&value) {
                    let root = value.acos();
                    let axis_angle = axis.y.atan2(axis.x);
                    for root_angle in [axis_angle + root, axis_angle - root] {
                        let delta = (root_angle - angle).rem_euclid(TAU);
                        if delta <= FRAC_PI_2 + 1.0e-5 {
                            add((delta / FRAC_PI_2).clamp(0.0, 1.0));
                        }
                    }
                }
            }
        }
    }
}

/// 至多八段的圆角矩形；零长度边或零半径圆角在建立时移除。
#[derive(Default)]
struct RoundedPath {
    segments: Vec<Segment>,
    length: f32,
}

impl RoundedPath {
    /// 按左上边起点、顺时针顺序建立归一化圆角路径。
    fn new(rect: Rect, radii: CornerRadii) -> Self {
        let r = radii.normalized(rect.size());
        let mut path = Self::default();
        let tl = Vec2::new(rect.min.x + r.top_left, rect.min.y + r.top_left);
        let tr = Vec2::new(rect.max.x - r.top_right, rect.min.y + r.top_right);
        let br = Vec2::new(rect.max.x - r.bottom_right, rect.max.y - r.bottom_right);
        let bl = Vec2::new(rect.min.x + r.bottom_left, rect.max.y - r.bottom_left);
        let mut line = |from: Vec2, to: Vec2| {
            let length = (to - from).length();
            if length > 1.0e-4 {
                path.segments.push(Segment::Line { from, to, length });
            }
        };
        line(Vec2::new(tl.x, rect.min.y), Vec2::new(tr.x, rect.min.y));
        if r.top_right > 1.0e-4 {
            path.segments.push(Segment::Arc {
                center: tr,
                radius: r.top_right,
                angle: -FRAC_PI_2,
            });
        }
        let mut add_line = |from: Vec2, to: Vec2| {
            let length = (to - from).length();
            if length > 1.0e-4 {
                path.segments.push(Segment::Line { from, to, length });
            }
        };
        add_line(Vec2::new(rect.max.x, tr.y), Vec2::new(rect.max.x, br.y));
        if r.bottom_right > 1.0e-4 {
            path.segments.push(Segment::Arc {
                center: br,
                radius: r.bottom_right,
                angle: 0.0,
            });
        }
        let length = (Vec2::new(br.x, rect.max.y) - Vec2::new(bl.x, rect.max.y)).length();
        if length > 1.0e-4 {
            path.segments.push(Segment::Line {
                from: Vec2::new(br.x, rect.max.y),
                to: Vec2::new(bl.x, rect.max.y),
                length,
            });
        }
        if r.bottom_left > 1.0e-4 {
            path.segments.push(Segment::Arc {
                center: bl,
                radius: r.bottom_left,
                angle: FRAC_PI_2,
            });
        }
        let length = (Vec2::new(rect.min.x, bl.y) - Vec2::new(rect.min.x, tl.y)).length();
        if length > 1.0e-4 {
            path.segments.push(Segment::Line {
                from: Vec2::new(rect.min.x, bl.y),
                to: Vec2::new(rect.min.x, tl.y),
                length,
            });
        }
        if r.top_left > 1.0e-4 {
            path.segments.push(Segment::Arc {
                center: tl,
                radius: r.top_left,
                angle: PI,
            });
        }
        path.length = path.segments.iter().map(|segment| segment.length()).sum();
        path
    }

    /// 在整圈弧长上取模定位；退化路径安全返回原点与单位 X 切线，避免越界。
    fn sample(&self, distance: f32) -> (Vec2, Vec2) {
        if self.segments.is_empty() || !self.length.is_finite() || self.length <= 0.0 {
            return (Vec2::ZERO, Vec2::new(1.0, 0.0));
        }
        let mut distance = distance.rem_euclid(self.length);
        for segment in &self.segments {
            if distance <= segment.length() {
                return segment.sample((distance / segment.length()).clamp(0.0, 1.0));
            }
            distance -= segment.length();
        }
        self.segments[0].sample(0.0)
    }
}

/// 复用轮廓、交点与颜色缓冲，动画帧不重新分配 count 份大数组。
#[derive(Default)]
pub(super) struct BeamGeometryCache {
    key: Option<(Rect, CornerRadii, f32)>,
    mask: RoundedPath,
    motion: RoundedPath,
    motion_key: Option<(Rect, f32)>,
    base_distances: Vec<f32>,
    distances: Vec<f32>,
    points: Vec<(Vec2, Color32)>,
    planes: Vec<(Vec2, f32)>,
}

impl BorderBeam {
    /// 为同一容器的每束流光加入等分相位，改变数量不会累计位置误差。
    fn phase_for(&self, beam: usize) -> f32 {
        (self.phase + beam as f64 / self.config.count as f64).fract() as f32
    }

    /// 沿圆角轨道移动方形渐变层，并只提交与圆角边框中心线相交的着色。
    pub(super) fn render_beams(&self, renderer: &mut Renderer, rect: Rect, radii: CornerRadii) {
        if !renderer.is_rect_visible(rect) {
            return;
        }
        let width = self
            .config
            .line_width
            .min(rect.width().min(rect.height()) * 0.5);
        if width <= 1.0e-4 {
            return;
        }
        let mut cache = self.geometry.borrow_mut();
        let key = (rect, radii, width);
        if cache.key != Some(key) {
            cache.key = Some(key);
            let half = width * 0.5;
            let center =
                Rect::from_min_max(rect.min + Vec2::splat(half), rect.max - Vec2::splat(half));
            cache.mask = RoundedPath::new(center, radii.shrink(half));
            cache.base_distances.clear();
            let mut distance = 0.0;
            let mut bases = Vec::with_capacity(400);
            for segment in &cache.mask.segments {
                let count = match segment {
                    Segment::Arc { radius, .. } => (*radius * 0.2).ceil().clamp(8.0, 96.0) as usize,
                    _ => 1,
                };
                for index in 0..count {
                    bases.push(distance + segment.length() * index as f32 / count as f32);
                }
                distance += segment.length();
            }
            cache.base_distances = bases;
        }
        if cache.motion_key != Some((rect, self.config.size)) {
            cache.motion = RoundedPath::new(rect, CornerRadii::same(self.config.size));
            cache.motion_key = Some((rect, self.config.size));
        }
        if cache.mask.segments.is_empty()
            || cache.motion.segments.is_empty()
            || cache.mask.length <= 1.0e-4
            || cache.motion.length <= 1.0e-4
        {
            return;
        }
        let size = self.config.size;
        for beam in 0..self.config.count {
            let phase = self.phase_for(beam);
            let (anchor, tangent) = cache.motion.sample(phase * cache.motion.length);
            let normal = Vec2::new(-tangent.y, tangent.x);
            cache.distances.clear();
            let BeamGeometryCache {
                base_distances,
                distances,
                ..
            } = &mut *cache;
            distances.extend_from_slice(base_distances);
            // x 从方形右侧到左侧；anchor位于90%处，颜色0..100映射到前70%，其余为透明尾。
            cache.planes.clear();
            cache.planes.extend_from_slice(&[
                (tangent, dot(anchor, tangent) - size * 0.9),
                (tangent, dot(anchor, tangent) + size * 0.1),
                (tangent, dot(anchor, tangent) - size * 0.6),
                (normal, dot(anchor, normal) - size * 0.5),
                (normal, dot(anchor, normal) + size * 0.5),
            ]);
            if let BorderBeamColor::Gradient(stops) = &self.config.color {
                for stop in stops {
                    cache.planes.push((
                        tangent,
                        dot(anchor, tangent) + size * (0.1 - stop.percent * 0.007),
                    ));
                }
            }
            let mut start = 0.0;
            let BeamGeometryCache {
                mask,
                planes,
                distances,
                ..
            } = &mut *cache;
            for segment in &mask.segments {
                for &(axis, offset) in planes.iter() {
                    segment.intersections(axis, offset, start, distances);
                }
                start += segment.length();
            }
            cache.distances.sort_unstable_by(f32::total_cmp);
            cache.distances.dedup_by(|a, b| (*a - *b).abs() < 1.0e-4);
            cache.points.clear();
            let BeamGeometryCache {
                mask,
                distances,
                points,
                ..
            } = &mut *cache;
            for &distance in distances.iter() {
                // 闭合路径最后一点由Renderer连接，避免重合端点形成退化边。
                if distance >= mask.length - 1.0e-4 {
                    continue;
                }
                let (point, _) = mask.sample(distance);
                let relative = point - anchor;
                let color = self.square_color(dot(relative, tangent), dot(relative, normal));
                points.push((point, color));
            }
            if cache.points.len() >= 3 && cache.points.iter().any(|(_, color)| color.a() > 0) {
                renderer.draw_colored_polyline_aa(&cache.points, width, true, false, false);
            }
        }
    }

    /// 将方形渐变局部坐标映射到色标；方形外严格透明，独立保留30%透明渐隐尾。
    fn square_color(&self, x: f32, y: f32) -> Color32 {
        let size = self.config.size;
        if x < -size * 0.9 || x > size * 0.1 || y.abs() > size * 0.5 {
            return Color32::transparent();
        }
        let position = ((size * 0.1 - x) / size).clamp(0.0, 1.0);
        let percent = (position / 0.7).min(1.0) * 100.0;
        let color = match &self.config.color {
            BorderBeamColor::Theme => lerp_color(self.primary, self.primary_hover, percent / 100.0),
            BorderBeamColor::Solid(color) => *color,
            BorderBeamColor::Gradient(stops) => {
                let mut color = stops[0].color;
                for pair in stops.windows(2) {
                    if percent < pair[1].percent {
                        let t = ((percent - pair[0].percent)
                            / (pair[1].percent - pair[0].percent).max(f32::EPSILON))
                        .clamp(0.0, 1.0);
                        color = lerp_color(pair[0].color, pair[1].color, t);
                        break;
                    }
                    color = pair[1].color;
                }
                color
            }
        };
        multiply_alpha(
            color,
            0.95 * if position > 0.7 {
                (1.0 - position) / 0.3
            } else {
                1.0
            },
        )
    }
}

/// 将世界坐标投影到方形流光的局部轴。
fn dot(a: Vec2, b: Vec2) -> f32 {
    a.x * b.x + a.y * b.y
}
/// 拒绝非有限、反向或超出绘制数值预算的坐标；零尺寸可用于尚未排列的节点。
pub(super) fn valid_bounds(rect: Rect) -> bool {
    [rect.min.x, rect.min.y, rect.max.x, rect.max.y]
        .iter()
        .all(|value| value.is_finite() && value.abs() <= 1.0e7)
        && rect.max.x >= rect.min.x
        && rect.max.y >= rect.min.y
}
/// 仅正面积矩形能产生装饰几何或活动动画。
pub(super) fn valid_rect(rect: Rect) -> bool {
    valid_bounds(rect) && rect.width() > 0.0 && rect.height() > 0.0
}
/// 以正面积交集判断有效可见区，触边但无面积时不继续唤醒。
pub(super) fn intersects(a: Rect, b: Rect) -> bool {
    valid_rect(b)
        && a.max.x > b.min.x
        && a.min.x < b.max.x
        && a.max.y > b.min.y
        && a.min.y < b.max.y
}
/// 宿主命中范围判断不随流光外扩而增加。
pub(super) fn contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

#[cfg(test)]
mod tests {
    use crate::widgets::widget::WidgetSurface;
    use super::*;
    use crate::{BorderBeamConfig, Frame, FrameContainer, Label, Margin, MotionTheme};

    fn beam() -> BorderBeam {
        let mut beam = BorderBeam::new(Box::new(Label::new("")));
        beam.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(200.0, 80.0)));
        beam
    }

    #[test]
    fn count_phases_are_uniform_and_duration_completes_a_real_loop() {
        let mut beam = beam();
        beam.set_config(BorderBeamConfig {
            count: 4,
            duration: 6.0,
            ..Default::default()
        })
        .unwrap();
        for (index, expected) in [0.0, 0.25, 0.5, 0.75].into_iter().enumerate() {
            assert_eq!(beam.phase_for(index), expected);
        }
        beam.update_frame(1.5, MotionTheme::default());
        assert_eq!(beam.animation_phase(), 0.25);
        assert_eq!(beam.phase_for(3), 0.0);
        beam.update_frame(4.5, MotionTheme::default());
        assert_eq!(beam.animation_phase(), 0.0);
    }

    #[test]
    fn frame_fill_margin_four_corners_and_stroke_are_inherited_dynamically() {
        let original = CornerRadii::new(3.0, 7.0, 11.0, 15.0);
        let frame = Frame::none()
            .with_rounding(original)
            .with_outer_margin(Margin::same(9.0))
            .with_stroke(math::Stroke::new(2.0, Color32::white()));
        let mut beam = BorderBeam::new(Box::new(FrameContainer::new(
            frame,
            Box::new(Label::new("")),
        )));
        let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::new(240.0, 100.0));
        beam.arrange_in_slot(bounds);
        assert_eq!(
            beam.outline(),
            (
                super::super::expand_rect(frame.layout_rects(bounds).fill, 2.0),
                original
            )
        );
        let changed = CornerRadii::new(18.0, 14.0, 10.0, 6.0);
        let content = beam
            .content_mut()
            .as_any_mut()
            .downcast_mut::<FrameContainer>()
            .unwrap();
        content.set_rounding(changed);
        content.set_outer_margin(Margin::same(14.0));
        content.set_stroke(Some(math::Stroke::new(3.0, Color32::white())));
        let frame = *content.frame();
        beam.arrange_in_slot(bounds);
        assert_eq!(
            beam.outline(),
            (
                super::super::expand_rect(frame.layout_rects(bounds).fill, 3.0),
                changed
            )
        );
        beam.set_config(BorderBeamConfig {
            radius: Some(1.0),
            outset: Some(0.0),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            beam.outline(),
            (frame.layout_rects(bounds).fill, CornerRadii::same(1.0))
        );
    }

    #[test]
    fn small_square_intersections_are_explicit_and_large_square_can_cover_opposite_edge() {
        let segment = Segment::Line {
            from: Vec2::ZERO,
            to: Vec2::new(200.0, 0.0),
            length: 200.0,
        };
        let mut distances = Vec::new();
        segment.intersections(Vec2::new(1.0, 0.0), 73.125, 0.0, &mut distances);
        assert!(distances.contains(&73.125));
        assert!(distances.iter().any(|distance| *distance < 73.125));
        assert!(distances.iter().any(|distance| *distance > 73.125));
        let mut beam = beam();
        beam.set_config(BorderBeamConfig {
            size: 1.0,
            ..Default::default()
        })
        .unwrap();
        assert!(beam.square_color(0.0, 0.0).a() > 0);
        assert_eq!(beam.square_color(0.0, 1.0).a(), 0);
        beam.set_config(BorderBeamConfig {
            size: 4096.0,
            ..Default::default()
        })
        .unwrap();
        assert!(beam.square_color(0.0, 80.0).a() > 0);
        assert_eq!(beam.square_color(0.0, 4096.0).a(), 0);
    }

    #[test]
    fn rounded_path_is_finite_closed_and_uses_arc_length_instead_of_chord_speed() {
        let path = RoundedPath::new(
            Rect::from_min_max(Vec2::ZERO, Vec2::new(200.0, 80.0)),
            CornerRadii::same(20.0),
        );
        assert!((path.length - (400.0 + 40.0 * PI)).abs() < 1.0e-3);
        assert_eq!(path.sample(0.0), path.sample(path.length));
        for step in 0..100 {
            let (point, tangent) = path.sample(path.length * step as f32 / 100.0);
            assert!(point.x.is_finite() && point.y.is_finite());
            assert!((tangent.length() - 1.0).abs() < 1.0e-5);
        }
    }
}
