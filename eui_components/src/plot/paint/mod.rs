mod geometry;
#[cfg(test)]
mod tests;

use geometry::*;
use super::*;
use eui::{FontFamily, FontFamilyList, FontRole};

// 绘制层设计语言（对齐 Muse 原型 v1）：
// 网格极淡退后、无黑框、坐标轴只深一档；主曲线 2.5px 圆头 + 深色微光 + 真顶点色渐变填充；
// 关键点白心圆点 + 等宽胶囊标签；hover 十字参考线同时吸附多曲线；
// 图例衬线数学字体（Cell Math）；画布右上角 +/−/⌂ 与左下角视口读数。

impl Plot {
    pub(super) fn paint(&self, r: &mut Renderer) {
        // 无边框盒子：圆角底面即可，网格自己交代范围。
        r.draw_rounded_rect_aa(
            self.bounds,
            self.corner_radius,
            Some(self.style.background),
            Some(StrokeStyle::new(self.style.grid.with_alpha(55), 1.)),
        );
        let rect = self.plot_rect();
        if rect.width() <= 1. || rect.height() <= 1. {
            return;
        }
        r.push_clip(self.bounds);
        let (xs, x_step) = ticks(self.view.x, rect.width() as f64);
        let (ys, y_step) = ticks(self.view.y, rect.height() as f64);
        if self.tick_placement == PlotTickPlacement::Frame {
            self.paint_legend(r, rect);
        }
        r.push_clip(rect);
        self.paint_grid(r, rect, &xs, x_step, true);
        self.paint_grid(r, rect, &ys, y_step, false);
        self.paint_axes(r, rect);
        self.paint_curves(r, rect);
        self.paint_annotations(r, rect);
        if self.tick_placement == PlotTickPlacement::Axes {
            self.paint_tick_labels(r, rect, &xs, &ys);
            self.paint_legend(r, rect);
        }
        self.paint_overlay_controls(r, rect);
        self.paint_hover(r, rect);
        r.pop_clip();
        if self.tick_placement == PlotTickPlacement::Frame {
            self.paint_tick_labels(r, rect, &xs, &ys);
        }
        if self.series.is_empty() {
            r.draw_text(
                rect.min + Vec2::new(18., 18.),
                "无曲线 · 添加点列或函数",
                self.style.text.with_alpha(150),
                14.,
                Some(rect.width() - 30.),
            );
        }
        for (i, s) in self.series.iter().filter(|s| s.visible).enumerate() {
            if let PlotStatus::Error(e) = &s.status {
                r.draw_text(
                    rect.min + Vec2::new(8., 8. + i as f32 * 18.),
                    e,
                    self.style.text.with_alpha(190),
                    12.,
                    Some(rect.width() - 16.),
                );
            }
        }
        r.pop_clip();
    }

    /// 图例做成胶囊 chip：色段与曲线同色同宽，标签使用衬线数学字体（Cell Math），超出宽度自动换行（最多 4 行）。
    /// 不再在 Sampling 期间拼接“更新中”文案，彻底避免文字闪烁与布局抖动。
    fn paint_legend(&self, r: &mut Renderer, rect: Rect) {
        const MAX_LEGEND_ROWS: usize = 4;
        const ROW_STEP: f32 = 26.;
        let floating = self.tick_placement == PlotTickPlacement::Axes;
        let math_families =
            FontFamilyList::new([FontFamily::named("Cell Math"), FontFamily::SystemUi]);
        let left_margin = if floating {
            rect.min.x + 12.
        } else {
            self.bounds.min.x + 12.
        };
        let max_x = if floating {
            // 为右上角竖排按钮留出安全避让区。
            let btn_reserve = if self.overlay_button_rects().is_some() {
                54.
            } else {
                12.
            };
            (rect.max.x - btn_reserve).max(left_margin + 40.)
        } else {
            self.bounds.max.x - 8.
        };
        let base_top = if floating {
            rect.min.y + 12.
        } else {
            self.bounds.min.y + 8.
        };
        let chip_fill = if floating {
            self.style.background.with_alpha(222)
        } else {
            self.style.text.with_alpha(13)
        };
        let mut legend = left_margin;
        let mut row = 0usize;
        for s in self.series.iter().filter(|s| s.visible) {
            let badge = match &s.status {
                PlotStatus::Ready | PlotStatus::Sampling => "",
                PlotStatus::AwaitingRuntime => " · 运行时绘制",
                PlotStatus::Limited => " · 采样受限",
                PlotStatus::Error(_) => " · 错误",
            };
            let label = format!("{}{badge}", s.label);
            let text_w = r
                .layout_text_with_families(
                    &label,
                    12.5,
                    Vec2::ZERO,
                    Some(240.),
                    math_families.clone(),
                )
                .bounds
                .width();
            let chip_w = 34. + text_w + 12.;
            if legend > left_margin && legend + chip_w > max_x {
                row += 1;
                if row >= MAX_LEGEND_ROWS {
                    break;
                }
                legend = left_margin;
            }
            let top = base_top + row as f32 * ROW_STEP;
            let chip = Rect::from_min_max(
                Vec2::new(legend, top),
                Vec2::new((legend + chip_w).min(max_x), top + 22.),
            );
            if chip.width() <= 38. {
                break;
            }
            r.draw_rounded_rect_aa(
                chip,
                11.,
                Some(chip_fill),
                Some(StrokeStyle::new(self.style.grid, 1.)),
            );
            let cy = top + 11.;
            // 若异步采样罕见地超过 350ms，仅轻微柔化色段透明度，不改变布局也不闪文字。
            let swatch = if matches!(s.status, PlotStatus::Sampling) && s.sampling_elapsed >= 0.35 {
                s.color.with_alpha(130)
            } else {
                s.color
            };
            let swatch_width = s
                .stroke_width
                .unwrap_or(self.style.curve_width)
                .clamp(1.0, 4.0);
            stroke_styled(
                r,
                &[Vec2::new(legend + 10., cy), Vec2::new(legend + 26., cy)],
                swatch,
                swatch_width,
                s.line_style,
            );
            let text_layout = r.layout_text_with_families(
                &label,
                12.5,
                Vec2::new(legend + 34., top + 3.5),
                Some((chip.width() - 46.).clamp(24., 240.)),
                math_families.clone(),
            );
            let _ = r.draw_text_layout(&text_layout, self.style.text.with_alpha(230));
            legend = chip.max.x + 8.;
        }
    }

    /// 画布浮层控件：右上角竖排 + / − / ⌂ 快捷缩放复位胶囊，左下角等宽视口读数，右下角交互提示。
    fn paint_overlay_controls(&self, r: &mut Renderer, rect: Rect) {
        if let Some(btns) = self.overlay_button_rects() {
            let pill = Rect::from_min_max(
                btns[0].min - Vec2::new(2., 2.),
                btns[2].max + Vec2::new(2., 2.),
            );
            r.draw_rounded_rect_aa(
                pill,
                10.,
                Some(self.style.background.with_alpha(228)),
                Some(StrokeStyle::new(self.style.grid, 1.)),
            );
            let glyphs = ["+", "−", "⌂"];
            for (idx, (btn, glyph)) in btns.iter().zip(glyphs.iter()).enumerate() {
                if idx > 0 {
                    let sep_y = (btn.min.y - 1.0).floor() + 0.5;
                    r.draw_polyline(
                        &[
                            Vec2::new(btn.min.x + 5., sep_y),
                            Vec2::new(btn.max.x - 5., sep_y),
                        ],
                        StrokeStyle::new(self.style.grid.with_alpha(55), 1.),
                        false,
                    );
                }
                let hovered = self.hovered_overlay == Some(idx);
                if hovered {
                    r.draw_rounded_rect_aa(*btn, 7., Some(self.style.text.with_alpha(26)), None);
                }
                let font_size = if idx == 2 { 16.0 } else { 14.0 };
                let layout = r.layout_text_with_role(
                    glyph,
                    font_size,
                    Vec2::ZERO,
                    Some(28.),
                    FontRole::Monospace,
                );
                let sz = layout.bounds.size();
                let origin = Vec2::new(
                    btn.min.x + (btn.width() - sz.x) * 0.5,
                    btn.min.y + (btn.height() - sz.y) * 0.5 - 1.,
                );
                let positioned = r.layout_text_with_role(
                    glyph,
                    font_size,
                    origin,
                    Some(28.),
                    FontRole::Monospace,
                );
                let color = if hovered {
                    self.style.text
                } else {
                    self.style.text.with_alpha(195)
                };
                let _ = r.draw_text_layout(&positioned, color);
            }
        }
        let mut readout_right = rect.min.x;
        if self.show_range_pill && rect.width() >= 260. && rect.height() >= 140. {
            let px_per_unit = (rect.width() as f64 / (self.view.x[1] - self.view.x[0])).round();
            let readout = format!(
                "x [{}, {}] · y [{}, {}] · 1u = {px_per_unit:.0}px",
                number(self.view.x[0]),
                number(self.view.x[1]),
                number(self.view.y[0]),
                number(self.view.y[1]),
            );
            let max_text_w = (rect.width() - 30.).max(40.);
            let sz = r
                .layout_text_with_role(
                    &readout,
                    11.,
                    Vec2::ZERO,
                    Some(max_text_w),
                    FontRole::Monospace,
                )
                .bounds
                .size();
            let area = Rect::from_min_max(
                Vec2::new(rect.min.x + 10., rect.max.y - sz.y - 14.),
                Vec2::new(
                    (rect.min.x + 10. + sz.x + 14.).min(rect.max.x - 10.),
                    rect.max.y - 8.,
                ),
            );
            readout_right = area.max.x;
            r.draw_rounded_rect_aa(
                area,
                6.,
                Some(self.style.background.with_alpha(205)),
                Some(StrokeStyle::new(self.style.grid.with_alpha(45), 1.)),
            );
            let readout_layout = r.layout_text_with_role(
                &readout,
                11.,
                area.min + Vec2::new(7., 3.),
                Some((area.width() - 12.).max(24.)),
                FontRole::Monospace,
            );
            let _ = r.draw_text_layout(&readout_layout, self.style.text.with_alpha(165));
        }
        // 右下角极淡交互提示（仅在空间充裕、不会撞到左下角读数时显示）。
        let hint = "拖动平移 · 滚轮缩放 · 双击复位";
        if rect.width() >= 480. && rect.height() >= 180. {
            let hint_sz = r
                .layout_text(hint, 11., Vec2::ZERO, Some(220.))
                .bounds
                .size();
            let hint_left = rect.max.x - hint_sz.x - 12.;
            if hint_left > readout_right + 16. {
                r.draw_text(
                    Vec2::new(hint_left, rect.max.y - hint_sz.y - 11.),
                    hint,
                    self.style.text.with_alpha(105),
                    11.,
                    Some(220.),
                );
            }
        }
    }

    /// 主网格 + 五分之一步长的次网格；次网格只在间距够宽时出现。
    fn paint_grid(&self, r: &mut Renderer, rect: Rect, major: &[f64], step: f64, vertical: bool) {
        let minor_color = self
            .style
            .grid
            .with_alpha((self.style.grid.a() as f32 * 0.45) as u8);
        let span_px = if vertical {
            rect.width()
        } else {
            rect.height()
        } as f64;
        let range = if vertical { self.view.x } else { self.view.y };
        if step > 0. && span_px * (step / 5.) / (range[1] - range[0]) >= 14. {
            for v in minor_ticks(range, step) {
                let Some(p) = self.grid_line_pos(rect, v, vertical) else {
                    continue;
                };
                draw_grid_line(r, rect, p, vertical, minor_color);
            }
        }
        for v in major {
            let Some(p) = self.grid_line_pos(rect, *v, vertical) else {
                continue;
            };
            draw_grid_line(r, rect, p, vertical, self.style.grid);
        }
    }

    fn grid_line_pos(&self, _rect: Rect, v: f64, vertical: bool) -> Option<f32> {
        let p = if vertical {
            self.world_to_screen(PlotPoint::new(v, self.view.y[0]))?
        } else {
            self.world_to_screen(PlotPoint::new(self.view.x[0], v))?
        };
        Some(if vertical { p.x } else { p.y })
    }

    fn paint_axes(&self, r: &mut Renderer, rect: Rect) {
        if self.view.x[0] <= 0.
            && self.view.x[1] >= 0.
            && let Some(p) = self.world_to_screen(PlotPoint::new(0., self.view.y[0]))
        {
            let x = p.x.floor() + 0.5;
            r.draw_polyline(
                &[Vec2::new(x, rect.min.y), Vec2::new(x, rect.max.y)],
                StrokeStyle::new(self.style.axis, 1.2),
                false,
            );
        }
        if self.view.y[0] <= 0.
            && self.view.y[1] >= 0.
            && let Some(p) = self.world_to_screen(PlotPoint::new(self.view.x[0], 0.))
        {
            let y = p.y.floor() + 0.5;
            r.draw_polyline(
                &[Vec2::new(rect.min.x, y), Vec2::new(rect.max.x, y)],
                StrokeStyle::new(self.style.axis, 1.2),
                false,
            );
        }
    }

    fn paint_curves(&self, r: &mut Renderer, rect: Rect) {
        // 填充基线：x 轴在视图内取 y=0，否则钳到最近边缘。
        let base_y = 0f64.clamp(self.view.y[0], self.view.y[1]);
        let baseline = self
            .world_to_screen(PlotPoint::new(self.view.x[0], base_y))
            .map(|p| p.y)
            .unwrap_or(rect.max.y);
        let dark = is_dark_surface(self.style.background);
        let secondary_width = (self.style.curve_width - 0.3).max(1.5);
        let y_span = (self.view.y[1] - self.view.y[0]).abs();
        let draw_curve = |r: &mut Renderer,
                          curve: &SampledCurve,
                          color: Color32,
                          width: f32,
                          line_style: PlotLineStyle,
                          _fill: bool,
                          glow: bool| {
            for segment in &curve.segments {
                if let [point] = segment.as_slice()
                    && point.x >= self.view.x[0]
                    && point.x <= self.view.x[1]
                    && point.y >= self.view.y[0]
                    && point.y <= self.view.y[1]
                    && let Some(p) = self.world_to_screen(*point)
                {
                    paint_key_point(r, p, 4.6, color);
                }
                let runs = screen_runs(segment, rect, self.view);
                for run in &runs {
                    // 深色主题双层极柔和微光，模拟平滑光晕而非硬边轮廓。
                    if dark && glow && matches!(line_style, PlotLineStyle::Solid) {
                        stroke_round(r, run, color.with_alpha(8), width + 5.5);
                        stroke_round(r, run, color.with_alpha(18), width + 2.4);
                    }
                    stroke_styled(r, run, color, width, line_style);
                }
            }
        };
        for (idx, s) in self.series.iter().filter(|s| s.visible).enumerate() {
            let is_primary = idx == 0;
            let width = s.stroke_width.unwrap_or(if is_primary {
                self.style.curve_width
            } else {
                secondary_width
            });
            let curve = s.display_curve(y_span);
            if self.show_area_fill && should_emit_area_fill(is_primary, s.line_style, &curve.segments) {
                // 将所有有效有限点（含 FunctionSampler 视口外裁剪留下的单点）合并为连续的
                // x 单调填充序列，仅在异侧渐近线跳变或大定义域缺口处断开，彻底消除竖向黑条断缝。
                for run in unified_area_fill_runs(&curve.segments, rect, self.view) {
                    paint_area_fill(r, &run, baseline, s.color);
                }
            }
            draw_curve(
                r,
                curve.as_ref(),
                s.color,
                width,
                s.line_style,
                false,
                is_primary,
            );
        }
        for trace in &self.traces {
            draw_curve(
                r,
                trace.curve.as_ref(),
                trace.color.with_alpha(165),
                1.5,
                PlotLineStyle::Solid,
                false,
                false,
            );
        }
    }

    fn paint_annotations(&self, r: &mut Renderer, rect: Rect) {
        let hovered_handle = self.hover.and_then(|h| self.point_at(h)).map(|(id, _)| id);
        // Reserve all handles before placing the first caption, including later points.
        let mut occupied: Vec<Rect> = self
            .annotations
            .iter()
            .filter_map(|item| {
                let PlotAnnotation::Point { position, .. } = item else {
                    return None;
                };
                self.world_to_screen(*position)
                    .map(|p| Rect::from_center_size(p, Vec2::new(19., 19.)))
            })
            .collect();
        for a in &self.annotations {
            match a {
                PlotAnnotation::Point {
                    position,
                    label,
                    color,
                } => {
                    if position.x >= self.view.x[0]
                        && position.x <= self.view.x[1]
                        && position.y >= self.view.y[0]
                        && position.y <= self.view.y[1]
                        && let Some(p) = self.world_to_screen(*position)
                    {
                        let caption = if let Some((id, caption)) = drag_label(label) {
                            let grabbed = self
                                .drag
                                .as_ref()
                                .and_then(|d| d.point.as_ref())
                                .is_some_and(|point| point.id == id);
                            let radius = if grabbed || hovered_handle == Some(id) {
                                8.5
                            } else {
                                6.5
                            };
                            paint_key_point(r, p, radius, *color);
                            caption
                        } else {
                            paint_key_point(r, p, 4.6, *color);
                            label.as_str()
                        };
                        if !caption.is_empty() {
                            let size = r
                                .layout_text_with_role(
                                    caption,
                                    11.,
                                    Vec2::ZERO,
                                    Some(200.),
                                    FontRole::Monospace,
                                )
                                .bounds
                                .size();
                            if let Some(area) = point_caption(rect, p, size, &occupied) {
                                occupied.push(area);
                                paint_capsule(r, area, self.style.background, self.style.grid);
                                draw_mono(r, area.min + Vec2::new(9., 3.), caption, *color, 11.);
                            }
                        }
                    }
                }
                PlotAnnotation::Vertical { x, label, color } => {
                    if *x >= self.view.x[0]
                        && *x <= self.view.x[1]
                        && let Some(p) = self.world_to_screen(PlotPoint::new(*x, self.view.y[0]))
                    {
                        dashed_line(
                            r,
                            Vec2::new(p.x, rect.min.y),
                            Vec2::new(p.x, rect.max.y),
                            color.with_alpha(115),
                        );
                        if !label.is_empty() {
                            let size = r
                                .layout_text(label, 11., Vec2::ZERO, Some(180.))
                                .bounds
                                .size();
                            let w = size.x + 16.;
                            let left = (p.x + 8.).min(rect.max.x - w - 4.).max(rect.min.x + 4.);
                            let area = Rect::from_min_max(
                                Vec2::new(left, rect.min.y + 6.),
                                Vec2::new(left + w, rect.min.y + 6. + size.y + 6.),
                            );
                            paint_capsule(r, area, self.style.background, self.style.grid);
                            r.draw_text(
                                area.min + Vec2::new(8., 2.),
                                label,
                                *color,
                                11.,
                                Some(180.),
                            );
                        }
                    }
                }
                PlotAnnotation::Horizontal { y, label, color } => {
                    if *y >= self.view.y[0]
                        && *y <= self.view.y[1]
                        && let Some(p) = self.world_to_screen(PlotPoint::new(self.view.x[0], *y))
                    {
                        dashed_line(
                            r,
                            Vec2::new(rect.min.x, p.y),
                            Vec2::new(rect.max.x, p.y),
                            color.with_alpha(115),
                        );
                        if !label.is_empty() {
                            let size = r
                                .layout_text(label, 11., Vec2::ZERO, Some(180.))
                                .bounds
                                .size();
                            let w = size.x + 16.;
                            let top = (p.y + 8.)
                                .min(rect.max.y - size.y - 10.)
                                .max(rect.min.y + 4.);
                            let area = Rect::from_min_max(
                                Vec2::new(rect.min.x + 6., top),
                                Vec2::new(rect.min.x + 6. + w, top + size.y + 6.),
                            );
                            paint_capsule(r, area, self.style.background, self.style.grid);
                            r.draw_text(
                                area.min + Vec2::new(8., 2.),
                                label,
                                *color,
                                11.,
                                Some(180.),
                            );
                        }
                    }
                }
            }
        }
    }

    /// hover：十字虚线探针 + 按当前精确 x 共线吸附所有可见曲线 + 自动避让边缘与浮层的读数卡片。
    fn paint_hover(&self, r: &mut Renderer, rect: Rect) {
        let Some(p) = self.hover else { return };
        if p.x < rect.min.x || p.x > rect.max.x || p.y < rect.min.y || p.y > rect.max.y {
            return;
        }
        let Some(cursor_world) = self.screen_to_world(p) else {
            return;
        };
        let guide = self.style.axis.with_alpha(102);
        dashed_line(
            r,
            Vec2::new(p.x.floor() + 0.5, rect.min.y),
            Vec2::new(p.x.floor() + 0.5, rect.max.y),
            guide,
        );
        dashed_line(
            r,
            Vec2::new(rect.min.x, p.y.floor() + 0.5),
            Vec2::new(rect.max.x, p.y.floor() + 0.5),
            guide,
        );

        let y_span = (self.view.y[1] - self.view.y[0]).abs();
        let mut probe_rows: Vec<(Color32, String, PlotPoint, Vec2)> = Vec::new();
        for s in self.series.iter().filter(|s| s.visible) {
            let curve = s.display_curve(y_span);
            // 优先在单调曲线上按精确 cursor_world.x 共线插值，使多曲线读数严格同 x、丝滑无跳格。
            if let Some(y) = morph::eval_monotonic_y(&curve.segments, cursor_world.x)
                && y >= self.view.y[0]
                && y <= self.view.y[1]
            {
                let world = PlotPoint::new(cursor_world.x, y);
                if let Some(screen) = self.world_to_screen(world) {
                    paint_key_point(r, screen, 4.6, s.color);
                    probe_rows.push((s.color, s.label.clone(), world, screen));
                    continue;
                }
            }
            // 参数曲线/非单调点列回退到 24px 邻域最近点吸附。
            let mut candidates: Vec<(Vec2, PlotPoint, Color32)> = Vec::new();
            let total: usize = curve.segments.iter().map(Vec::len).sum();
            let stride = (total / 8000).max(1);
            for point in curve.segments.iter().flatten().step_by(stride) {
                if point.x >= self.view.x[0]
                    && point.x <= self.view.x[1]
                    && point.y >= self.view.y[0]
                    && point.y <= self.view.y[1]
                    && let Some(screen) = self.world_to_screen(*point)
                {
                    candidates.push((screen, *point, s.color));
                }
            }
            if let Some((screen, world, color)) = snap_point(&candidates, p, 24.) {
                paint_key_point(r, screen, 4.6, color);
                probe_rows.push((color, s.label.clone(), world, screen));
            }
        }

        let header = if probe_rows.is_empty() {
            format!("({}, {})", number(cursor_world.x), number(cursor_world.y))
        } else {
            format!("x = {}", number(cursor_world.x))
        };
        let row_texts: Vec<(Color32, String)> = probe_rows
            .iter()
            .map(|(color, label, world, _)| {
                let short = truncate_chars(label, 18);
                (*color, format!("{short} = {}", number(world.y)))
            })
            .collect();
        let max_line_w = (rect.width() - 48.).clamp(120., 280.);
        let mut max_w = r
            .layout_text_with_role(&header, 11., Vec2::ZERO, None, FontRole::Monospace)
            .bounds
            .width();
        for (_, text) in &row_texts {
            max_w = max_w.max(
                r.layout_text_with_role(text, 11., Vec2::ZERO, None, FontRole::Monospace)
                    .bounds
                    .width(),
            );
        }
        max_w = max_w.min(max_line_w);
        let w = max_w + 30.;
        let line_h = 17.;
        let h = 10. + line_h * (1 + row_texts.len()) as f32;
        // 卡片跟随光标（更稳定，避免多曲线跨度大时卡片远离视线），并自动翻面避开四边与浮层控件。
        let safe_top = if self.tick_placement == PlotTickPlacement::Axes && !self.series.is_empty()
        {
            rect.min.y + 42.
        } else {
            rect.min.y + 8.
        };
        let safe_right = if self.overlay_button_rects().is_some() {
            rect.max.x - 48.
        } else {
            rect.max.x - 8.
        };
        let safe_bottom = rect.max.y - 34.;
        let left = if p.x + 16. + w > safe_right {
            (p.x - 16. - w).max(rect.min.x + 8.)
        } else {
            p.x + 16.
        }
        .min((rect.max.x - w - 8.).max(rect.min.x + 8.));
        let top = (p.y - h - 12.)
            .min((safe_bottom - h).max(safe_top))
            .max(safe_top);
        let area = Rect::from_min_max(Vec2::new(left, top), Vec2::new(left + w, top + h));
        r.draw_rounded_rect_aa(
            area,
            8.,
            Some(self.style.background.with_alpha(242)),
            Some(StrokeStyle::new(self.style.grid, 1.)),
        );
        r.push_clip(area);
        if probe_rows.is_empty() {
            r.draw_circle(
                Vec2::new(area.min.x + 10., area.min.y + h / 2.),
                3.,
                Some(self.accent),
                None,
            );
            draw_mono_unwrapped(
                r,
                area.min + Vec2::new(18., 5.),
                &header,
                self.style.text,
                11.,
            );
        } else {
            draw_mono_unwrapped(
                r,
                area.min + Vec2::new(10., 5.),
                &header,
                self.style.text.with_alpha(190),
                11.,
            );
            for (idx, (color, text)) in row_texts.iter().enumerate() {
                let ry = area.min.y + 5. + (idx + 1) as f32 * line_h;
                r.draw_circle(
                    Vec2::new(area.min.x + 12., ry + 6.5),
                    3.,
                    Some(*color),
                    None,
                );
                draw_mono_unwrapped(
                    r,
                    Vec2::new(area.min.x + 20., ry),
                    text,
                    self.style.text,
                    11.,
                );
            }
        }
        r.pop_clip();
    }

    fn paint_tick_labels(&self, r: &mut Renderer, rect: Rect, xs: &[f64], ys: &[f64]) {
        let on_axes = self.tick_placement == PlotTickPlacement::Axes;
        let axis = self
            .world_to_screen(PlotPoint::new(
                0f64.clamp(self.view.x[0], self.view.x[1]),
                0f64.clamp(self.view.y[0], self.view.y[1]),
            ))
            .unwrap_or(Vec2::new(rect.min.x, rect.max.y));
        let tick_y = if on_axes {
            axis.y.clamp(rect.min.y + 38., rect.max.y - 30.)
        } else {
            rect.max.y
        };
        let tick_x = if on_axes {
            axis.x.clamp(rect.min.x + 4., rect.max.x - 46.)
        } else {
            rect.min.x
        };
        let label_color = self.style.text.with_alpha(145);
        let tick_color = self.style.axis.with_alpha(130);
        for x in xs {
            let Some(p) = self.world_to_screen(PlotPoint::new(*x, self.view.y[0])) else {
                continue;
            };
            let px = p.x.floor() + 0.5;
            r.draw_polyline_aa(
                &[Vec2::new(px, tick_y - 2.5), Vec2::new(px, tick_y + 2.5)],
                StrokeStyle::new(tick_color, 1.),
            );
            let label = number(*x);
            let width = label.chars().count() as f32 * 6.3;
            let anchor = if on_axes && *x == 0. && self.view.x[0] <= 0. && self.view.x[1] >= 0. {
                px - width - 7.
            } else {
                px - width * 0.5
            };
            let left = anchor.clamp(
                self.bounds.min.x + 6.,
                (self.bounds.max.x - width - 6.).max(self.bounds.min.x + 6.),
            );
            let y = if on_axes && tick_y + 20. > rect.max.y - 24. {
                tick_y - 17.
            } else {
                tick_y + 7.
            };
            draw_mono(r, Vec2::new(left, y), &label, label_color, 11.);
        }
        for y in ys {
            // One origin label is enough when both axes cross inside the plot.
            if on_axes
                && *y == 0.
                && self.view.x[0] <= 0.
                && self.view.x[1] >= 0.
                && self.view.y[0] <= 0.
                && self.view.y[1] >= 0.
            {
                continue;
            }
            let Some(p) = self.world_to_screen(PlotPoint::new(self.view.x[0], *y)) else {
                continue;
            };
            let py = p.y.floor() + 0.5;
            if on_axes && (py < rect.min.y + 38. || py > rect.max.y - 30.) {
                continue;
            }
            r.draw_polyline_aa(
                &[Vec2::new(tick_x - 2.5, py), Vec2::new(tick_x + 2.5, py)],
                StrokeStyle::new(tick_color, 1.),
            );
            let label = number(*y);
            let width = label.chars().count() as f32 * 6.3;
            let left = if on_axes {
                if tick_x - width - 8. < rect.min.x + 4. {
                    tick_x + 7.
                } else {
                    tick_x - width - 7.
                }
            } else {
                (rect.min.x - width - 8.).max(self.bounds.min.x + 4.)
            };
            draw_mono(r, Vec2::new(left, py - 6.5), &label, label_color, 11.);
        }
    }
}

