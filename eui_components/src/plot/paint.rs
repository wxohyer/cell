use super::*;
impl Plot {
    pub(super) fn paint(&self, r: &mut Renderer) {
        r.draw_rect(
            self.bounds,
            Some(self.style.background),
            Some(StrokeStyle::new(self.style.grid, 1.)),
        );
        let rect = self.plot_rect();
        if rect.width() <= 1. || rect.height() <= 1. {
            return;
        }
        r.push_clip(self.bounds);
        let mut legend = self.bounds.min.x + 14.;
        for s in self.series.iter().filter(|s| s.visible) {
            r.draw_polyline_aa(
                &[
                    Vec2::new(legend, self.bounds.min.y + 15.),
                    Vec2::new(legend + 18., self.bounds.min.y + 15.),
                ],
                StrokeStyle::new(s.color, 2.),
            );
            let badge = match &s.status {
                PlotStatus::Ready => "",
                PlotStatus::AwaitingRuntime => " · 运行时绘制",
                PlotStatus::Sampling if s.curve.segments.is_empty() => " · 更新中",
                PlotStatus::Sampling => " · 更新中（上次结果）",
                PlotStatus::Limited => " · 采样受限",
                PlotStatus::Error(_) => " · 错误",
            };
            let label = format!("{}{badge}", s.label);
            r.draw_text(
                Vec2::new(legend + 24., self.bounds.min.y + 7.),
                &label,
                self.style.text,
                12.,
                Some(210.),
            );
            legend += label.chars().count() as f32 * 8. + 52.;
        }
        let xs = ticks(self.view.x, rect.width() as f64);
        let ys = ticks(self.view.y, rect.height() as f64);
        r.push_clip(rect);
        for x in &xs {
            let Some(p) = self.world_to_screen(PlotPoint::new(*x, self.view.y[0])) else {
                continue;
            };
            r.draw_polyline(
                &[Vec2::new(p.x, rect.min.y), Vec2::new(p.x, rect.max.y)],
                StrokeStyle::new(self.style.grid, 1.),
                false,
            );
        }
        for y in &ys {
            let Some(p) = self.world_to_screen(PlotPoint::new(self.view.x[0], *y)) else {
                continue;
            };
            r.draw_polyline(
                &[Vec2::new(rect.min.x, p.y), Vec2::new(rect.max.x, p.y)],
                StrokeStyle::new(self.style.grid, 1.),
                false,
            );
        }
        if self.view.x[0] <= 0.
            && self.view.x[1] >= 0.
            && let Some(p) = self.world_to_screen(PlotPoint::new(0., self.view.y[0]))
        {
            r.draw_polyline(
                &[Vec2::new(p.x, rect.min.y), Vec2::new(p.x, rect.max.y)],
                StrokeStyle::new(self.style.axis, 1.4),
                false,
            );
        }
        if self.view.y[0] <= 0.
            && self.view.y[1] >= 0.
            && let Some(p) = self.world_to_screen(PlotPoint::new(self.view.x[0], 0.))
        {
            r.draw_polyline(
                &[Vec2::new(rect.min.x, p.y), Vec2::new(rect.max.x, p.y)],
                StrokeStyle::new(self.style.axis, 1.4),
                false,
            );
        }
        for (curve, color, width) in self
            .series
            .iter()
            .filter(|s| s.visible)
            .map(|s| (s.curve.as_ref(), s.color, self.style.curve_width))
            .chain(self.traces.iter().map(|s| (s.curve.as_ref(), s.color, 1.5)))
        {
            for segment in &curve.segments {
                if let [point] = segment.as_slice() {
                    if point.x >= self.view.x[0]
                        && point.x <= self.view.x[1]
                        && point.y >= self.view.y[0]
                        && point.y <= self.view.y[1]
                    {
                        if let Some(p) = self.world_to_screen(*point) {
                            r.draw_circle(p, 2.5, Some(color), None);
                        }
                    }
                }
                let mut screen = Vec::new();
                for pair in segment.windows(2) {
                    if let Some([a, b]) = clip_plot_line(pair[0], pair[1], self.view.x, self.view.y)
                    {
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
                            r.draw_polyline_aa(&screen, StrokeStyle::new(color, width));
                            screen.clear();
                        }
                        if screen.is_empty() {
                            screen.push(a);
                        }
                        screen.push(b);
                    } else if !screen.is_empty() {
                        r.draw_polyline_aa(&screen, StrokeStyle::new(color, width));
                        screen.clear();
                    }
                }
                r.draw_polyline_aa(&screen, StrokeStyle::new(color, width));
            }
        }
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
                    .map(|p| Rect::from_center_size(p, Vec2::new(17., 17.)))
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
                    {
                        if let Some(p) = self.world_to_screen(*position) {
                            let caption = if let Some((id, caption)) = drag_label(label) {
                                let grabbed = self
                                    .drag
                                    .as_ref()
                                    .and_then(|d| d.point.as_ref())
                                    .is_some_and(|point| point.id == id);
                                let radius = if grabbed || hovered_handle == Some(id) {
                                    8.
                                } else {
                                    6.
                                };
                                r.draw_circle(
                                    p,
                                    radius,
                                    Some(*color),
                                    Some(StrokeStyle::new(self.style.background, 2.)),
                                );
                                r.draw_circle(p, 2., Some(self.style.background), None);
                                caption
                            } else {
                                r.draw_circle(p, 4., Some(*color), None);
                                label.as_str()
                            };
                            if !caption.is_empty() {
                                let size = r
                                    .layout_text(caption, 13., Vec2::ZERO, Some(200.))
                                    .bounds
                                    .size();
                                if let Some(area) = point_caption(rect, p, size, &occupied) {
                                    occupied.push(area);
                                    r.draw_rect(
                                        area,
                                        Some(self.style.background.with_alpha(220)),
                                        None,
                                    );
                                    r.draw_text(
                                        area.min + Vec2::new(3., 2.),
                                        caption,
                                        *color,
                                        13.,
                                        Some(200.),
                                    );
                                }
                            }
                        }
                    }
                }
                PlotAnnotation::Vertical { x, label, color } => {
                    if *x >= self.view.x[0]
                        && *x <= self.view.x[1]
                        && let Some(p) = self.world_to_screen(PlotPoint::new(*x, self.view.y[0]))
                    {
                        r.draw_polyline(
                            &[Vec2::new(p.x, rect.min.y), Vec2::new(p.x, rect.max.y)],
                            StrokeStyle::new(color.with_alpha(130), 1.),
                            false,
                        );
                        r.draw_text(
                            Vec2::new(p.x + 6., rect.min.y + 5.),
                            label,
                            *color,
                            11.,
                            Some(180.),
                        );
                    }
                }
                PlotAnnotation::Horizontal { y, label, color } => {
                    if *y >= self.view.y[0]
                        && *y <= self.view.y[1]
                        && let Some(p) = self.world_to_screen(PlotPoint::new(self.view.x[0], *y))
                    {
                        r.draw_polyline(
                            &[Vec2::new(rect.min.x, p.y), Vec2::new(rect.max.x, p.y)],
                            StrokeStyle::new(color.with_alpha(130), 1.),
                            false,
                        );
                        r.draw_text(
                            Vec2::new(rect.min.x + 5., p.y + 4.),
                            label,
                            *color,
                            11.,
                            Some(180.),
                        );
                    }
                }
            }
        }
        if let Some(p) = self.hover {
            r.draw_polyline(
                &[Vec2::new(p.x, rect.min.y), Vec2::new(p.x, rect.max.y)],
                StrokeStyle::new(self.style.axis.with_alpha(100), 1.),
                false,
            );
            if let Some(w) = self.screen_to_world(p) {
                r.draw_text(
                    Vec2::new(rect.min.x + 8., rect.max.y - 24.),
                    &format!("x = {}, y = {}", number(w.x), number(w.y)),
                    self.style.text,
                    11.,
                    Some(rect.width() - 16.),
                );
            }
        }
        r.pop_clip();
        let on_axes = self.tick_placement == PlotTickPlacement::Axes;
        let axis = self
            .world_to_screen(PlotPoint::new(
                0f64.clamp(self.view.x[0], self.view.x[1]),
                0f64.clamp(self.view.y[0], self.view.y[1]),
            ))
            .unwrap_or(Vec2::new(rect.min.x, rect.max.y));
        let tick_y = if on_axes { axis.y } else { rect.max.y };
        let tick_x = if on_axes { axis.x } else { rect.min.x };
        for x in xs {
            let Some(p) = self.world_to_screen(PlotPoint::new(x, self.view.y[0])) else {
                continue;
            };
            r.draw_polyline_aa(
                &[Vec2::new(p.x, tick_y - 3.), Vec2::new(p.x, tick_y + 3.)],
                StrokeStyle::new(self.style.axis, 1.),
            );
            let label = number(x);
            let width = label.chars().count() as f32 * 6.5;
            let anchor = if on_axes && x == 0. && self.view.x[0] <= 0. && self.view.x[1] >= 0. {
                p.x - width - 7.
            } else {
                p.x - width * 0.5
            };
            let left = anchor.clamp(
                self.bounds.min.x + 3.,
                (self.bounds.max.x - width - 3.).max(self.bounds.min.x + 3.),
            );
            let y = if on_axes && tick_y + 20. > rect.max.y {
                tick_y - 18.
            } else {
                tick_y + 7.
            };
            r.draw_text(Vec2::new(left, y), &label, self.style.text, 11., Some(68.));
        }
        for y in ys {
            // One origin label is enough when both axes cross inside the plot.
            if on_axes
                && y == 0.
                && self.view.x[0] <= 0.
                && self.view.x[1] >= 0.
                && self.view.y[0] <= 0.
                && self.view.y[1] >= 0.
            {
                continue;
            }
            let Some(p) = self.world_to_screen(PlotPoint::new(self.view.x[0], y)) else {
                continue;
            };
            r.draw_polyline_aa(
                &[Vec2::new(tick_x - 3., p.y), Vec2::new(tick_x + 3., p.y)],
                StrokeStyle::new(self.style.axis, 1.),
            );
            let label = number(y);
            let width = label.chars().count() as f32 * 6.5;
            let left = if on_axes {
                (tick_x - width - 7.).max(self.bounds.min.x + 4.)
            } else {
                self.bounds.min.x + 4.
            };
            r.draw_text(
                Vec2::new(left, p.y - 7.),
                &label,
                self.style.text,
                11.,
                Some(46.),
            );
        }
        if self.series.is_empty() {
            r.draw_text(
                rect.min + Vec2::new(18., 18.),
                "无曲线 · 添加点列或函数",
                self.style.text,
                14.,
                Some(rect.width() - 30.),
            );
        }
        for (i, s) in self.series.iter().filter(|s| s.visible).enumerate() {
            if let PlotStatus::Error(e) = &s.status {
                r.draw_text(
                    rect.min + Vec2::new(8., 8. + i as f32 * 18.),
                    e,
                    self.style.text,
                    12.,
                    Some(rect.width() - 16.),
                );
            }
        }
        r.pop_clip();
    }
}
fn ticks(range: [f64; 2], pixels: f64) -> Vec<f64> {
    let target = (range[1] - range[0]) / (pixels / 70.).clamp(1., 40.);
    let power = 10f64.powf(target.log10().floor());
    let step = [1., 2., 5., 10.]
        .into_iter()
        .map(|v| v * power)
        .find(|v| *v >= target)
        .unwrap_or(target);
    if !step.is_finite() || step <= 0. {
        return Vec::new();
    }
    let first = (range[0] / step).ceil() * step;
    (0..64)
        .map(|i| first + i as f64 * step)
        .take_while(|v| v.is_finite() && *v <= range[1])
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
    let size = text + Vec2::new(6., 4.);
    let (w, h) = (size.x, size.y);
    for gap in [10., 10. + h] {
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
        .map(|p| Rect::from_center_size(*p, Vec2::new(17., 17.)))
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
