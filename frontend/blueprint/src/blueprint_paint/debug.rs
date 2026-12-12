//! 调试态节点边框与执行连线的等弧长流光。
use eui::{Renderer, Shadow, StrokeStyle};
use math::{Color32, Rect, Vec2};

use super::{BlueprintPaint, style::blend_color};

impl BlueprintPaint {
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
        let radius = corner_radius.max(0.0).min(width * 0.5).min(height * 0.5);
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
            cum.push(
                cum.last().copied().unwrap_or(0.0) + if step.is_finite() { step } else { 0.0 },
            );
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
