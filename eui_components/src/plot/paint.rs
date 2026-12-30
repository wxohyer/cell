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
                Some((chip.width() - 46.).max(24.).min(240.)),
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
                if let [point] = segment.as_slice() {
                    if point.x >= self.view.x[0]
                        && point.x <= self.view.x[1]
                        && point.y >= self.view.y[0]
                        && point.y <= self.view.y[1]
                        && let Some(p) = self.world_to_screen(*point)
                    {
                        paint_key_point(r, p, 4.6, color);
                    }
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
            if let Some(y) = morph::eval_monotonic_y(&curve.segments, cursor_world.x) {
                if y >= self.view.y[0] && y <= self.view.y[1] {
                    let world = PlotPoint::new(cursor_world.x, y);
                    if let Some(screen) = self.world_to_screen(world) {
                        paint_key_point(r, screen, 4.6, s.color);
                        probe_rows.push((s.color, s.label.clone(), world, screen));
                        continue;
                    }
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

fn draw_mono(r: &mut Renderer, origin: Vec2, text: &str, color: Color32, size: f32) {
    let layout = r.layout_text_with_role(text, size, origin, Some(200.), FontRole::Monospace);
    let _ = r.draw_text_layout(&layout, color);
}

fn draw_mono_unwrapped(r: &mut Renderer, origin: Vec2, text: &str, color: Color32, size: f32) {
    let layout = r.layout_text_with_role(text, size, origin, None, FontRole::Monospace);
    let _ = r.draw_text_layout(&layout, color);
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

fn draw_grid_line(r: &mut Renderer, rect: Rect, pos: f32, vertical: bool, color: Color32) {
    let aligned = pos.floor() + 0.5;
    let (a, b) = if vertical {
        (
            Vec2::new(aligned, rect.min.y),
            Vec2::new(aligned, rect.max.y),
        )
    } else {
        (
            Vec2::new(rect.min.x, aligned),
            Vec2::new(rect.max.x, aligned),
        )
    };
    r.draw_polyline(&[a, b], StrokeStyle::new(color, 1.), false);
}

/// 判断画布背景是否为深色主题（用于启用曲线微光层）。
fn is_dark_surface(c: Color32) -> bool {
    let luma = 0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32;
    luma < 128.0
}

/// 纯白实心关键点 + 曲线色描边（对齐 Muse 原型：r 4.6px 白心，2.4px 描边）。
fn paint_key_point(r: &mut Renderer, p: Vec2, radius: f32, color: Color32) {
    r.draw_circle(
        p,
        radius,
        Some(Color32::from_rgb(255, 255, 255)),
        Some(StrokeStyle::new(color, 2.4)),
    );
}

fn paint_capsule(r: &mut Renderer, area: Rect, background: Color32, border: Color32) {
    r.draw_rounded_rect_aa(
        area,
        area.height() / 2.,
        Some(background.with_alpha(240)),
        Some(StrokeStyle::new(border, 1.)),
    );
}

fn dashed_line(r: &mut Renderer, a: Vec2, b: Vec2, color: Color32) {
    let delta = b - a;
    let len = delta.length();
    if len <= 0. {
        return;
    }
    let dir = delta / len;
    let mut t = 0.;
    while t < len {
        let end = (t + 5.).min(len);
        r.draw_polyline(
            &[a + dir * t, a + dir * end],
            StrokeStyle::new(color, 1.),
            false,
        );
        t += 9.;
    }
}

fn should_emit_area_fill(
    is_primary: bool,
    line_style: PlotLineStyle,
    segments: &[Vec<PlotPoint>],
) -> bool {
    is_primary
        && matches!(line_style, PlotLineStyle::Solid)
        && !segments.is_empty()
        && segments
            .iter()
            .all(|seg| seg.len() < 2 || morph::is_monotonic_x(seg))
}

/// 将 x 单调主曲线的所有有效有限点（包括 FunctionSampler 视口外停止加密的稀疏点）
/// 合并为连续填充段：仅在异侧渐近线跳变或视口内部的大定义域缺口处断开。
/// 曲线探出视口上/下边界的区间沿边界贴合填充（面积 = 曲线与基线之间的真实区域），
/// 避免曲线出视口时在交点处留下垂直断崖；仅当数据覆盖终止于视口内部（异步采样过期边界）
/// 且该端点位于视口外时，才丢弃该端未被数据支撑的越界延伸，杜绝快速平移时的矩形色块。
fn unified_area_fill_runs(
    segments: &[Vec<PlotPoint>],
    rect: Rect,
    view: PlotView,
) -> Vec<Vec<Vec2>> {
    let mut pts: Vec<PlotPoint> = segments
        .iter()
        .flatten()
        .copied()
        .filter(|p| p.x.is_finite() && p.y.is_finite())
        .collect();
    if pts.len() < 2 {
        return Vec::new();
    }
    pts.sort_by(|a, b| a.x.total_cmp(&b.x));
    pts.dedup_by(|b, a| (b.x - a.x).abs() <= f64::EPSILON);
    if pts.len() < 2 {
        return Vec::new();
    }
    let x_span = (view.x[1] - view.x[0]).abs();
    let max_gap = (x_span * 0.15).max(1e-3);
    let mut runs = Vec::new();
    let mut chunk: Vec<PlotPoint> = vec![pts[0]];
    for &p in &pts[1..] {
        let prev = *chunk.last().unwrap();
        let opposite_sides =
            (prev.y <= view.y[0] && p.y >= view.y[1]) || (prev.y >= view.y[1] && p.y <= view.y[0]);
        let same_side_outside =
            (prev.y < view.y[0] && p.y < view.y[0]) || (prev.y > view.y[1] && p.y > view.y[1]);
        // 同侧越界的稀疏点是采样器判定“不会回到视口”而停止加密的结果，可安全桥接。
        let big_interior_gap = !same_side_outside && (p.x - prev.x) > max_gap;
        if opposite_sides || big_interior_gap {
            runs.extend(area_fill_runs(&chunk, rect, view));
            chunk.clear();
        }
        chunk.push(p);
    }
    runs.extend(area_fill_runs(&chunk, rect, view));
    runs
}

/// 面积填充专用投影：x 方向裁剪到视口，y 越界部分在上/下边精确插入交点并沿边界贴合。
fn area_fill_runs(segment: &[PlotPoint], rect: Rect, view: PlotView) -> Vec<Vec<Vec2>> {
    #[derive(Clone, Copy)]
    struct Vertex {
        p: PlotPoint,
        inside: bool,
    }
    let x_span = view.x[1] - view.x[0];
    let y_span = view.y[1] - view.y[0];
    if x_span <= 0. || y_span <= 0. || segment.len() < 2 {
        return Vec::new();
    }
    let in_y = |y: f64| y >= view.y[0] && y <= view.y[1];
    let project = |p: PlotPoint| {
        let sx = rect.min.x + ((p.x - view.x[0]) / x_span) as f32 * rect.width();
        let sy = rect.max.y
            - ((p.y.clamp(view.y[0], view.y[1]) - view.y[0]) / y_span) as f32 * rect.height();
        Vec2::new(sx, sy.clamp(rect.min.y, rect.max.y))
    };
    let eps_x = x_span.abs() * 1e-9;
    let mut out: Vec<Vec<Vec2>> = Vec::new();
    let mut chain: Vec<Vertex> = Vec::new();
    let flush = |chain: &mut Vec<Vertex>, out: &mut Vec<Vec<Vec2>>| {
        let mut v = std::mem::take(chain);
        if v.len() < 2 {
            return;
        }
        // 数据覆盖未到达视口左/右边缘 => 该端是异步采样的陈旧边界；其越界延伸没有数据支撑。
        let start_supported = v[0].p.x <= view.x[0] + eps_x;
        let end_supported = v[v.len() - 1].p.x >= view.x[1] - eps_x;
        if !start_supported {
            let first_inside = v.iter().position(|q| q.inside);
            match first_inside {
                Some(i) => {
                    v.drain(..i);
                }
                None => return,
            }
        }
        if !end_supported {
            let last_inside = v.iter().rposition(|q| q.inside);
            match last_inside {
                Some(i) => v.truncate(i + 1),
                None => return,
            }
        }
        if v.len() < 2 {
            return;
        }
        let mut run: Vec<Vec2> = Vec::with_capacity(v.len());
        for q in v {
            let s = project(q.p);
            if run
                .last()
                .is_none_or(|l: &Vec2| (*l - s).length_squared() > 1e-4)
            {
                run.push(s);
            }
        }
        if run.len() >= 2 {
            out.push(run);
        }
    };
    for pair in segment.windows(2) {
        let (mut a, mut b) = (pair[0], pair[1]);
        // x 方向裁剪到视口。
        if (a.x < view.x[0] && b.x < view.x[0]) || (a.x > view.x[1] && b.x > view.x[1]) {
            flush(&mut chain, &mut out);
            continue;
        }
        let dx = b.x - a.x;
        if dx.abs() <= f64::EPSILON {
            continue;
        }
        let (a0, b0) = (a, b);
        let at0 = |t: f64| PlotPoint::new(a0.x + dx * t, a0.y + (b0.y - a0.y) * t);
        if a.x < view.x[0] {
            a = at0((view.x[0] - a0.x) / dx);
            a.x = view.x[0];
        } else if a.x > view.x[1] {
            a = at0((view.x[1] - a0.x) / dx);
            a.x = view.x[1];
        }
        if b.x < view.x[0] {
            b = at0((view.x[0] - a0.x) / dx);
            b.x = view.x[0];
        } else if b.x > view.x[1] {
            b = at0((view.x[1] - a0.x) / dx);
            b.x = view.x[1];
        }
        // 与上一条边不连续（x 被裁掉了一段）则另起一段。
        if let Some(last) = chain.last() {
            if (last.p.x - a.x).abs() > eps_x.max(1e-12) || (last.p.y - a.y).abs() > 1e-9 {
                flush(&mut chain, &mut out);
            }
        }
        if chain.is_empty() {
            chain.push(Vertex {
                p: a,
                inside: in_y(a.y),
            });
        }
        // 在 y 越过视口上下边时插入精确交点。
        let dy = b.y - a.y;
        let mut ts: Vec<f64> = Vec::with_capacity(2);
        if dy.abs() > f64::EPSILON {
            for edge in [view.y[0], view.y[1]] {
                let t = (edge - a.y) / dy;
                if t > 1e-9 && t < 1.0 - 1e-9 {
                    ts.push(t);
                }
            }
            ts.sort_by(|u, v| u.total_cmp(v));
        }
        for t in ts {
            let c = PlotPoint::new(a.x + (b.x - a.x) * t, a.y + dy * t);
            chain.push(Vertex { p: c, inside: true });
        }
        chain.push(Vertex {
            p: b,
            inside: in_y(b.y),
        });
    }
    flush(&mut chain, &mut out);
    out
}

/// 把一段采样曲线裁剪投影成连续屏幕折线段（断点处分开）。
fn screen_runs(segment: &[PlotPoint], rect: Rect, view: PlotView) -> Vec<Vec<Vec2>> {
    let mut runs = Vec::new();
    let mut screen: Vec<Vec2> = Vec::new();
    for pair in segment.windows(2) {
        if let Some([a, b]) = clip_plot_line(pair[0], pair[1], view.x, view.y) {
            let project = |p: PlotPoint| {
                Vec2::new(
                    rect.min.x + p.x as f32 * rect.width(),
                    rect.max.y - p.y as f32 * rect.height(),
                )
            };
            let a = project(a);
            let b = project(b);
            if (b - a).length_squared() <= f32::EPSILON {
                continue;
            }
            if screen
                .last()
                .is_some_and(|p: &Vec2| (*p - a).length_squared() > 0.0001)
            {
                runs.push(std::mem::take(&mut screen));
            }
            if screen.is_empty() {
                screen.push(a);
            }
            screen.push(b);
        } else if !screen.is_empty() {
            runs.push(std::mem::take(&mut screen));
        }
    }
    if screen.len() >= 2 {
        runs.push(screen);
    }
    runs
}

/// 按曲线线型描边：实线复用圆头批量 API；虚线/点线沿屏幕折线弧长采样。
fn stroke_styled(
    r: &mut Renderer,
    run: &[Vec2],
    color: Color32,
    width: f32,
    style: PlotLineStyle,
) {
    if run.len() < 2 {
        return;
    }
    match style {
        PlotLineStyle::Solid => stroke_round(r, run, color, width),
        PlotLineStyle::Dashed => {
            let dash = (width * 4.0).max(8.0);
            let gap = (width * 2.5).max(5.0);
            let period = dash + gap;
            let mut dist = 0.0f32;
            let mut current: Vec<Vec2> = Vec::new();
            for pair in run.windows(2) {
                let a = pair[0];
                let b = pair[1];
                let seg_len = (b - a).length();
                if seg_len <= 1e-4 {
                    continue;
                }
                let dir = (b - a) / seg_len;
                let mut t = 0.0f32;
                while t < seg_len {
                    let phase = dist % period;
                    if phase < dash {
                        let remain_dash = dash - phase;
                        let step = remain_dash.min(seg_len - t);
                        let p0 = a + dir * t;
                        let p1 = a + dir * (t + step);
                        if current.is_empty() {
                            current.push(p0);
                        }
                        current.push(p1);
                        t += step;
                        dist += step;
                        if (dist % period) >= dash - 1e-4 || (dist % period) < 1e-4 {
                            if current.len() >= 2 {
                                stroke_round(r, &current, color, width);
                            }
                            current.clear();
                        }
                    } else {
                        let remain_gap = period - phase;
                        let step = remain_gap.min(seg_len - t);
                        t += step;
                        dist += step;
                    }
                }
            }
            if current.len() >= 2 {
                stroke_round(r, &current, color, width);
            }
        }
        PlotLineStyle::Dotted => {
            let step = (width * 2.4).max(5.0);
            let radius = (width * 0.55).max(1.2);
            let mut next_dot = 0.0f32;
            let mut dist = 0.0f32;
            for pair in run.windows(2) {
                let a = pair[0];
                let b = pair[1];
                let seg_len = (b - a).length();
                if seg_len <= 1e-4 {
                    continue;
                }
                let dir = (b - a) / seg_len;
                while next_dot <= dist + seg_len {
                    let local = (next_dot - dist).max(0.0);
                    let pt = a + dir * local;
                    r.draw_circle(pt, radius, Some(color), None);
                    next_dot += step;
                }
                dist += seg_len;
            }
        }
    }
}

/// 圆头曲线描边；逐点色 API 上限 2048 点，长折线分块并共享端点。
fn stroke_round(r: &mut Renderer, run: &[Vec2], color: Color32, width: f32) {
    if run.len() < 2 {
        return;
    }
    let colored: Vec<(Vec2, Color32)> = run.iter().map(|p| (*p, color)).collect();
    let mut start = 0;
    while start + 1 < colored.len() {
        let end = (start + 1024).min(colored.len());
        r.draw_colored_polyline_aa(&colored[start..end], width, false, true, true);
        if end == colored.len() {
            break;
        }
        start = end - 1;
    }
}

/// 曲线到 x 轴基线的真顶点色纵向渐变填充：轴边最浓（α ≈ 0.15），向外 ±300px 消散到 0.015。
/// 跨过基线（零点）时自动切分为两个不自交的三角形，消除蝴蝶结伪影。
fn paint_area_fill(r: &mut Renderer, run: &[Vec2], baseline: f32, color: Color32) {
    if run.len() < 2 {
        return;
    }
    let alpha_at = |y: f32| -> u8 {
        let t = ((y - baseline).abs() / 300.0).clamp(0.0, 1.0);
        (38.0 + (4.0 - 38.0) * t).round() as u8
    };
    let axis_color = color.with_alpha(38);
    for pair in run.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if (b.x - a.x).abs() <= f32::EPSILON {
            continue;
        }
        let da = a.y - baseline;
        let db = b.y - baseline;
        let ca = color.with_alpha(alpha_at(a.y));
        let cb = color.with_alpha(alpha_at(b.y));
        if da * db < 0.0 {
            let t = (da / (da - db)).clamp(0.0, 1.0);
            let cross = Vec2::new(a.x + (b.x - a.x) * t, baseline);
            r.draw_colored_polygon(&[
                (a, ca),
                (cross, axis_color),
                (Vec2::new(a.x, baseline), axis_color),
            ]);
            r.draw_colored_polygon(&[
                (cross, axis_color),
                (b, cb),
                (Vec2::new(b.x, baseline), axis_color),
            ]);
        } else {
            r.draw_colored_polygon(&[
                (a, ca),
                (b, cb),
                (Vec2::new(b.x, baseline), axis_color),
                (Vec2::new(a.x, baseline), axis_color),
            ]);
        }
    }
}

/// hover 吸附：横向距离最近的采样点，超过阈值不吸附。
fn snap_point(
    candidates: &[(Vec2, PlotPoint, Color32)],
    cursor: Vec2,
    max_dx: f32,
) -> Option<(Vec2, PlotPoint, Color32)> {
    candidates
        .iter()
        .filter(|(screen, _, _)| (screen.x - cursor.x).abs() <= max_dx)
        .min_by(|a, b| {
            let da = (a.0.x - cursor.x).abs() + (a.0.y - cursor.y).abs() * 0.25;
            let db = (b.0.x - cursor.x).abs() + (b.0.y - cursor.y).abs() * 0.25;
            da.total_cmp(&db)
        })
        .copied()
}

/// 1-2-5 自适应主刻度，返回刻度与步长（次网格由此派生）。
fn ticks(range: [f64; 2], pixels: f64) -> (Vec<f64>, f64) {
    let target = (range[1] - range[0]) / (pixels / 70.).clamp(1., 40.);
    let power = 10f64.powf(target.log10().floor());
    let step = [1., 2., 5., 10.]
        .into_iter()
        .map(|v| v * power)
        .find(|v| *v >= target)
        .unwrap_or(target);
    if !step.is_finite() || step <= 0. {
        return (Vec::new(), 0.);
    }
    let first = (range[0] / step).ceil() * step;
    let values = (0..64)
        .map(|i| first + i as f64 * step)
        .take_while(|v| v.is_finite() && *v <= range[1])
        .collect();
    (values, step)
}

/// 主步长五分之一的次刻度，跳过与主刻度重合的位置。
fn minor_ticks(range: [f64; 2], major_step: f64) -> Vec<f64> {
    let step = major_step / 5.;
    if !step.is_finite() || step <= 0. {
        return Vec::new();
    }
    let first = (range[0] / step).ceil() as i64;
    (0..320)
        .map(|i| first + i)
        .map(|k| k as f64 * step)
        .take_while(|v| v.is_finite() && *v <= range[1])
        .filter(|v| {
            let ratio = v / major_step;
            (ratio - ratio.round()).abs() > 1e-9
        })
        .collect()
}

fn number(n: f64) -> String {
    if n == 0. {
        "0".into()
    } else if n.abs() >= 1e5 || n.abs() < 1e-3 {
        format!("{n:.1e}")
    } else {
        format!("{n:.3}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }
}

fn point_caption(bounds: Rect, p: Vec2, text: Vec2, occupied: &[Rect]) -> Option<Rect> {
    // 胶囊内边距：左右各 9、上下各 4。
    let size = text + Vec2::new(18., 8.);
    let (w, h) = (size.x, size.y);
    for gap in [12., 12. + h] {
        for (dx, dy) in [
            (gap, -h),
            (-gap - w, -h),
            (gap, 0.),
            (-gap - w, 0.),
            (-w / 2., -gap - h),
            (-w / 2., gap),
            (gap, -h / 2.),
            (-gap - w, -h / 2.),
        ] {
            let min = p + Vec2::new(dx, dy);
            let max = min + size;
            if min.x >= bounds.min.x
                && min.y >= bounds.min.y
                && max.x <= bounds.max.x
                && max.y <= bounds.max.y
                && occupied.iter().all(|r| {
                    r.max.x <= min.x || r.min.x >= max.x || r.max.y <= min.y || r.min.y >= max.y
                })
            {
                return Some(Rect::from_min_max(min, max));
            }
        }
    }
    None
}

#[test]
fn nearby_point_captions_avoid_handles_and_stay_in_plot() {
    let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::new(160., 120.));
    let points = [
        Vec2::new(82., 60.),
        Vec2::new(99., 62.),
        Vec2::new(159., 119.),
    ];
    let mut taken: Vec<_> = points
        .iter()
        .map(|p| Rect::from_center_size(*p, Vec2::new(19., 19.)))
        .collect();
    for p in points {
        let area = point_caption(bounds, p, Vec2::new(38., 15.), &taken).unwrap();
        assert!(area.min.x >= 0. && area.min.y >= 0. && area.max.x <= 160. && area.max.y <= 120.);
        assert!(taken.iter().all(|r| r.max.x <= area.min.x
            || r.min.x >= area.max.x
            || r.max.y <= area.min.y
            || r.min.y >= area.max.y));
        taken.push(area);
    }
}

#[test]
fn minor_ticks_skip_major_positions() {
    let minor = minor_ticks([-5., 5.], 2.);
    assert!(
        minor
            .iter()
            .all(|v| (v / 2. - (v / 2.).round()).abs() > 1e-9)
    );
    assert!(minor.contains(&-4.4) || minor.iter().any(|v| (v + 4.4).abs() < 1e-9));
    assert!(minor_ticks([0., 1.], 0.).is_empty());
}

#[test]
fn area_fill_only_for_monotonic_function_curves() {
    let f = [
        PlotPoint::new(-1., 1.),
        PlotPoint::new(0., 0.),
        PlotPoint::new(1., 1.),
    ];
    assert!(morph::is_monotonic_x(&f));
    let circle = [
        PlotPoint::new(1., 0.),
        PlotPoint::new(0., 1.),
        PlotPoint::new(-1., 0.),
    ];
    assert!(!morph::is_monotonic_x(&circle));
    assert!(should_emit_area_fill(true, PlotLineStyle::Solid, &[f.to_vec()]));
    assert!(!should_emit_area_fill(true, PlotLineStyle::Dashed, &[f.to_vec()]));
    assert!(!should_emit_area_fill(true, PlotLineStyle::Dotted, &[f.to_vec()]));
    assert!(!should_emit_area_fill(false, PlotLineStyle::Solid, &[f.to_vec()]));
}

#[test]
fn hover_snap_picks_nearest_sample_within_threshold() {
    let color = Color32::from_rgb(1, 2, 3);
    let candidates = [
        (Vec2::new(100., 50.), PlotPoint::new(0., 1.), color),
        (Vec2::new(140., 80.), PlotPoint::new(1., 2.), color),
    ];
    let snapped = snap_point(&candidates, Vec2::new(136., 60.), 28.).unwrap();
    assert_eq!(snapped.1, PlotPoint::new(1., 2.));
    assert!(snap_point(&candidates, Vec2::new(300., 60.), 28.).is_none());
}

#[test]
fn plot_supports_twelve_series_and_wraps_legend_rows() {
    let mut plot = Plot::new();
    plot.layout(Vec2::ZERO, Vec2::new(420., 360.));
    let base_top = plot.plot_rect().min.y;
    for i in 0..12 {
        plot.set_points(
            &format!("s{i}"),
            &format!("Curve Series {i}"),
            Color32::from_rgb(80 + i as u8 * 10, 140, 220),
            vec![vec![PlotPoint::new(-1., 0.), PlotPoint::new(1., 1.)]],
        )
        .expect("up to 12 series accepted");
    }
    assert!(
        plot.set_points("s12", "Overflow", Color32::from_rgb(255, 0, 0), vec![],)
            .is_err()
    );
    assert!(plot.legend_row_count() >= 2);
    assert!(plot.plot_rect().min.y > base_top);
}

#[test]
fn view_spring_converges_and_preserves_velocity_on_retarget() {
    let mut plot = Plot::new();
    plot.layout(Vec2::ZERO, Vec2::new(400., 300.));
    let target = PlotView::new([-4., 4.], [-3., 3.]).unwrap();
    plot.animate_to_view(target, 16.0).unwrap();
    assert!(plot.is_view_animating());
    for _ in 0..15 {
        assert!(plot.step_view_spring(1.0 / 60.0));
    }
    let mid = plot.view();
    assert!(mid.x[0] > -10. && mid.x[0] < -4.);
    plot.animate_reset_view().unwrap();
    for _ in 0..180 {
        if !plot.step_view_spring(1.0 / 60.0) {
            break;
        }
    }
    assert!(!plot.is_view_animating());
    assert!((plot.view().x[0] - (-10.)).abs() < 1e-2);
    assert!((plot.view().y[1] - 6.).abs() < 1e-2);
}

#[test]
fn view_spring_wheel_zoom_remains_stable_at_large_dt() {
    let mut plot = Plot::new();
    plot.layout(Vec2::ZERO, Vec2::new(400., 300.));
    let center = Vec2::new(200., 150.);

    // Simulate wheel delta_y = -240 (zoom in) with omega = 18.0 and dt = 0.05 (24 settle frames).
    let factor_in = (240.0_f64 * 0.002).clamp(-2., 2.).exp();
    plot.animate_zoom_at(factor_in, center, 18.0).unwrap();
    for _ in 0..24 {
        plot.step_view_spring(0.05);
    }
    let v_in = plot.view();
    let span_x_in = v_in.x[1] - v_in.x[0];
    let span_y_in = v_in.y[1] - v_in.y[0];
    assert!(span_x_in.is_finite() && span_x_in > 5.0 && span_x_in < 20.0, "span_x_in={span_x_in}");
    assert!(span_y_in.is_finite() && span_y_in > 3.0 && span_y_in < 12.0, "span_y_in={span_y_in}");

    // Simulate wheel delta_y = +100 (zoom out) with omega = 18.0 and dt = 0.05 (24 settle frames).
    let factor_out = (-100.0_f64 * 0.002).clamp(-2., 2.).exp();
    plot.animate_zoom_at(factor_out, center, 18.0).unwrap();
    for _ in 0..24 {
        plot.step_view_spring(0.05);
    }
    let v_out = plot.view();
    let span_x_out = v_out.x[1] - v_out.x[0];
    assert!(span_x_out > span_x_in && span_x_out < 30.0, "span_x_out={span_x_out}");

    // Repeated extreme zooms must stay clamped within [1e-6, 1e6].
    for _ in 0..40 {
        plot.zoom_at(100.0, center).unwrap();
    }
    assert!(plot.view().x[1] - plot.view().x[0] >= 1e-6 - 1e-12);
    for _ in 0..40 {
        plot.zoom_at(0.01, center).unwrap();
    }
    assert!(plot.view().x[1] - plot.view().x[0] <= 1e6 + 1e-6);
}

#[test]
fn area_fill_does_not_fill_out_of_view_y_clamped_rectangles() {
    let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 500.));
    let view = PlotView::new([-125.0, 65.0], [-15.0, 85.0]).unwrap();
    // Simulate a stale async sample spanning [-40, 65] while y = x^2 + 2 leaves y_max=85 at |x| ~ 9.11.
    let seg: Vec<PlotPoint> = (-400..=650)
        .map(|i| {
            let x = i as f64 * 0.1;
            PlotPoint::new(x, x * x + 2.0)
        })
        .collect();
    let runs = unified_area_fill_runs(&[seg], rect, view);
    assert!(!runs.is_empty(), "visible arc should still emit area fill");
    let to_world_x = |sx: f32| {
        view.x[0] + (sx - rect.min.x) as f64 / rect.width() as f64 * (view.x[1] - view.x[0])
    };
    // 左侧陈旧数据边界 x=-40 位于视口内部且在视口外：其越界延伸没有数据支撑，不得铺成矩形。
    for run in &runs {
        for pt in run {
            let wx = to_world_x(pt.x);
            assert!(
                wx >= -9.5,
                "area fill leaked into unsupported stale-boundary rectangle at world x={wx:.2}"
            );
        }
    }
    // 右侧数据覆盖到视口右边缘：越出上边的曲线下方区域应沿上边贴合填满，不留断崖。
    let max_x = runs
        .iter()
        .flatten()
        .map(|p| p.x)
        .fold(f32::MIN, f32::max);
    assert!(
        (max_x - rect.max.x).abs() < 1.0,
        "supported out-of-view extension must reach the right view edge, got {max_x}"
    );
}

#[test]
fn area_fill_continues_along_view_edges_where_curve_leaves_top_and_bottom() {
    // 回归：f(x)=0.5(x+1)(x-3)，曲线在 x<-4.1 出视口顶部、0<x<2 出视口底部、x>6 出顶部，
    // 填充不得在这些交点处留下垂直断崖，整个视口宽度都应被连续覆盖。
    let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 500.));
    let view = PlotView::new([-5.77, 8.343], [-1.466, 10.63]).unwrap();
    let mut seg: Vec<PlotPoint> = Vec::new();
    let mut x = -8.0_f64;
    while x <= 10.0 {
        // 模拟采样器：视口内密采样，越界区间稀疏。
        let y = 0.5 * (x + 1.0) * (x - 3.0);
        seg.push(PlotPoint::new(x, y));
        x += if y >= view.y[0] && y <= view.y[1] { 0.05 } else { 0.9 };
    }
    let runs = unified_area_fill_runs(&[seg], rect, view);
    let mut intervals: Vec<(f32, f32)> = runs
        .iter()
        .filter_map(|r| Some((r.first()?.x, r.last()?.x)))
        .collect();
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut covered = rect.min.x;
    for (x0, x1) in intervals {
        assert!(
            x0 <= covered + 1.5,
            "vertical cliff: fill gap in screen x [{covered:.1}, {x0:.1}]"
        );
        covered = covered.max(x1);
    }
    assert!(
        covered >= rect.max.x - 1.5,
        "fill must reach the right view edge, covered up to {covered:.1}"
    );
}

#[test]
fn steep_parabola_has_no_vertical_area_fill_gaps_near_top_edge() {
    let mut plot = Plot::new();
    plot.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(840., 700.)));
    let mut failures = 0usize;
    for ymax in [11.5_f64, 12.0, 12.5, 13.0, 13.5, 14.0, 15.0] {
        plot.set_view(PlotView::new([-13.0, 11.0], [-5.0, ymax]).unwrap())
            .unwrap();
        let mut a = 1.5_f64;
        while a <= 3.5 {
            let aa = a;
            plot.set_function("f", "f(x)", Color32::white(), move |x| {
                Sample::valid(aa * x * x - 0.35 * x - 1.5)
            })
            .unwrap();
            plot.advance_sampling();
            let segs = &plot.series[0].render_curve.segments;
            let rect = plot.plot_rect();
            let view = plot.view();
            let to_screen_x = |wx: f64| {
                rect.min.x + ((wx - view.x[0]) / (view.x[1] - view.x[0])) as f32 * rect.width()
            };
            // Verify visible portion (y <= ymax) is filled continuously without gaps.
            let disc = (0.35_f64 * 0.35 + 4.0 * aa * (1.5 + ymax)).sqrt();
            let vis_left = to_screen_x((0.35 - disc) / (2.0 * aa)).max(rect.min.x);
            let vis_right = to_screen_x((0.35 + disc) / (2.0 * aa)).min(rect.max.x);
            let mut intervals: Vec<(f32, f32)> = unified_area_fill_runs(segs, rect, view)
                .into_iter()
                .filter_map(|run| Some((run.first()?.x, run.last()?.x)))
                .collect();
            intervals.sort_by(|x, y| x.0.total_cmp(&y.0));
            let mut cur_max = vis_left;
            for (x0, x1) in intervals {
                if x0 > cur_max + 1.5 {
                    eprintln!("GAP at ymax={ymax:.1} a={aa:.2}: screen_x [{cur_max:.1}, {x0:.1}]");
                    failures += 1;
                }
                cur_max = cur_max.max(x1);
            }
            if cur_max + 1.5 < vis_right {
                eprintln!("TAIL GAP at ymax={ymax:.1} a={aa:.2}: screen_x [{cur_max:.1}, {vis_right:.1}]");
                failures += 1;
            }
            a += 0.05;
        }
    }
    assert_eq!(failures, 0, "found {failures} unfilled vertical gaps");
}

#[test]
fn reciprocal_asymptote_still_breaks_unified_area_fill() {
    let mut plot = Plot::new();
    plot.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(840., 700.)));
    plot.set_view(PlotView::new([-6.0, 8.0], [-5.0, 5.0]).unwrap())
        .unwrap();
    plot.set_function("h", "h(x)", Color32::white(), |x| {
        if (x - 1.0).abs() < 1e-6 {
            Sample::gap()
        } else {
            Sample::from_finite(1.0 / (x - 1.0))
        }
    })
    .unwrap();
    plot.advance_sampling();
    let runs = unified_area_fill_runs(
        &plot.series[0].render_curve.segments,
        plot.plot_rect(),
        plot.view(),
    );
    assert!(
        runs.len() >= 2,
        "asymptote at x=1 must split fill runs, got {}",
        runs.len()
    );
}

#[test]
fn rapid_function_replacement_keeps_display_curve_smooth_and_monotone() {
    let mut plot = Plot::new();
    plot.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(840., 700.)));
    plot.set_view(PlotView::new([-8.574, 7.822], [-7.42, 6.634]).unwrap())
        .unwrap();
    // Simulate rapid dragging of slider `a` from 0.5 up to 2.1 in step=0.05 increments
    let mut a = 0.5_f64;
    let mut max_spikes = 0usize;
    while a <= 2.101 {
        let aa = a;
        plot.set_function("f", "f(x)", Color32::white(), move |x| {
            Sample::valid(aa * x * x - 2.7 * x - 5.0)
        })
        .unwrap();
        plot.advance_sampling();
        let _ = plot.series[0].morph.as_mut().map(|m| m.step(1. / 60.));
        let y_span = plot.view().y[1] - plot.view().y[0];
        let display = plot.series[0].display_curve(y_span);
        let mut spikes = 0usize;
        // Only check strictly to the right of the parabola's vertex x_v = 2.7 / (2*a),
        // AND check for any alternating sawtooth reversal anywhere in the curve.
        let vertex_x = 2.7 / (2.0 * aa);
        for seg in &display.segments {
            for w in seg.windows(2) {
                if w[0].x > vertex_x + 0.1
                    && w[1].x <= 3.5
                    && w[0].y.abs() <= 8.0
                    && w[1].y.abs() <= 8.0
                    && w[1].y < w[0].y - 0.01
                {
                    eprintln!("BACKWARD DY at a={aa:.2}: {:?} -> {:?}", w[0], w[1]);
                    spikes += 1;
                }
            }
            for w in seg.windows(3) {
                if w[0].x >= -2.0 && w[2].x <= 4.0 && w[1].y.abs() <= 8.0 {
                    let d0 = w[1].y - w[0].y;
                    let d1 = w[2].y - w[1].y;
                    // A parabola can only change slope sign ONCE (at its vertex),
                    // so two sharp opposing slopes (> 0.05) prove a sawtooth artifact.
                    if d0 * d1 < 0.0 && d0.abs() > 0.05 && d1.abs() > 0.05 {
                        eprintln!(
                            "SAWTOOTH at a={aa:.2}: {:?} -> {:?} -> {:?}",
                            w[0], w[1], w[2]
                        );
                        spikes += 1;
                    }
                }
            }
        }
        max_spikes = max_spikes.max(spikes);
        a += 0.1;
    }
    assert_eq!(max_spikes, 0, "found up to {max_spikes} sawtooth drops!");
}

#[test]
fn overlay_buttons_hidden_on_tiny_canvas_and_available_on_normal_canvas() {
    let mut plot = Plot::new();
    plot.layout(Vec2::ZERO, Vec2::new(120., 90.));
    assert!(plot.overlay_button_rects().is_none());
    plot.layout(Vec2::ZERO, Vec2::new(480., 320.));
    let btns = plot
        .overlay_button_rects()
        .expect("overlay buttons visible");
    assert_eq!(btns.len(), 3);
    assert!(btns[0].max.y < btns[1].min.y && btns[1].max.y < btns[2].min.y);
}

#[test]
fn external_sampled_curve_pan_does_not_trigger_curve_morph_or_drop_overscanned_fill() {
    let mut plot = Plot::controlled();
    plot.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 500.)));
    let initial_view = PlotView::new([-16.0, 16.0], [-34.0, 2.0]).unwrap();
    plot.set_view(initial_view).unwrap();
    // 模拟带左右 50% 过采样的外部 Blueprint 抛物线 y = -0.5x^2 - 2x - 3（在 x≈6.4 处离开下边界）。
    let make_curve = |x0: f64, x1: f64| {
        let steps = 200;
        let pts: Vec<PlotPoint> = (0..=steps)
            .map(|i| {
                let x = x0 + (x1 - x0) * (i as f64 / steps as f64);
                PlotPoint::new(x, -0.5 * x * x - 2.0 * x - 3.0)
            })
            .collect();
        Arc::new(SampledCurve {
            segments: vec![pts],
            ..Default::default()
        })
    };
    plot.set_sampled_curve("f", "f(x)", Color32::white(), make_curve(-32.0, 32.0))
        .unwrap();
    assert!(!plot.is_curve_animating());

    // 向右平移视口 4 个单位（仍在过采样范围内）：面积填充在重采完成前必须保持全宽覆盖无断崖。
    let panned_view = PlotView::new([-12.0, 20.0], [-34.0, 2.0]).unwrap();
    plot.set_view(panned_view).unwrap();
    let runs_before = unified_area_fill_runs(
        &plot.series[0].display_curve(36.0).segments,
        plot.plot_rect(),
        plot.view(),
    );
    let max_x = runs_before
        .iter()
        .flatten()
        .map(|p| p.x)
        .fold(f32::MIN, f32::max);
    assert!(
        (max_x - plot.plot_rect().max.x).abs() < 1.5,
        "overscanned fill must stay flush with right edge during pan, got {max_x}"
    );

    // 外部重采新快照到达后，因视口修订号已变化，不应触发 CurveMorph 弹簧动画。
    plot.set_sampled_curve("f", "f(x)", Color32::white(), make_curve(-28.0, 36.0))
        .unwrap();
    assert!(
        !plot.is_curve_animating(),
        "view pan resample must not trigger CurveMorph back to stale curve"
    );
}
