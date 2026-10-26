//! 有界轨道与固定信息槽绘制；复用 Renderer 的连续覆盖抗锯齿和渐变图元。

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use math::{Color32, Rect, Vec2};

use super::*;
use crate::{renderer::StrokeStyle, widgets::widget::estimate_text_size};

/// 已分配的线形轨道和固定信息槽；百分比变化不改变这些矩形。
struct LineGeometry {
    rail: Rect,
    info: Rect,
}

impl ProgressBar {
    /// 在实际 Slot 中绘制并继承宿主裁剪；非法或空几何直接跳过。
    pub(super) fn render_progress(&self, renderer: &mut Renderer) {
        if !valid_rect(self.bounds) || self.bounds.width() <= 0.0 || self.bounds.height() <= 0.0 {
            return;
        }
        renderer.push_clip(self.bounds);
        match self.config.kind {
            ProgressKind::Line => self.render_line(renderer),
            ProgressKind::Circle | ProgressKind::Dashboard => self.render_ring(renderer),
        }
        renderer.pop_clip();
    }

    /// 线形采用逻辑像素；圆形显式宽度为直径百分比，默认 6% 且至少 3 px。
    fn rail_width(&self) -> f32 {
        match self.config.kind {
            ProgressKind::Line => self.config.stroke_width.unwrap_or(match self.config.size {
                ProgressSize::Default => 8.0,
                ProgressSize::Small => 6.0,
            }),
            ProgressKind::Circle | ProgressKind::Dashboard => {
                let diameter = self.bounds.width().min(self.bounds.height());
                self.config
                    .stroke_width
                    .map(|percent| diameter * (percent / 100.0))
                    .unwrap_or_else(|| (diameter * 0.06).max(3.0))
            }
        }
    }

    /// 兼容样式的任意输入也不能产生非法字号。
    fn font_size(&self) -> f32 {
        if self.style.font_size.is_finite() {
            self.style.font_size.clamp(1.0, 512.0)
        } else {
            14.0
        }
    }

    /// 圆形默认字号随实际直径增长；Rust 或声明式显式字号始终使用样式值。
    fn circle_font_size(&self) -> f32 {
        if self.rust_font_explicit || self.declarative_font_explicit {
            self.font_size()
        } else {
            (self.bounds.width().min(self.bounds.height()) * 0.15 + 6.0).clamp(1.0, 512.0)
        }
    }

    /// 显式颜色优先，其余从当前状态和共享主题解析。
    fn resolved_color(&self) -> Color32 {
        match &self.config.stroke {
            ProgressStroke::Solid(color) => *color,
            ProgressStroke::Colors(colors) => colors[0],
            ProgressStroke::Gradient { stops, .. } => stops[0].color,
            ProgressStroke::Theme => match self.effective_status() {
                ProgressStatus::Exception => self.exception_color,
                ProgressStatus::Success => self.config.success_color.unwrap_or(self.success_color),
                _ => self.style.fill_color,
            },
        }
    }

    /// 分段颜色不足时沿用最后一项，不循环或访问越界。
    fn step_color(&self, step: usize) -> Color32 {
        match &self.config.stroke {
            ProgressStroke::Colors(colors) => colors[step.min(colors.len() - 1)],
            _ => self.resolved_color(),
        }
    }

    /// 仅按配置和分配空间计算固定轨道及信息区，不读取当前数值。
    fn line_geometry(&self) -> LineGeometry {
        let mut rail_area = self.bounds;
        let mut info = self.bounds;
        let position = self.config.percent_position;
        if self.show_info() && position.placement == ProgressInfoPlacement::Outer {
            let desired = self
                .config
                .info_text
                .as_ref()
                .map(|text| estimate_text_size(text, self.font_size()).x)
                .unwrap_or(40.0);
            let width = desired.max(40.0).min(self.bounds.width() * 0.65);
            let gap = 8.0_f32.min((self.bounds.width() - width).max(0.0));
            match position.align {
                ProgressInfoAlign::Start => {
                    info.max.x = info.min.x + width;
                    rail_area.min.x = info.max.x + gap;
                }
                ProgressInfoAlign::End => {
                    info.min.x = info.max.x - width;
                    rail_area.max.x = info.min.x - gap;
                }
                ProgressInfoAlign::Center => {
                    let text_height = (self.font_size() * 1.3).min(self.bounds.height() * 0.6);
                    info.min.y = info.max.y - text_height;
                    rail_area.max.y =
                        info.min.y - 4.0_f32.min((self.bounds.height() - text_height).max(0.0));
                }
            }
        }
        let mut height = self.rail_width();
        if self.show_info() && position.placement == ProgressInfoPlacement::Inner {
            height = height.max(self.font_size() + 8.0);
        }
        height = height.min(rail_area.height().max(0.0));
        let center_y = rail_area.min.y + rail_area.height().max(0.0) * 0.5;
        let rail = Rect::from_min_max(
            Vec2::new(rail_area.min.x, center_y - height * 0.5),
            Vec2::new(
                rail_area.max.x.max(rail_area.min.x),
                center_y + height * 0.5,
            ),
        );
        if position.placement == ProgressInfoPlacement::Inner {
            info = rail;
        }
        LineGeometry { rail, info }
    }

    /// 绘制线形轨道、独立成功覆盖层及只读信息。
    fn render_line(&self, renderer: &mut Renderer) {
        let geometry = self.line_geometry();
        let rail = geometry.rail;
        if rail.width() > 0.0 && rail.height() > 0.0 {
            if let Some(steps) = self.config.steps {
                self.render_line_steps(renderer, rail, steps);
            } else {
                let radius = if self.config.linecap == ProgressLinecap::Round {
                    rail.height() * 0.5
                } else {
                    0.0
                };
                let border = self.style.border_color.and_then(|color| {
                    (self.style.border_width.is_finite() && self.style.border_width > 0.0).then(
                        || StrokeStyle::new(color, self.style.border_width.min(rail.height())),
                    )
                });
                let track = self.line_span(rail, 1.0);
                renderer.draw_rounded_rect_aa(track, radius, Some(self.style.background), border);
                let progress = self.motion.value().clamp(0.0, 1.0);
                if progress > 0.0 {
                    let fill = self.line_span(rail, progress);
                    self.fill_line(renderer, fill, radius, None);
                    if self.active()
                        && self
                            .motion
                            .needs_frame(self.progress(), true, self.config.animate)
                    {
                        self.render_active(renderer, fill, radius);
                    }
                }
                if let Some(success) = self.config.success_percent {
                    let fraction = success / 100.0;
                    if fraction > 0.0 {
                        let rect = self.line_span(rail, fraction);
                        renderer.draw_rounded_rect_aa(
                            rect,
                            radius,
                            Some(self.config.success_color.unwrap_or(self.success_color)),
                            None,
                        );
                    }
                }
            }
        }
        if self.show_info() {
            let info = if self.config.percent_position.placement == ProgressInfoPlacement::Inner {
                self.inner_info_rect(rail)
            } else {
                geometry.info
            };
            self.render_info(renderer, info, false);
        }
    }

    /// 线形按比例裁出矩形；Butt 和 Square 都采用零圆角且不改变长度。
    fn line_span(&self, rail: Rect, progress: f32) -> Rect {
        Rect::from_min_max(
            rail.min,
            Vec2::new(rail.min.x + rail.width() * progress, rail.max.y),
        )
    }

    /// 文字跟随完成区对齐，只改变绘制位置；短填充保留最小文字槽并钳制到轨道。
    fn inner_info_rect(&self, rail: Rect) -> Rect {
        let text = self
            .config
            .info_text
            .clone()
            .unwrap_or_else(|| format!("{:.0}%", self.percent()));
        let text_width = estimate_text_size(&text, self.font_size()).x + 8.0;
        let fill = self.line_span(rail, self.motion.value().clamp(0.0, 1.0));
        let width = fill.width().max(text_width).min(rail.width());
        let x = match self.config.percent_position.align {
            ProgressInfoAlign::Start => fill.min.x,
            ProgressInfoAlign::Center => fill.min.x + (fill.width() - width) * 0.5,
            ProgressInfoAlign::End => fill.max.x - width,
        }
        .clamp(rail.min.x, (rail.max.x - width).max(rail.min.x));
        Rect::from_min_max(Vec2::new(x, rail.min.y), Vec2::new(x + width, rail.max.y))
    }

    /// 使用共享图元绘制完成矩形，不在组件内另建渐变协议。
    fn fill_line(&self, renderer: &mut Renderer, rect: Rect, radius: f32, step: Option<usize>) {
        if let ProgressStroke::Gradient { stops, angle } = &self.config.stroke {
            let stops: Vec<_> = stops.iter().map(|stop| (stop.offset, stop.color)).collect();
            renderer.draw_linear_gradient_rounded(rect, &stops, *angle, radius);
        } else {
            let color = step
                .map(|index| self.step_color(index))
                .unwrap_or_else(|| self.resolved_color());
            renderer.draw_rounded_rect_aa(rect, radius, Some(color), None);
        }
    }

    /// 分段采用就近完成段数，几何预算固定；极小尺寸下优先缩小间距。
    fn render_line_steps(&self, renderer: &mut Renderer, rail: Rect, steps: ProgressSteps) {
        let count = steps.count as f32;
        let gap = if steps.count > 1 {
            steps.gap.min(rail.width() / (count * 2.0))
        } else {
            0.0
        };
        let width = ((rail.width() - gap * (count - 1.0)) / count).max(0.0);
        let completed = (self.motion.value().clamp(0.0, 1.0) * count).round() as usize;
        let succeeded =
            (self.config.success_percent.unwrap_or(0.0) / 100.0 * count).round() as usize;
        for index in 0..steps.count {
            let x = rail.min.x + index as f32 * (width + gap);
            let rect = Rect::from_min_max(
                Vec2::new(x, rail.min.y),
                Vec2::new((x + width).min(rail.max.x), rail.max.y),
            );
            // 线形分段始终为直角矩形，不消费连续轨道的 linecap。
            let radius = 0.0;
            if index < completed || index < succeeded {
                if index < succeeded {
                    renderer.draw_rounded_rect_aa(
                        rect,
                        radius,
                        Some(self.config.success_color.unwrap_or(self.success_color)),
                        None,
                    );
                } else {
                    self.fill_line(renderer, rect, radius, Some(index));
                }
            } else {
                renderer.draw_rounded_rect_aa(rect, radius, Some(self.style.background), None);
            }
        }
    }

    /// 高光使用有界透明渐变；减少动效、关闭动效或非活动状态不会走此路径。
    fn render_active(&self, renderer: &mut Renderer, fill: Rect, radius: f32) {
        let phase = self.motion.phase;
        let head = -0.3 + phase * 1.6;
        let white = |alpha| Color32::from_rgba_unmultiplied(255, 255, 255, alpha);
        let offsets = [
            (0.0, white(0)),
            ((head - 0.3).clamp(0.0, 1.0), white(0)),
            (head.clamp(0.0, 1.0), white(80)),
            ((head + 0.02).clamp(0.0, 1.0), white(0)),
            (1.0, white(0)),
        ];
        renderer.draw_linear_gradient_rounded(fill, &offsets, 90.0, radius);
    }

    /// 将缺口中心方向转换为顺时针弧起点，完整圆环固定从顶部开始。
    fn ring_geometry(&self) -> (Vec2, f32, f32, f32, f32) {
        let diameter = self.bounds.width().min(self.bounds.height());
        let width = self.rail_width().min(diameter * 0.45);
        let radius = ((diameter - width) * 0.5).max(0.0);
        let center = self.bounds.min + self.bounds.size() * 0.5;
        let gap = if self.config.kind == ProgressKind::Dashboard {
            self.config.gap_degree.to_radians()
        } else {
            0.0
        };
        let gap_center = match self.config.gap_placement {
            ProgressGapPlacement::Top => -FRAC_PI_2,
            ProgressGapPlacement::Bottom => FRAC_PI_2,
            ProgressGapPlacement::Start => PI,
            ProgressGapPlacement::End => 0.0,
        };
        let start = if gap > 0.0 {
            gap_center + gap * 0.5
        } else {
            -FRAC_PI_2
        };
        (center, radius, width, start, TAU - gap)
    }

    /// 绘制圆环或仪表盘，连续成功段与普通段不重叠，小圆省略行内文字。
    fn render_ring(&self, renderer: &mut Renderer) {
        let (center, radius, width, start, sweep) = self.ring_geometry();
        if radius <= 0.0 || width <= 0.0 {
            return;
        }
        let progress = self.motion.value().clamp(0.0, 1.0);
        if let Some(steps) = self.config.steps {
            let unit = sweep / steps.count as f32;
            let diameter = self.bounds.width().min(self.bounds.height());
            let gap = steps.gap * (diameter / 100.0) / radius;
            let step_sweep = (unit - gap).max(0.0);
            let completed = (progress * steps.count as f32).round() as usize;
            let success = (self.config.success_percent.unwrap_or(0.0) / 100.0 * steps.count as f32)
                .round() as usize;
            for index in 0..steps.count {
                let angle = start + unit * index as f32;
                let color = if index >= completed && index >= success {
                    Some(self.style.background)
                } else if index < success {
                    Some(self.config.success_color.unwrap_or(self.success_color))
                } else if matches!(self.config.stroke, ProgressStroke::Gradient { .. }) {
                    None
                } else {
                    Some(self.step_color(index))
                };
                self.draw_arc_segment(
                    renderer,
                    center,
                    radius,
                    width,
                    angle,
                    step_sweep,
                    color,
                    false,
                    (false, false),
                );
            }
        } else {
            let closed = self.config.kind == ProgressKind::Circle || self.config.gap_degree == 0.0;
            self.draw_arc(
                renderer,
                center,
                radius,
                width,
                start,
                sweep,
                Some(self.style.background),
                closed,
            );
            // 成功段与普通剩余段相邻，半透明颜色不会覆盖到整段主色上。
            let success = self.config.success_percent.unwrap_or(0.0) / 100.0;
            let remaining = (progress - success).max(0.0);
            let full = closed && progress.max(success) >= 1.0;
            if success > 0.0 {
                self.draw_arc_segment(
                    renderer,
                    center,
                    radius,
                    width,
                    start,
                    sweep * success,
                    Some(self.config.success_color.unwrap_or(self.success_color)),
                    closed && success >= 1.0,
                    (!full, remaining <= 0.0 && !full),
                );
            }
            if remaining > 0.0 {
                self.draw_arc_segment(
                    renderer,
                    center,
                    radius,
                    width,
                    start + sweep * success,
                    sweep * remaining,
                    None,
                    closed && success == 0.0 && progress >= 1.0,
                    (success == 0.0 && !full, !full),
                );
            }
        }
        if self.show_info() && self.bounds.width().min(self.bounds.height()) > 20.0 {
            let inset = width + 4.0;
            let diameter = self.bounds.width().min(self.bounds.height());
            let half = (diameter * 0.5 - inset).max(0.0);
            let info = Rect::from_min_max(center - Vec2::splat(half), center + Vec2::splat(half));
            self.render_info(renderer, info, true);
        }
    }

    /// 每个圆弧使用连续共享顶点；采样数由圆弧长度决定且最多 1024，端帽不拆分叠色。
    #[allow(clippy::too_many_arguments)]
    fn draw_arc(
        &self,
        renderer: &mut Renderer,
        center: Vec2,
        radius: f32,
        width: f32,
        start: f32,
        sweep: f32,
        color: Option<Color32>,
        closed: bool,
    ) {
        self.draw_arc_segment(
            renderer,
            center,
            radius,
            width,
            start,
            sweep,
            color,
            closed,
            (true, true),
        );
    }

    /// 仅轨道最外侧端点拥有端帽；成功与普通段交界使用平截，保持渐变的原空间坐标。
    #[allow(clippy::too_many_arguments)]
    fn draw_arc_segment(
        &self,
        renderer: &mut Renderer,
        center: Vec2,
        radius: f32,
        width: f32,
        start: f32,
        sweep: f32,
        color: Option<Color32>,
        closed: bool,
        caps: (bool, bool),
    ) {
        if sweep <= 0.0 {
            return;
        }
        let segments = (sweep * radius.sqrt() * 2.0).ceil().clamp(4.0, 1024.0) as usize;
        let count = if closed { segments } else { segments + 1 };
        let mut points = Vec::with_capacity(count);
        for index in 0..count {
            let angle = start + sweep * index as f32 / segments as f32;
            let position = center + Vec2::new(angle.cos(), angle.sin()) * radius;
            let color = color.unwrap_or_else(|| self.gradient_color(position, center, radius));
            points.push((position, color));
        }
        if !closed && self.config.linecap == ProgressLinecap::Square && points.len() >= 2 {
            let last = points.len() - 1;
            let start_tangent = Vec2::new(-start.sin(), start.cos());
            let end = start + sweep;
            let end_tangent = Vec2::new(-end.sin(), end.cos());
            if caps.0 {
                points[0].0 -= start_tangent * (width * 0.5);
            }
            if caps.1 {
                points[last].0 += end_tangent * (width * 0.5);
            }
        }
        let round = self.config.linecap == ProgressLinecap::Round;
        renderer.draw_colored_polyline_aa(&points, width, closed, round && caps.0, round && caps.1);
    }

    /// 在整圆原始空间采样有界色标；分段不会重置渐变方向或插值范围。
    fn gradient_color(&self, position: Vec2, center: Vec2, radius: f32) -> Color32 {
        let ProgressStroke::Gradient { stops, angle } = &self.config.stroke else {
            return self.resolved_color();
        };
        let radians = angle.rem_euclid(360.0).to_radians();
        let direction = Vec2::new(radians.sin(), -radians.cos());
        let offset = (((position - center).x * direction.x + (position - center).y * direction.y)
            / (radius * 2.0)
            + 0.5)
            .clamp(0.0, 1.0);
        let mut previous = stops[0];
        if offset < previous.offset {
            return previous.color;
        }
        for current in stops.iter().copied().skip(1) {
            if offset < current.offset {
                let t = ((offset - previous.offset) / (current.offset - previous.offset))
                    .clamp(0.0, 1.0);
                return interpolate_color(previous.color, current.color, t);
            }
            previous = current;
        }
        previous.color
    }

    /// 自定义文字优先，线形内部使用数字，其余位置可显示状态标记。
    fn render_info(&self, renderer: &mut Renderer, slot: Rect, ring: bool) {
        if slot.width() <= 0.0 || slot.height() <= 0.0 {
            return;
        }
        renderer.push_clip(slot);
        let status = self.effective_status();
        if self.config.info_text.is_none()
            && (ring || self.config.percent_position.placement == ProgressInfoPlacement::Outer)
            && matches!(status, ProgressStatus::Success | ProgressStatus::Exception)
        {
            self.render_status_icon(renderer, slot, status, ring);
            renderer.pop_clip();
            return;
        }
        let text = self
            .config
            .info_text
            .clone()
            .unwrap_or_else(|| format!("{:.0}%", self.percent()));
        let requested_font_size = if ring {
            self.circle_font_size()
        } else {
            self.font_size()
        };
        let layout = renderer.layout_text(&text, requested_font_size, Vec2::ZERO, None);
        let measured_size = layout.bounds.size();
        let fit = if ring {
            (slot.width() / measured_size.x.max(1.0))
                .min(slot.height() / measured_size.y.max(1.0))
                .min(1.0)
                .max(1.0 / requested_font_size)
        } else {
            1.0
        };
        let font_size = requested_font_size * fit;
        let size = measured_size * fit;
        let align =
            if ring || self.config.percent_position.placement == ProgressInfoPlacement::Outer {
                ProgressInfoAlign::Center
            } else {
                self.config.percent_position.align
            };
        let x = match align {
            ProgressInfoAlign::Start => slot.min.x + 4.0,
            ProgressInfoAlign::Center => slot.min.x + (slot.width() - size.x) * 0.5,
            ProgressInfoAlign::End => slot.max.x - size.x - 4.0,
        };
        let origin = Vec2::new(x, slot.min.y + (slot.height() - size.y) * 0.5);
        let inner = !ring && self.config.percent_position.placement == ProgressInfoPlacement::Inner;
        let fully_filled = if inner {
            let rail = self.line_geometry().rail;
            let fill = self.line_span(rail, self.motion.value().clamp(0.0, 1.0));
            fill.width() > 0.0 && slot.min.x >= fill.min.x && slot.max.x <= fill.max.x
        } else {
            false
        };
        renderer.draw_text(
            origin,
            &text,
            if fully_filled {
                self.on_accent
            } else {
                self.style.text_color
            },
            font_size,
            None,
        );
        renderer.pop_clip();
    }

    /// 状态标记使用共享抗锯齿路径，不依赖字体是否提供图标字形。
    fn render_status_icon(
        &self,
        renderer: &mut Renderer,
        slot: Rect,
        status: ProgressStatus,
        ring: bool,
    ) {
        let center = slot.min + slot.size() * 0.5;
        let size = slot.width().min(slot.height()).min(if ring {
            self.circle_font_size() * (14.0 / 12.0)
        } else {
            14.0
        });
        let color = if status == ProgressStatus::Success {
            self.config.success_color.unwrap_or(self.success_color)
        } else {
            self.exception_color
        };
        if !ring {
            let rect = Rect::from_min_max(
                center - Vec2::splat(size * 0.5),
                center + Vec2::splat(size * 0.5),
            );
            renderer.draw_rounded_rect_aa(rect, size * 0.5, Some(color), None);
        }
        let color = if ring { color } else { self.on_accent };
        let unit = size * if ring { 0.35 } else { 0.24 };
        let width = if ring {
            (size * (2.5 / 28.0)).max(0.75)
        } else {
            1.5
        };
        let points = if status == ProgressStatus::Success {
            vec![
                (center + Vec2::new(-unit, 0.0), color),
                (center + Vec2::new(-unit * 0.2, unit * 0.75), color),
                (center + Vec2::new(unit, -unit * 0.8), color),
            ]
        } else {
            vec![
                (center + Vec2::new(-unit, -unit), color),
                (center + Vec2::new(unit, unit), color),
            ]
        };
        renderer.draw_colored_polyline_aa(&points, width, false, true, true);
        if status == ProgressStatus::Exception {
            renderer.draw_colored_polyline_aa(
                &[
                    (center + Vec2::new(-unit, unit), color),
                    (center + Vec2::new(unit, -unit), color),
                ],
                width,
                false,
                true,
                true,
            );
        }
    }
}

/// 预乘 sRGB 插值避免透明渐变产生暗边，最终仍返回作者颜色字节。
fn interpolate_color(first: Color32, last: Color32, t: f32) -> Color32 {
    let a = first.a() as f32 / 255.0;
    let b = last.a() as f32 / 255.0;
    let alpha = a + (b - a) * t;
    let channel = |x: u8, y: u8| {
        if alpha <= 0.0 {
            0
        } else {
            ((x as f32 * a + (y as f32 * b - x as f32 * a) * t) / alpha)
                .round()
                .clamp(0.0, 255.0) as u8
        }
    };
    Color32::from_rgba_unmultiplied(
        channel(first.r(), last.r()),
        channel(first.g(), last.g()),
        channel(first.b(), last.b()),
        (alpha * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}
