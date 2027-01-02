use super::super::*;
use eui::FontRole;

pub(super) fn draw_mono(r: &mut Renderer, origin: Vec2, text: &str, color: Color32, size: f32) {
    let layout = r.layout_text_with_role(text, size, origin, Some(200.), FontRole::Monospace);
    let _ = r.draw_text_layout(&layout, color);
}

pub(super) fn draw_mono_unwrapped(r: &mut Renderer, origin: Vec2, text: &str, color: Color32, size: f32) {
    let layout = r.layout_text_with_role(text, size, origin, None, FontRole::Monospace);
    let _ = r.draw_text_layout(&layout, color);
}

pub(super) fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

pub(super) fn draw_grid_line(r: &mut Renderer, rect: Rect, pos: f32, vertical: bool, color: Color32) {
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
pub(super) fn is_dark_surface(c: Color32) -> bool {
    let luma = 0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32;
    luma < 128.0
}

/// 纯白实心关键点 + 曲线色描边（对齐 Muse 原型：r 4.6px 白心，2.4px 描边）。
pub(super) fn paint_key_point(r: &mut Renderer, p: Vec2, radius: f32, color: Color32) {
    r.draw_circle(
        p,
        radius,
        Some(Color32::from_rgb(255, 255, 255)),
        Some(StrokeStyle::new(color, 2.4)),
    );
}

pub(super) fn paint_capsule(r: &mut Renderer, area: Rect, background: Color32, border: Color32) {
    r.draw_rounded_rect_aa(
        area,
        area.height() / 2.,
        Some(background.with_alpha(240)),
        Some(StrokeStyle::new(border, 1.)),
    );
}

pub(super) fn dashed_line(r: &mut Renderer, a: Vec2, b: Vec2, color: Color32) {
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

pub(super) fn should_emit_area_fill(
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
pub(super) fn unified_area_fill_runs(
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
pub(super) fn area_fill_runs(segment: &[PlotPoint], rect: Rect, view: PlotView) -> Vec<Vec<Vec2>> {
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
        if let Some(last) = chain.last()
            && ((last.p.x - a.x).abs() > eps_x.max(1e-12) || (last.p.y - a.y).abs() > 1e-9)
        {
            flush(&mut chain, &mut out);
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
pub(super) fn screen_runs(segment: &[PlotPoint], rect: Rect, view: PlotView) -> Vec<Vec<Vec2>> {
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
pub(super) fn stroke_styled(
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
pub(super) fn stroke_round(r: &mut Renderer, run: &[Vec2], color: Color32, width: f32) {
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
pub(super) fn paint_area_fill(r: &mut Renderer, run: &[Vec2], baseline: f32, color: Color32) {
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
pub(super) fn snap_point(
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
pub(super) fn ticks(range: [f64; 2], pixels: f64) -> (Vec<f64>, f64) {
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
pub(super) fn minor_ticks(range: [f64; 2], major_step: f64) -> Vec<f64> {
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

pub(super) fn number(n: f64) -> String {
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

pub(super) fn point_caption(bounds: Rect, p: Vec2, text: Vec2, occupied: &[Rect]) -> Option<Rect> {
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

