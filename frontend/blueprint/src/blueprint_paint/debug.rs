//! 调试态节点边框与执行连线的等弧长流光。
use eui::{Renderer, Shadow, StrokeStyle};
use math::{Color32, Rect, Vec2};

use super::{BlueprintPaint, style::blend_color};
use crate::blueprint_theme::{BlueprintCanvasTheme, CanvasColors};

/// 前锋占最后 1/8，尾迹随距离平滑衰减。边框与连线使用同一亮度曲线。
const CREST: f32 = 0.875;

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn intensity(u: f32) -> f32 {
    if u < CREST {
        smooth(u.max(0.) / CREST)
    } else {
        smooth((1. - u) / (1. - CREST))
    }
}

#[derive(Clone, Copy)]
struct FlowLight {
    base: Color32,
    halo: Color32,
    crest: Color32,
    node_glow: Color32,
    glint: Color32,
}

impl FlowLight {
    fn new(colors: CanvasColors) -> Self {
        if colors.mode == eui::ThemeMode::Light {
            // 在浅色画布上用深青轮廓衬托松石色前锋，白色高光会融进背景。
            Self {
                base: Color32::from_rgb(0, 115, 115),
                halo: blend_color(Color32::from_rgb(0, 108, 113), colors.palette.text, 0.15),
                crest: Color32::from_rgb(0, 166, 150),
                node_glow: Color32::from_rgb(0, 129, 126),
                glint: Color32::from_rgb(0, 111, 113),
            }
        } else {
            Self {
                base: Color32::from_rgb(109, 211, 177),
                halo: Color32::from_rgb(74, 176, 153),
                crest: Color32::from_rgb(168, 242, 213),
                node_glow: Color32::from_rgb(138, 230, 201),
                glint: Color32::from_rgb(227, 249, 241),
            }
        }
    }

    /// 三层连续渐变共用路径法线，避免逐小段单独绘制产生接缝。
    fn trail(self, renderer: &mut Renderer<'_>, samples: &[(Vec2, f32)], width: f32, spread: f32) {
        let mut strip = Vec::with_capacity(samples.len());
        for (radius, alpha, color, power) in [
            (4.2, 52., self.halo, 1),
            (1.8, 220., self.base, 1),
            (0.0, 250., self.glint, 4),
        ] {
            strip.clear();
            strip.extend(samples.iter().map(|&(position, strength)| {
                let ink = if power == 1 {
                    blend_color(color, self.crest, strength)
                } else {
                    color
                };
                (
                    position,
                    ink.with_alpha((strength.powi(power) * alpha).round() as u8),
                )
            }));
            // 单次渐变路径最多 2048 点；极密的手动路由按相邻端点连续绘制。
            let mut rest = strip.as_slice();
            while rest.len() > 1 {
                let count = rest.len().min(2048);
                renderer.draw_colored_polyline_aa(
                    &rest[..count],
                    width + radius * spread,
                    false,
                    false,
                    false,
                );
                rest = &rest[count - 1..];
            }
        }
    }

    fn glow(self, renderer: &mut Renderer<'_>, peak: Vec2, scale: f32, opacity: f32, wire: bool) {
        let radius = (1.55 * scale).clamp(1., 2.8);
        let tint = if wire { self.crest } else { self.node_glow };
        renderer.draw_rounded_rect_with_shadow(
            Rect::from_min_max(peak - Vec2::splat(radius), peak + Vec2::splat(radius)),
            radius,
            None,
            None,
            Some(Shadow {
                offset: Vec2::ZERO,
                spread: (0.7 * scale).clamp(0.5, 1.5),
                blur: (6.5 * scale).clamp(4., 11.),
                color: tint.with_alpha((opacity * 124.).round() as u8),
            }),
        );
    }
}

impl BlueprintPaint {
    /// 按压时沿轮廓扫过一段宽光带。亮度随弧长和抬起进度渐变，前锋不叠加点光。
    pub(crate) fn draw_grab_sheen(
        renderer: &mut Renderer<'_>,
        rect: Rect,
        radius: f32,
        scale: f32,
        progress: f32,
        lift: f32,
        accent: Color32,
    ) {
        let envelope = smooth(progress / 0.28) * smooth((1. - progress) / 0.42) * lift;
        if envelope < 0.01 || rect.width() <= 1. || rect.height() <= 1. {
            return;
        }
        let radius = radius.min(rect.width().min(rect.height()) * 0.5);
        let perimeter = rounded_rect_perimeter_length(rect, radius);
        let length = (perimeter * 0.56).min(350. * scale);
        // 在一次短按时间内从顶边滑向右边，保留长尾，避免快速绕圈。
        let peak = perimeter * (0.04 + 0.42 * progress);
        let samples = std::array::from_fn::<_, 97, _>(|i| {
            let u = i as f32 / 96.;
            let at = sample_rounded_rect_perimeter(rect, radius, peak + (u - 0.68) * length);
            let strength = smooth(u / 0.68) * smooth((1. - u) / 0.32);
            (at, strength * envelope)
        });
        let light = FlowLight {
            base: accent,
            halo: accent,
            crest: blend_color(accent, Color32::white(), 0.52),
            node_glow: accent,
            glint: blend_color(accent, Color32::white(), 0.92),
        };
        light.trail(
            renderer,
            &samples,
            (1.4 * scale).max(1.),
            (1.5 * scale).max(0.8),
        );
    }

    pub(crate) fn draw_debug_flowing_border(
        renderer: &mut Renderer<'_>,
        rect: Rect,
        corner_radius: f32,
        scale: f32,
        phase: Option<f32>,
        colors: CanvasColors,
    ) {
        if !scale.is_finite()
            || scale <= 0.
            || !rect.width().is_finite()
            || !rect.height().is_finite()
            || rect.width() <= 1.
            || rect.height() <= 1.
        {
            return;
        }
        let light = FlowLight::new(colors);
        let radius = corner_radius
            .max(0.)
            .min(rect.width().min(rect.height()) * 0.5);
        let width = (1.35 * scale).clamp(1.2, 2.5);
        let alpha = if phase.is_none() {
            230
        } else if colors.mode == eui::ThemeMode::Light {
            125
        } else {
            56
        };
        renderer.draw_rounded_rect(
            rect,
            radius,
            None,
            Some(StrokeStyle::new(light.base.with_alpha(alpha), width)),
        );
        let Some(phase) = phase.filter(|p| p.is_finite()) else {
            return;
        };
        let perimeter = rounded_rect_perimeter_length(rect, radius);
        if !perimeter.is_finite() || perimeter <= 1. {
            return;
        }
        let length = (perimeter * 0.36).min(260. * scale);
        let head = phase.rem_euclid(1.) * perimeter;
        let at = |u: f32| sample_rounded_rect_perimeter(rect, radius, head + (u - CREST) * length);
        let samples = std::array::from_fn::<_, 97, _>(|i| {
            let u = i as f32 / 96.;
            (at(u), intensity(u))
        });
        light.trail(renderer, &samples, width, (1.4 * scale).clamp(1., 2.5));
        light.glow(renderer, at(CREST), scale, 1., false);
    }

    /// 沿已绘制折线的弧长移动。只在外侧显示高光，最后用原路径和类型色恢复线芯。
    pub(crate) fn draw_wire_execution_pulse(
        renderer: &mut Renderer<'_>,
        points: &[Vec2],
        progress: f32,
        scale: f32,
        core: Color32,
        colors: CanvasColors,
    ) {
        if points.len() < 2 || !progress.is_finite() || !scale.is_finite() || scale <= 0. {
            return;
        }
        let mut cum = Vec::with_capacity(points.len());
        let mut total = 0.;
        cum.push(total);
        for pair in points.windows(2) {
            total += pair[0].distance(pair[1]);
            cum.push(total);
        }
        if !total.is_finite() || total <= 1. {
            return;
        }
        let length = (total * 0.34)
            .clamp(18. * scale, 180. * scale)
            .min(total * 0.75);
        let head = progress.clamp(0., 1.) * (total + length);
        let tail = head - length;
        let start = tail.max(0.);
        let end = head.min(total);
        if end - start <= 0.5 {
            return;
        }
        let light = FlowLight::new(colors);
        let peak = tail + CREST * length;
        let fade = smooth(peak.min(total - peak) / (length * 0.10));
        if fade > 0. {
            light.glow(
                renderer,
                sample_polyline_at_distance(points, &cum, peak),
                scale,
                fade,
                true,
            );
        }
        // 合并等弧长亮度采样和原路径拐点；不能让流光斜穿手动布线的转角。
        let first = cum.partition_point(|&s| s <= start);
        let last = cum.partition_point(|&s| s < end);
        let mut corner = first;
        let mut samples = Vec::with_capacity(41 + last - first);
        for i in 0..=40 {
            let distance = start + (end - start) * (i as f32 / 40.);
            while corner < last && cum[corner] < distance {
                samples.push((points[corner], intensity((cum[corner] - tail) / length)));
                corner += 1;
            }
            samples.push((
                sample_polyline_at_distance(points, &cum, distance),
                intensity((distance - tail) / length),
            ));
        }
        let core_width = BlueprintCanvasTheme::DEFAULT.wire_core_width * Self::wire_scale(scale);
        let spread = (1.6 * scale).clamp(1.2, 2.);
        light.trail(renderer, &samples, core_width + 1.8 * spread, spread);
        // 覆盖辉晕的整个范围，线芯始终保持与执行引脚相同的不透明颜色。
        let margin = (14. * scale).clamp(9., 24.);
        let left = cum
            .partition_point(|&s| s < start - margin)
            .saturating_sub(1);
        let right = cum
            .partition_point(|&s| s < end + margin)
            .min(points.len() - 1);
        renderer.draw_polyline_aa(&points[left..=right], StrokeStyle::new(core, core_width));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprint_theme::BlueprintTypePalette;
    use blueprint_editor::PinType;

    #[test]
    fn pulse_follows_arc_length_and_finishes_with_the_exact_flow_core_on_both_themes() {
        let mut atlas = eui::FontAtlas::default();
        let path = [
            Vec2::new(40., 20.),
            Vec2::new(100., 20.),
            Vec2::new(100., 200.),
        ];
        for theme in [eui::Theme::dark(), eui::Theme::light()] {
            let colors = CanvasColors::from_theme(&theme);
            let core = BlueprintTypePalette::from_theme(&theme).color(PinType::Flow);
            let mut renderer = Renderer::new(&mut atlas, None);
            BlueprintPaint::draw_wire_execution_pulse(
                &mut renderer,
                &path,
                0.5,
                1.,
                colors.pin(PinType::Flow),
                colors,
            );
            let mesh = renderer.into_mesh();
            let glow = mesh
                .vertices
                .iter()
                .filter(|v| v.mode == -3.)
                .collect::<Vec<_>>();
            assert_eq!(glow.len(), 4);
            let peak = glow.iter().fold(Vec2::ZERO, |sum, v| sum + v.pos) * 0.25;
            // 总长 240，脉冲长 81.6。前锋已走过首段 60，落在垂直段上。
            let expected = Vec2::new(100., 20. + (240. + 81.6) * 0.5 - 81.6 * (1. - CREST) - 60.);
            assert!(peak.distance(expected) < 0.01);
            let last_visible = mesh
                .vertices
                .iter()
                .rev()
                .find(|v| v.color.a() > 0)
                .unwrap();
            assert_eq!(last_visible.color, core);
            assert!(
                mesh.vertices
                    .iter()
                    .any(|v| v.color.a() > 80 && v.color != core && v.mode != -3.)
            );
        }
    }

    #[test]
    fn flowing_border_keeps_only_the_outline_with_reduced_motion() {
        let mut atlas = eui::FontAtlas::default();
        let mut renderer = Renderer::new(&mut atlas, None);
        let colors = CanvasColors::from_theme(&eui::Theme::light());
        BlueprintPaint::draw_debug_flowing_border(
            &mut renderer,
            Rect::from_min_max(Vec2::ZERO, Vec2::new(180., 80.)),
            7.,
            1.,
            None,
            colors,
        );
        let mesh = renderer.into_mesh();
        assert!(
            mesh.vertices
                .iter()
                .any(|v| v.mode == -2. && v.color.a() > 200)
        );
        assert!(!mesh.vertices.iter().any(|v| v.mode == -3.));
    }
}
