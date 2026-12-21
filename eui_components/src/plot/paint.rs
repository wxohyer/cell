use super::*;
use eui::FontRole;

// 绘制层设计语言（对齐 Desmos 式原型）：
// 网格极淡退后、无黑框、坐标轴只深一档；曲线 2.5px 圆头带同色渐变填充；
// 关键点白心圆点 + 胶囊标签；hover 十字参考线吸附曲线并显示坐标胶囊；
// 刻度等宽小灰字。颜色全部由 PlotStyle / 主题令牌派生，不硬编码色板。

impl Plot {
    pub(super) fn paint(&self, r: &mut Renderer) {
        // 无边框盒子：圆角底面即可，网格自己交代范围。
        r.draw_rounded_rect_aa(
            self.bounds,
            self.corner_radius,
            Some(self.style.background),
            None,
        );
        let rect = self.plot_rect();
        if rect.width() <= 1. || rect.height() <= 1. {
            return;
        }
        r.push_clip(self.bounds);
        self.paint_legend(r);
        let (xs, x_step) = ticks(self.view.x, rect.width() as f64);
        let (ys, y_step) = ticks(self.view.y, rect.height() as f64);
        r.push_clip(rect);
        self.paint_grid(r, rect, &xs, x_step, true);
        self.paint_grid(r, rect, &ys, y_step, false);
        self.paint_axes(r, rect);
        self.paint_curves(r, rect);
        self.paint_annotations(r, rect);
        self.paint_hover(r, rect);
        r.pop_clip();
        self.paint_tick_labels(r, rect, &xs, &ys);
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

    /// 图例做成胶囊 chip：色段与曲线同色同宽，图例即控件语言的一部分，超出宽度自动换行（最多 4 行）。
    fn paint_legend(&self, r: &mut Renderer) {
        const MAX_LEGEND_ROWS: usize = 4;
        const ROW_STEP: f32 = 26.;
        let left_margin = self.bounds.min.x + 12.;
        let max_x = self.bounds.max.x - 8.;
        let mut legend = left_margin;
        let mut row = 0usize;
        for s in self.series.iter().filter(|s| s.visible) {
            let badge = match &s.status {
                PlotStatus::Ready => "",
                PlotStatus::AwaitingRuntime => " · 运行时绘制",
                PlotStatus::Sampling if s.curve.segments.is_empty() => " · 更新中",
                PlotStatus::Sampling => " · 更新中（上次结果）",
                PlotStatus::Limited => " · 采样受限",
                PlotStatus::Error(_) => " · 错误",
            };
            let label = format!("{}{badge}", s.label);
            let text_w = r
                .layout_text(&label, 12., Vec2::ZERO, Some(240.))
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
            let top = self.bounds.min.y + 8. + row as f32 * ROW_STEP;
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
                Some(self.style.text.with_alpha(13)),
                Some(StrokeStyle::new(self.style.grid, 1.)),
            );
            let cy = top + 11.;
            r.draw_colored_polyline_aa(
                &[
                    (Vec2::new(legend + 10., cy), s.color),
                    (Vec2::new(legend + 26., cy), s.color),
                ],
                self.style.curve_width,
                false,
                true,
                true,
            );
            r.draw_text(
                Vec2::new(legend + 34., top + 4.),
                &label,
                self.style.text.with_alpha(225),
                12.,
                Some((chip.width() - 46.).max(24.).min(240.)),
            );
            legend = chip.max.x + 8.;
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
            r.draw_polyline(
                &[Vec2::new(p.x, rect.min.y), Vec2::new(p.x, rect.max.y)],
                StrokeStyle::new(self.style.axis, 1.2),
                false,
            );
        }
        if self.view.y[0] <= 0.
            && self.view.y[1] >= 0.
            && let Some(p) = self.world_to_screen(PlotPoint::new(self.view.x[0], 0.))
        {
            r.draw_polyline(
                &[Vec2::new(rect.min.x, p.y), Vec2::new(rect.max.x, p.y)],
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
        for (curve, color, width, fill) in self
            .series
            .iter()
            .filter(|s| s.visible)
            .map(|s| (s.curve.as_ref(), s.color, self.style.curve_width, true))
            .chain(
                self.traces
                    .iter()
                    .map(|s| (s.curve.as_ref(), s.color.with_alpha(165), 1.5, false)),
            )
        {
            for segment in &curve.segments {
                if let [point] = segment.as_slice() {
                    if point.x >= self.view.x[0]
                        && point.x <= self.view.x[1]
                        && point.y >= self.view.y[0]
                        && point.y <= self.view.y[1]
                        && let Some(p) = self.world_to_screen(*point)
                    {
                        paint_key_point(r, p, 4.5, color, self.style.background);
                    }
                }
                let runs = screen_runs(segment, rect, self.view);
                // 同色低透明渐变填充到 x 轴；仅 x 单调的函数型曲线填充，
                // 参数曲线（回环/竖直段）填充会自交，直接跳过。
                if fill && is_monotonic_x(segment) {
                    for run in &runs {
                        paint_area_fill(r, run, baseline, color);
                    }
                }
                for run in &runs {
                    stroke_round(r, run, color, width);
                }
            }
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
                            paint_key_point(r, p, radius, *color, self.style.background);
                            caption
                        } else {
                            paint_key_point(r, p, 5.5, *color, self.style.background);
                            label.as_str()
                        };
                        if !caption.is_empty() {
                            let size = r
                                .layout_text(caption, 12., Vec2::ZERO, Some(200.))
                                .bounds
                                .size();
                            if let Some(area) = point_caption(rect, p, size, &occupied) {
                                occupied.push(area);
                                paint_capsule(r, area, self.style.background, self.style.grid);
                                r.draw_text(
                                    area.min + Vec2::new(9., 3.),
                                    caption,
                                    *color,
                                    12.,
                                    Some(200.),
                                );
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

    /// hover：十字参考线 + 吸附最近曲线采样点 + 坐标胶囊。
    fn paint_hover(&self, r: &mut Renderer, rect: Rect) {
        let Some(p) = self.hover else { return };
        if p.x < rect.min.x || p.x > rect.max.x || p.y < rect.min.y || p.y > rect.max.y {
            return;
        }
        let guide = self.style.axis.with_alpha(64);
        dashed_line(
            r,
            Vec2::new(p.x, rect.min.y),
            Vec2::new(p.x, rect.max.y),
            guide,
        );
        dashed_line(
            r,
            Vec2::new(rect.min.x, p.y),
            Vec2::new(rect.max.x, p.y),
            guide,
        );

        let mut candidates: Vec<(Vec2, PlotPoint, Color32)> = Vec::new();
        for s in self.series.iter().filter(|s| s.visible) {
            let total: usize = s.curve.segments.iter().map(Vec::len).sum();
            let stride = (total / 8000).max(1);
            for point in s.curve.segments.iter().flatten().step_by(stride) {
                if point.x >= self.view.x[0]
                    && point.x <= self.view.x[1]
                    && point.y >= self.view.y[0]
                    && point.y <= self.view.y[1]
                    && let Some(screen) = self.world_to_screen(*point)
                {
                    candidates.push((screen, *point, s.color));
                }
            }
        }
        let snapped = snap_point(&candidates, p, 28.);
        let (anchor, world, dot) = match snapped {
            Some((screen, world, color)) => (screen, world, Some(color)),
            None => match self.screen_to_world(p) {
                Some(world) => (p, world, None),
                None => return,
            },
        };
        if let Some(color) = dot {
            paint_key_point(r, anchor, 5.5, color, self.style.background);
        }
        let text = format!("({}, {})", number(world.x), number(world.y));
        let size = r
            .layout_text_with_role(&text, 11., Vec2::ZERO, Some(180.), FontRole::Monospace)
            .bounds
            .size();
        let w = size.x + 18.;
        let h = size.y + 8.;
        let left = (anchor.x + 14.)
            .min(rect.max.x - w - 4.)
            .max(rect.min.x + 4.);
        let top = (anchor.y - h - 12.)
            .min(rect.max.y - h - 4.)
            .max(rect.min.y + 4.);
        let area = Rect::from_min_max(Vec2::new(left, top), Vec2::new(left + w, top + h));
        paint_capsule(r, area, self.style.background, self.style.grid);
        // 胶囊内小色点与曲线同色，无吸附时用主题强调色。
        r.draw_circle(
            Vec2::new(area.min.x + 10., area.min.y + h / 2.),
            3.,
            Some(dot.unwrap_or(self.accent)),
            None,
        );
        draw_mono(
            r,
            area.min + Vec2::new(18., 3.),
            &text,
            self.style.text,
            11.,
        );
    }

    fn paint_tick_labels(&self, r: &mut Renderer, rect: Rect, xs: &[f64], ys: &[f64]) {
        let on_axes = self.tick_placement == PlotTickPlacement::Axes;
        let axis = self
            .world_to_screen(PlotPoint::new(
                0f64.clamp(self.view.x[0], self.view.x[1]),
                0f64.clamp(self.view.y[0], self.view.y[1]),
            ))
            .unwrap_or(Vec2::new(rect.min.x, rect.max.y));
        let tick_y = if on_axes { axis.y } else { rect.max.y };
        let tick_x = if on_axes { axis.x } else { rect.min.x };
        let label_color = self.style.text.with_alpha(145);
        let tick_color = self.style.axis.with_alpha(130);
        for x in xs {
            let Some(p) = self.world_to_screen(PlotPoint::new(*x, self.view.y[0])) else {
                continue;
            };
            r.draw_polyline_aa(
                &[Vec2::new(p.x, tick_y - 2.5), Vec2::new(p.x, tick_y + 2.5)],
                StrokeStyle::new(tick_color, 1.),
            );
            let label = number(*x);
            let width = label.chars().count() as f32 * 6.3;
            let anchor = if on_axes && *x == 0. && self.view.x[0] <= 0. && self.view.x[1] >= 0. {
                p.x - width - 7.
            } else {
                p.x - width * 0.5
            };
            let left = anchor.clamp(
                self.bounds.min.x + 3.,
                (self.bounds.max.x - width - 3.).max(self.bounds.min.x + 3.),
            );
            let y = if on_axes && tick_y + 20. > rect.max.y {
                tick_y - 17.
            } else {
                tick_y + 7.
            };
            draw_mono(r, Vec2::new(left, y), &label, label_color, 10.5);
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
            r.draw_polyline_aa(
                &[Vec2::new(tick_x - 2.5, p.y), Vec2::new(tick_x + 2.5, p.y)],
                StrokeStyle::new(tick_color, 1.),
            );
            let label = number(*y);
            let width = label.chars().count() as f32 * 6.3;
            let left = if on_axes {
                (tick_x - width - 7.).max(self.bounds.min.x + 4.)
            } else {
                (rect.min.x - width - 8.).max(self.bounds.min.x + 4.)
            };
            draw_mono(r, Vec2::new(left, p.y - 6.), &label, label_color, 10.5);
        }
    }
}

fn draw_mono(r: &mut Renderer, origin: Vec2, text: &str, color: Color32, size: f32) {
    let layout = r.layout_text_with_role(text, size, origin, Some(200.), FontRole::Monospace);
    let _ = r.draw_text_layout(&layout, color);
}

fn draw_grid_line(r: &mut Renderer, rect: Rect, pos: f32, vertical: bool, color: Color32) {
    let (a, b) = if vertical {
        (Vec2::new(pos, rect.min.y), Vec2::new(pos, rect.max.y))
    } else {
        (Vec2::new(rect.min.x, pos), Vec2::new(rect.max.x, pos))
    };
    r.draw_polyline(&[a, b], StrokeStyle::new(color, 1.), false);
}

/// 白心关键点：底色填充 + 彩色描边 + 中心色点，深浅主题都成立。
fn paint_key_point(r: &mut Renderer, p: Vec2, radius: f32, color: Color32, background: Color32) {
    r.draw_circle(
        p,
        radius,
        Some(background),
        Some(StrokeStyle::new(color, 2.2)),
    );
    r.draw_circle(p, radius * 0.36, Some(color), None);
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

/// 曲线到基线的渐变填充：竖条带分六档 alpha，近曲线浓、近基线淡。
/// 先按水平像素抽稀，避免采样点过密时条带数量爆炸。
fn paint_area_fill(r: &mut Renderer, run: &[Vec2], baseline: f32, color: Color32) {
    if run.len() < 2 {
        return;
    }
    let mut points: Vec<Vec2> = Vec::with_capacity(run.len().min(640));
    for p in run {
        match points.last() {
            Some(last) if (p.x - last.x).abs() < 2. && points.len() > 1 => {
                *points.last_mut().unwrap() = *p;
            }
            _ => points.push(*p),
        }
    }
    const BANDS: [(f32, f32, u8); 6] = [
        (0.00, 0.17, 24),
        (0.17, 0.33, 19),
        (0.33, 0.50, 15),
        (0.50, 0.67, 11),
        (0.67, 0.83, 7),
        (0.83, 1.00, 4),
    ];
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if (b.x - a.x).abs() <= f32::EPSILON {
            continue;
        }
        for (from, to, alpha) in BANDS {
            let quad = [
                Vec2::new(a.x, a.y + (baseline - a.y) * from),
                Vec2::new(b.x, b.y + (baseline - b.y) * from),
                Vec2::new(b.x, b.y + (baseline - b.y) * to),
                Vec2::new(a.x, a.y + (baseline - a.y) * to),
            ];
            r.draw_polygon_aa(&quad, Some(color.with_alpha(alpha)), None);
        }
    }
}

fn is_monotonic_x(segment: &[PlotPoint]) -> bool {
    segment.windows(2).all(|pair| pair[1].x >= pair[0].x)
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
    assert!(is_monotonic_x(&f));
    let circle = [
        PlotPoint::new(1., 0.),
        PlotPoint::new(0., 1.),
        PlotPoint::new(-1., 0.),
    ];
    assert!(!is_monotonic_x(&circle));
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
    assert!(plot
        .set_points(
            "s12",
            "Overflow",
            Color32::from_rgb(255, 0, 0),
            vec![],
        )
        .is_err());
    assert!(plot.legend_row_count() >= 2);
    assert!(plot.plot_rect().min.y > base_top);
}
