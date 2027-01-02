//! Independent, bounded plotting of sampled data and trusted Rust scalar functions.
//! Blueprint integration belongs to the external UI adapter; this module has no VM dependency.
use eui::WidgetSurface;
use eui::layout::{LayoutSupport, MeasureInput};
use eui::widgets::UiPropertyValue;
use eui::{
    CursorIcon, EventContext, FocusPolicy, LayoutConstraints, PointerButton, PointerEventKind,
    Renderer, StrokeStyle, UiActionKind, UiActionValue, UiEvent, UiEventKind, UiEventPhase,
    UiFocusEventKind, UiKey, Widget, WidgetId, WidgetInvalidation, WidgetSemantics,
};
use math::plot::{FunctionSampler, SamplingConfig, clip_plot_line};
pub use math::plot::{PlotPoint, Sample, SampledCurve, SamplingError};
use math::{Color32, Rect, Vec2};
use std::{rc::Rc, sync::Arc};


mod types;
mod widget;
pub use types::{
    PlotAnnotation, PlotAspect, PlotAxes, PlotConfiguration, PlotError, PlotLineStyle,
    PlotStatus, PlotStyle, PlotTickPlacement, PlotView, PlotViewMode,
};
pub use declarative::parse_annotations as parse_annotations_attr;
use types::{
    Drag, GrabbedPoint, Series, TraceSeries, ViewSpring, drag_label, log_state_to_view,
    view_to_log_state,
};

/// Plot is usable without a project, player, Blueprint, GPU image or domain model.
/// Trusted callbacks run only in update_frame; rendering consumes finite cached segments.
pub struct Plot {
    id: WidgetId,
    bounds: Rect,
    view: PlotView,
    initial: PlotView,
    mode: PlotViewMode,
    aspect: PlotAspect,
    pan_axes: PlotAxes,
    zoom_axes: PlotAxes,
    revision: u64,
    series: Vec<Series>,
    traces: Vec<TraceSeries>,
    annotations: Vec<PlotAnnotation>,
    style: PlotStyle,
    /// 主题强调色与圆角令牌，仅绘制层消费，不进公开样式结构。
    accent: Color32,
    corner_radius: f32,
    tick_placement: PlotTickPlacement,
    show_range_pill: bool,
    show_area_fill: bool,
    dirty: bool,
    drag: Option<Drag>,
    hover: Option<Vec2>,
    hovered_overlay: Option<usize>,
    view_spring: Option<ViewSpring>,
    pending_view: Option<PlotView>,
    evaluation_slice: usize,
    curve_transition: bool,
    clock_seconds: f64,
    last_click: Option<(f64, Vec2)>,
    notify_view: bool,
    accepted_pixels: Option<Vec2>,
}
impl Default for Plot {
    fn default() -> Self {
        Self::new()
    }
}
impl Plot {
    pub fn new() -> Self {
        Self {
            id: uuid::Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            view: PlotView::default(),
            initial: PlotView::default(),
            mode: PlotViewMode::Autonomous,
            aspect: PlotAspect::Independent,
            pan_axes: PlotAxes::Both,
            zoom_axes: PlotAxes::Both,
            revision: 0,
            series: Vec::new(),
            traces: Vec::new(),
            annotations: Vec::new(),
            style: PlotStyle::default(),
            accent: Color32::from_rgb(0x85, 0xb6, 0xff),
            corner_radius: 14.,
            tick_placement: PlotTickPlacement::default(),
            show_range_pill: true,
            show_area_fill: true,
            dirty: true,
            drag: None,
            hover: None,
            hovered_overlay: None,
            view_spring: None,
            pending_view: None,
            evaluation_slice: 2048,
            curve_transition: true,
            clock_seconds: 0.0,
            last_click: None,
            notify_view: false,
            accepted_pixels: None,
        }
    }
    pub fn controlled() -> Self {
        Self {
            mode: PlotViewMode::Controlled,
            ..Self::new()
        }
    }
    pub fn view(&self) -> PlotView {
        self.view
    }
    pub fn view_revision(&self) -> u64 {
        self.revision
    }
    pub fn view_mode(&self) -> PlotViewMode {
        self.mode
    }
    /// Explicitly transfer transient view ownership. A caller must finish or
    /// cancel an active pointer interaction before transferring ownership.
    pub fn set_view_mode(&mut self, mode: PlotViewMode) -> Result<bool, PlotError> {
        if self.mode == mode {
            return Ok(false);
        }
        if self.drag.is_some() {
            return Err(PlotError(
                "finish the active interaction before transferring view ownership",
            ));
        }
        self.mode = mode;
        self.view_spring = None;
        self.pending_view = None;
        self.notify_view = false;
        let rect = self.plot_rect();
        self.accepted_pixels = (rect.width() > 0. && rect.height() > 0.).then_some(rect.size());
        self.dirty = true;
        Ok(true)
    }
    pub fn tick_placement(&self) -> PlotTickPlacement {
        self.tick_placement
    }
    pub fn set_tick_placement(&mut self, placement: PlotTickPlacement) {
        if self.tick_placement != placement {
            self.tick_placement = placement;
            self.dirty = true;
        }
    }
    pub fn show_range_pill(&self) -> bool {
        self.show_range_pill
    }
    pub fn set_show_range_pill(&mut self, show: bool) {
        if self.show_range_pill != show {
            self.show_range_pill = show;
            self.dirty = true;
        }
    }
    pub fn show_area_fill(&self) -> bool {
        self.show_area_fill
    }
    pub fn set_show_area_fill(&mut self, show: bool) {
        if self.show_area_fill != show {
            self.show_area_fill = show;
            self.dirty = true;
        }
    }
    pub fn set_curve_width(&mut self, width: f32) -> Result<(), PlotError> {
        if !width.is_finite() || !(0.5..=12.).contains(&width) {
            return Err(PlotError("invalid curve width"));
        }
        if (self.style.curve_width - width).abs() > f32::EPSILON {
            self.style.curve_width = width;
            self.dirty = true;
        }
        Ok(())
    }
    pub fn style(&self) -> &PlotStyle {
        &self.style
    }
    pub fn set_style(&mut self, style: PlotStyle) -> Result<(), PlotError> {
        if !style.curve_width.is_finite() || !(0.5..=12.).contains(&style.curve_width) {
            return Err(PlotError("invalid curve width"));
        }
        self.style = style;
        self.dirty = true;
        Ok(())
    }
    pub fn set_view(&mut self, view: PlotView) -> Result<bool, PlotError> {
        view.validate()?;
        if self.aspect == PlotAspect::EqualUnits
            && self.bounds.width() > 80.
            && self.bounds.height() > 70.
        {
            let r = self.plot_rect();
            let px = r.width() as f64 / (view.x[1] - view.x[0]);
            let py = r.height() as f64 / (view.y[1] - view.y[0]);
            if (px - py).abs() > 1e-8 * px.max(py) {
                return Err(PlotError(
                    "exact ranges conflict with equal units; use contain_view",
                ));
            }
        }
        let changed = self.install_view(view)?;
        self.pending_view = None;
        self.notify_view = false;
        Ok(changed)
    }
    fn install_view(&mut self, view: PlotView) -> Result<bool, PlotError> {
        self.install_view_inner(view, false)
    }
    fn install_view_inner(&mut self, view: PlotView, keep_spring: bool) -> Result<bool, PlotError> {
        view.validate()?;
        if !keep_spring {
            self.view_spring = None;
        }
        let rect = self.plot_rect();
        self.accepted_pixels = (rect.width() > 0. && rect.height() > 0.).then_some(rect.size());
        if self.view == view {
            return Ok(false);
        }
        let revision = self
            .revision
            .checked_add(1)
            .ok_or(PlotError("view revision exhausted"))?;
        self.view = view;
        self.revision = revision;
        self.restart();
        Ok(true)
    }
    /// 以临界阻尼弹簧平滑过渡到目标视口（对数尺度空间插值；受控模式退回为 view request）。
    pub fn animate_to_view(&mut self, view: PlotView, omega: f64) -> Result<bool, PlotError> {
        if !omega.is_finite() || !(0.5..=60.0).contains(&omega) {
            return Err(PlotError("invalid spring stiffness"));
        }
        let target = self.normalized_view(view)?;
        if self.mode == PlotViewMode::Controlled {
            return self.request_view(target);
        }
        if target == self.view && self.view_spring.is_none() {
            return Ok(false);
        }
        let vel = self.view_spring.as_ref().map(|s| s.vel).unwrap_or([0.0; 4]);
        self.view_spring = Some(ViewSpring { target, omega, vel });
        self.dirty = true;
        Ok(true)
    }
    /// 平滑复位到初始视口（预设/复位弹簧刚度 ω = 6.5）。
    pub fn animate_reset_view(&mut self) -> Result<bool, PlotError> {
        self.animate_to_view(self.initial, 6.5)
    }
    pub fn is_view_animating(&self) -> bool {
        self.view_spring.is_some()
    }
    /// 开启或关闭曲线数据/参数变更时的平滑形变过渡动画（默认开启）。
    pub fn set_curve_transition(&mut self, enabled: bool) {
        self.curve_transition = enabled;
        if !enabled {
            for s in &mut self.series {
                s.morph = None;
            }
        }
    }
    pub fn is_curve_animating(&self) -> bool {
        self.series.iter().any(|s| s.visible && s.morph.is_some())
    }
    pub(super) fn step_view_spring(&mut self, dt: f64) -> bool {
        let Some(mut spring) = self.view_spring.take() else {
            return false;
        };
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.05)
        } else {
            0.0
        };
        if dt <= 0.0 {
            self.view_spring = Some(spring);
            return false;
        }
        let mut cur = view_to_log_state(self.view);
        let tgt = view_to_log_state(spring.target);
        // Exact analytical critically damped spring solution: unconditionally stable
        // for any `omega > 0` and `dt > 0` (avoids semi-implicit Euler blowup when
        // `omega * dt > 2*(sqrt(2)-1)` such as wheel zoom `omega = 18, dt = 0.05`).
        let decay = (-spring.omega * dt).exp();
        for i in 0..4 {
            let disp = cur[i] - tgt[i];
            let c = spring.vel[i] + spring.omega * disp;
            let new_disp = (disp + c * dt) * decay;
            spring.vel[i] = (spring.vel[i] - spring.omega * c * dt) * decay;
            cur[i] = tgt[i] + new_disp;
        }
        let hx_t = tgt[2].exp();
        let hy_t = tgt[3].exp();
        let pos_eps = [hx_t * 1e-4, hy_t * 1e-4, 1e-4, 1e-4];
        let vel_eps = [hx_t * 1e-3, hy_t * 1e-3, 1e-3, 1e-3];
        let settled = (0..4)
            .all(|i| (cur[i] - tgt[i]).abs() <= pos_eps[i] && spring.vel[i].abs() <= vel_eps[i]);
        if settled {
            return self
                .install_view_inner(spring.target, false)
                .unwrap_or(false);
        }
        let next = match log_state_to_view(cur).and_then(|v| self.normalized_view(v)) {
            Ok(v) => v,
            Err(_) => {
                return self
                    .install_view_inner(spring.target, false)
                    .unwrap_or(false);
            }
        };
        self.view_spring = Some(spring);
        self.install_view_inner(next, true).unwrap_or(false)
    }
    fn normalized_view(&self, mut view: PlotView) -> Result<PlotView, PlotError> {
        view.validate()?;
        if self.aspect == PlotAspect::EqualUnits {
            let r = self.plot_rect();
            if r.width() > 0. && r.height() > 0. {
                let s = ((view.x[1] - view.x[0]) / r.width() as f64)
                    .max((view.y[1] - view.y[0]) / r.height() as f64);
                let cx = view.x[0] * 0.5 + view.x[1] * 0.5;
                let cy = view.y[0] * 0.5 + view.y[1] * 0.5;
                view.x = [
                    cx - s * r.width() as f64 * 0.5,
                    cx + s * r.width() as f64 * 0.5,
                ];
                view.y = [
                    cy - s * r.height() as f64 * 0.5,
                    cy + s * r.height() as f64 * 0.5,
                ];
            }
        }
        view.validate()?;
        Ok(view)
    }
    pub fn contain_view(&mut self, view: PlotView) -> Result<bool, PlotError> {
        self.install_view(self.normalized_view(view)?)
    }
    pub fn set_initial_view(&mut self, view: PlotView) -> Result<(), PlotError> {
        view.validate()?;
        self.contain_view(view)?;
        self.initial = view;
        Ok(())
    }
    pub fn reset_view(&mut self) -> Result<bool, PlotError> {
        self.contain_view(self.initial)
    }
    pub fn set_x_range(&mut self, min: f64, max: f64) -> Result<bool, PlotError> {
        self.set_view(PlotView {
            x: [min, max],
            ..self.view
        })
    }
    pub fn set_y_range(&mut self, min: f64, max: f64) -> Result<bool, PlotError> {
        self.set_view(PlotView {
            y: [min, max],
            ..self.view
        })
    }
    pub fn set_navigation(&mut self, pan: PlotAxes, zoom: PlotAxes) -> Result<(), PlotError> {
        if self.aspect == PlotAspect::EqualUnits && matches!(zoom, PlotAxes::X | PlotAxes::Y) {
            return Err(PlotError("single-axis zoom conflicts with equal units"));
        }
        self.pan_axes = pan;
        self.zoom_axes = zoom;
        Ok(())
    }
    pub fn set_aspect(&mut self, aspect: PlotAspect) -> Result<(), PlotError> {
        if self.aspect == aspect {
            return Ok(());
        }
        if aspect == PlotAspect::EqualUnits && matches!(self.zoom_axes, PlotAxes::X | PlotAxes::Y) {
            return Err(PlotError("single-axis zoom conflicts with equal units"));
        }
        let old = self.aspect;
        self.aspect = aspect;
        if let Err(error) = self.contain_view(self.view) {
            self.aspect = old;
            return Err(error);
        }
        Ok(())
    }
    pub(super) fn legend_row_count(&self) -> usize {
        let avail_w = self.bounds.width() - 20.;
        if avail_w <= 60. {
            return usize::from(self.series.iter().any(|s| s.visible));
        }
        let mut rows = 0usize;
        let mut cursor = 0.0f32;
        for s in self.series.iter().filter(|s| s.visible) {
            let badge_chars = match &s.status {
                PlotStatus::Ready | PlotStatus::Sampling => 0,
                PlotStatus::AwaitingRuntime => 8,
                PlotStatus::Limited => 7,
                PlotStatus::Error(_) => 5,
            };
            let est_text_w: f32 = s
                .label
                .chars()
                .map(|c| if c.is_ascii() { 7.2 } else { 12.0 })
                .sum::<f32>()
                + badge_chars as f32 * 10.0;
            let chip_w = 34. + est_text_w.min(240.) + 12.;
            if rows == 0 {
                rows = 1;
                cursor = chip_w;
            } else if cursor + 8. + chip_w <= avail_w {
                cursor += 8. + chip_w;
            } else {
                rows += 1;
                cursor = chip_w;
            }
            if rows >= 4 {
                return 4;
            }
        }
        rows
    }
    pub fn plot_rect(&self) -> Rect {
        let b = self.bounds;
        if self.tick_placement == PlotTickPlacement::Axes {
            // 沿轴刻度模式下画布全铺满卡片（对齐原型无边界数学画布，图例与按钮浮于画布上）。
            return Rect::from_min_max(
                b.min + Vec2::new(4., 4.),
                Vec2::new(
                    (b.max.x - 4.).max(b.min.x + 4.),
                    (b.max.y - 4.).max(b.min.y + 4.),
                ),
            );
        }
        let top = 32. + self.legend_row_count().saturating_sub(1) as f32 * 26.;
        Rect::from_min_max(
            b.min + Vec2::new(54., top),
            Vec2::new(
                (b.max.x - 18.).max(b.min.x + 54.),
                (b.max.y - 34.).max(b.min.y + top),
            ),
        )
    }
    /// 右上角竖排画布浮层按钮矩形：[放大 +, 缩小 −, 复位 ⌂]；画布过小时隐藏。
    pub(super) fn overlay_button_rects(&self) -> Option<[Rect; 3]> {
        let rect = self.plot_rect();
        if rect.width() < 180. || rect.height() < 120. {
            return None;
        }
        let btn = 28.0f32;
        let gap = 2.0f32;
        let x0 = rect.max.x - 12. - btn;
        let y0 = rect.min.y + 12.;
        let y1 = y0 + btn + gap;
        let y2 = y1 + btn + gap;
        Some([
            Rect::from_min_max(Vec2::new(x0, y0), Vec2::new(x0 + btn, y0 + btn)),
            Rect::from_min_max(Vec2::new(x0, y1), Vec2::new(x0 + btn, y1 + btn)),
            Rect::from_min_max(Vec2::new(x0, y2), Vec2::new(x0 + btn, y2 + btn)),
        ])
    }
    fn overlay_button_at(&self, p: Vec2) -> Option<usize> {
        let rects = self.overlay_button_rects()?;
        rects.iter().position(|r| contains(*r, p))
    }
    fn animate_zoom_at(
        &mut self,
        factor: f64,
        anchor: Vec2,
        omega: f64,
    ) -> Result<bool, PlotError> {
        if !factor.is_finite() || factor <= 0. {
            return Err(PlotError("invalid zoom factor"));
        }
        let r = self.plot_rect();
        if r.width() <= 0. || r.height() <= 0. || !finite(anchor) {
            return Ok(false);
        }
        let base = self
            .view_spring
            .as_ref()
            .map(|s| s.target)
            .unwrap_or(self.view);
        let ax = base.x[0] + ((anchor.x - r.min.x) / r.width()) as f64 * (base.x[1] - base.x[0]);
        let ay = base.y[0] + ((r.max.y - anchor.y) / r.height()) as f64 * (base.y[1] - base.y[0]);
        let mut v = base;
        for (range, at, enabled) in [
            (&mut v.x, ax, self.zoom_axes.x()),
            (&mut v.y, ay, self.zoom_axes.y()),
        ] {
            if enabled {
                *range = clamp_zoom_range(*range, at, factor);
            }
        }
        self.animate_to_view(v, omega)
    }
    pub fn world_to_screen(&self, p: PlotPoint) -> Option<Vec2> {
        if !p.x.is_finite() || !p.y.is_finite() {
            return None;
        }
        let r = self.plot_rect();
        let x = (p.x - self.view.x[0]) / (self.view.x[1] - self.view.x[0]);
        let y = (p.y - self.view.y[0]) / (self.view.y[1] - self.view.y[0]);
        let s = Vec2::new(
            r.min.x + x as f32 * r.width(),
            r.max.y - y as f32 * r.height(),
        );
        (s.x.is_finite() && s.y.is_finite()).then_some(s)
    }
    pub fn screen_to_world(&self, p: Vec2) -> Option<PlotPoint> {
        let r = self.plot_rect();
        if r.width() <= 0. || r.height() <= 0. || !finite(p) {
            return None;
        }
        Some(PlotPoint::new(
            self.view.x[0]
                + ((p.x - r.min.x) / r.width()) as f64 * (self.view.x[1] - self.view.x[0]),
            self.view.y[0]
                + ((r.max.y - p.y) / r.height()) as f64 * (self.view.y[1] - self.view.y[0]),
        ))
    }
    pub fn set_function(
        &mut self,
        key: &str,
        label: &str,
        color: Color32,
        function: impl Fn(f64) -> Sample + 'static,
    ) -> Result<(), PlotError> {
        self.put_series(
            key,
            label,
            color,
            Some(Rc::new(function)),
            Arc::new(SampledCurve::default()),
        )
    }
    pub fn set_points(
        &mut self,
        key: &str,
        label: &str,
        color: Color32,
        segments: Vec<Vec<PlotPoint>>,
    ) -> Result<(), PlotError> {
        if segments.len() > 4096
            || segments.iter().map(Vec::len).sum::<usize>() > 16384
            || !segments
                .iter()
                .flatten()
                .all(|p| p.x.is_finite() && p.y.is_finite())
        {
            return Err(PlotError("invalid or excessive point data"));
        }
        self.set_sampled_curve(
            key,
            label,
            color,
            Arc::new(SampledCurve {
                segments,
                ..Default::default()
            }),
        )
    }
    pub fn set_sampled_curve(
        &mut self,
        key: &str,
        label: &str,
        color: Color32,
        curve: Arc<SampledCurve>,
    ) -> Result<(), PlotError> {
        if curve.segments.len() > 4096
            || curve.segments.iter().map(Vec::len).sum::<usize>() > 16384
            || !curve
                .segments
                .iter()
                .flatten()
                .all(|p| p.x.is_finite() && p.y.is_finite())
        {
            return Err(PlotError("invalid or excessive curve snapshot"));
        }
        self.put_series(key, label, color, None, curve)
    }
    fn put_series(
        &mut self,
        key: &str,
        label: &str,
        color: Color32,
        source: Option<Rc<dyn Fn(f64) -> Sample>>,
        curve: Arc<SampledCurve>,
    ) -> Result<(), PlotError> {
        if key.is_empty() || key.len() > 128 || label.len() > 256 {
            return Err(PlotError("invalid curve identity or label"));
        }
        let i = self.series.iter().position(|s| s.key == key);
        if i.is_none() && self.series.len() >= 12 {
            return Err(PlotError("at most twelve curve series"));
        }
        let (visible, domain, stroke_width, line_style) = i
            .map(|i| {
                (
                    self.series[i].visible,
                    if source.is_some() {
                        self.series[i].domain
                    } else {
                        None
                    },
                    self.series[i].stroke_width,
                    self.series[i].line_style,
                )
            })
            .unwrap_or((true, None, None, PlotLineStyle::Solid));
        let status = if source.is_some() {
            PlotStatus::Sampling
        } else if curve.limited {
            PlotStatus::Limited
        } else {
            PlotStatus::Ready
        };
        // Retain one completed presentation while a replacement function is sampled.
        // It is explicitly marked Sampling and never reported as the new result.
        let y_span = (self.view.y[1] - self.view.y[0]).abs();
        let now = self.clock_seconds;
        let (curve, render_curve, morph, source_changed, last_source_replace) = if source.is_some()
        {
            if let Some(idx) = i {
                let prev = &self.series[idx];
                // 若正在过渡中且间隔 < 0.12s（例如连续拖滑杆 / 参数自动播放），
                // 直接即时更新曲线、不反复重置弹簧，避免曲线滞后探针点与零点标注。
                let rapid = prev.morph.is_some()
                    && prev.last_source_replace.is_some_and(|t0| now - t0 < 0.12);
                let _ = y_span;
                (
                    prev.curve.clone(),
                    prev.render_curve.clone(),
                    if rapid {
                        None
                    } else {
                        prev.morph.as_ref().map(|m| morph::CurveMorph {
                            from: m.from.clone(),
                            progress: m.progress,
                            velocity: m.velocity,
                            omega: m.omega,
                        })
                    },
                    !rapid && !prev.render_curve.segments.is_empty(),
                    Some(now),
                )
            } else {
                (curve.clone(), curve, None, false, Some(now))
            }
        } else {
            let morph = if self.curve_transition
                && !curve.segments.is_empty()
                && let Some(idx) = i
                && self.series[idx].last_view_revision == self.revision
                && !self.series[idx].render_curve.segments.is_empty()
                && self.series[idx].curve.segments != curve.segments
            {
                let rapid = self.series[idx].morph.is_some()
                    && self.series[idx]
                        .last_source_replace
                        .is_some_and(|t0| now - t0 < 0.12);
                if rapid {
                    None
                } else {
                    Some(morph::CurveMorph::new(
                        self.series[idx].render_curve.clone(),
                        12.0,
                    ))
                }
            } else {
                None
            };
            (curve.clone(), curve, morph, false, Some(now))
        };
        let s = Series {
            key: key.into(),
            label: label.into(),
            color,
            visible,
            stroke_width,
            line_style,
            source,
            domain,
            curve,
            render_curve,
            morph,
            source_changed,
            last_source_replace,
            last_view_revision: self.revision,
            sampling_elapsed: 0.0,
            job: None,
            status,
        };
        if let Some(i) = i {
            self.series[i] = s;
        } else {
            self.series.push(s);
        }
        self.start_jobs();
        self.dirty = true;
        Ok(())
    }
    pub fn set_domain(&mut self, key: &str, domain: Option<[f64; 2]>) -> Result<(), PlotError> {
        if let Some(d) = domain {
            PlotView::new(d, [-1., 1.])?;
        }
        let s = self
            .series
            .iter_mut()
            .find(|s| s.key == key)
            .ok_or(PlotError("unknown curve"))?;
        if s.source.is_none() {
            return Err(PlotError("domain applies to function sources"));
        }
        s.domain = domain;
        s.job = None;
        s.curve = Arc::new(SampledCurve::default());
        s.render_curve = Arc::new(SampledCurve::default());
        s.morph = None;
        s.source_changed = false;
        s.sampling_elapsed = 0.0;
        s.status = PlotStatus::Sampling;
        self.start_jobs();
        self.dirty = true;
        Ok(())
    }
    pub fn set_series_visible(&mut self, key: &str, visible: bool) -> Result<(), PlotError> {
        let s = self
            .series
            .iter_mut()
            .find(|s| s.key == key)
            .ok_or(PlotError("unknown curve"))?;
        if s.visible != visible {
            s.visible = visible;
            s.job = None;
            self.start_jobs();
            self.dirty = true;
        }
        Ok(())
    }
    pub fn remove_series(&mut self, key: &str) {
        self.series.retain(|s| s.key != key);
        self.dirty = true;
    }
    pub fn clear_series(&mut self) {
        self.series.clear();
        self.dirty = true;
    }
    pub fn series_status(&self, key: &str) -> Option<&PlotStatus> {
        self.series.iter().find(|s| s.key == key).map(|s| &s.status)
    }
    /// An external provider owns its work and publishes status separately from
    /// geometry. This starts no widget callback or sampling job.
    pub fn set_external_status(&mut self, key: &str, status: PlotStatus) -> Result<(), PlotError> {
        if matches!(&status, PlotStatus::Error(message) if message.len() > 1024) {
            return Err(PlotError("external status text exceeds budget"));
        }
        let series = self
            .series
            .iter_mut()
            .find(|s| s.key == key)
            .ok_or(PlotError("unknown curve"))?;
        if series.source.is_some() {
            return Err(PlotError("trusted callback owns this series status"));
        }
        if series.status != status {
            series.status = status;
            self.dirty = true;
        }
        Ok(())
    }
    /// A bounded, generic trace layer independent from the four function series.
    /// Time, expiry and mathematical meaning belong to the caller.
    pub fn set_trace(
        &mut self,
        key: &str,
        color: Color32,
        curve: Arc<SampledCurve>,
    ) -> Result<(), PlotError> {
        if key.is_empty()
            || key.len() > 128
            || curve.segments.len() > 2048
            || curve.segments.iter().map(Vec::len).sum::<usize>() > 2048
            || !curve
                .segments
                .iter()
                .flatten()
                .all(|p| p.x.is_finite() && p.y.is_finite())
        {
            return Err(PlotError("invalid or excessive trace snapshot"));
        }
        if let Some(trace) = self.traces.iter_mut().find(|trace| trace.key == key) {
            trace.color = color;
            trace.curve = curve;
        } else {
            if self.traces.len() >= 12 {
                return Err(PlotError("at most twelve trace layers"));
            }
            self.traces.push(TraceSeries {
                key: key.into(),
                color,
                curve,
            });
        }
        self.dirty = true;
        Ok(())
    }
    pub fn remove_trace(&mut self, key: &str) {
        self.traces.retain(|trace| trace.key != key);
        self.dirty = true;
    }
    pub fn clear_traces(&mut self) {
        self.traces.clear();
        self.dirty = true;
    }
    /// Read-only geometry for inspection or export; time and meaning remain external.
    pub fn trace_curve(&self, key: &str) -> Option<&SampledCurve> {
        self.traces
            .iter()
            .find(|trace| trace.key == key)
            .map(|trace| trace.curve.as_ref())
    }
    pub fn annotations(&self) -> &[PlotAnnotation] {
        &self.annotations
    }
    pub fn sampled_curve(&self, key: &str) -> Option<&SampledCurve> {
        self.series
            .iter()
            .find(|s| s.key == key)
            .map(|s| s.curve.as_ref())
    }
    pub fn set_series_style(
        &mut self,
        key: &str,
        stroke_width: Option<f32>,
        line_style: PlotLineStyle,
    ) -> Result<(), PlotError> {
        if let Some(w) = stroke_width
            && (!w.is_finite() || !(0.5..=12.).contains(&w))
        {
            return Err(PlotError("invalid curve width"));
        }
        let s = self
            .series
            .iter_mut()
            .find(|s| s.key == key)
            .ok_or(PlotError("unknown curve"))?;
        if s.stroke_width != stroke_width || s.line_style != line_style {
            s.stroke_width = stroke_width;
            s.line_style = line_style;
            self.dirty = true;
        }
        Ok(())
    }
    pub fn set_annotations(&mut self, items: Vec<PlotAnnotation>) -> Result<(), PlotError> {
        if items.len() > 128
            || items.iter().any(|a| match a {
                PlotAnnotation::Point {
                    position, label, ..
                } => !position.x.is_finite() || !position.y.is_finite() || label.len() > 256,
                PlotAnnotation::Vertical { x, label, .. } => !x.is_finite() || label.len() > 256,
                PlotAnnotation::Horizontal { y, label, .. } => !y.is_finite() || label.len() > 256,
            })
        {
            return Err(PlotError("invalid annotations"));
        }
        self.annotations = items;
        self.dirty = true;
        Ok(())
    }
    pub fn fit_data(&mut self) -> Result<bool, PlotError> {
        let mut x = [f64::INFINITY, f64::NEG_INFINITY];
        let mut y = x;
        for s in &self.series {
            if s.visible {
                for p in s.curve.segments.iter().flatten() {
                    x[0] = x[0].min(p.x);
                    x[1] = x[1].max(p.x);
                    y[0] = y[0].min(p.y);
                    y[1] = y[1].max(p.y);
                }
            }
        }
        if !x[0].is_finite() {
            return Err(PlotError("no completed finite data to fit"));
        }
        for r in [&mut x, &mut y] {
            let pad = ((r[1] - r[0]) * 0.08).max(0.5);
            r[0] -= pad;
            r[1] += pad;
        }
        self.contain_view(PlotView::new(x, y)?)
    }
    fn restart(&mut self) {
        for s in &mut self.series {
            if s.source.is_some() {
                s.job = None;
                s.sampling_elapsed = 0.0;
                s.status = PlotStatus::Sampling;
            }
        }
        self.start_jobs();
        self.dirty = true;
    }
    fn start_jobs(&mut self) {
        let r = self.plot_rect();
        if r.width() <= 0. || r.height() <= 0. {
            return;
        }
        let vis_span = self.view.x[1] - self.view.x[0];
        let overscan_pad = vis_span * 0.5;
        for s in &mut self.series {
            if s.source.is_none()
                || !s.visible
                || s.job.is_some()
                || !matches!(s.status, PlotStatus::Sampling)
            {
                continue;
            }
            let vis_x = if let Some(d) = s.domain {
                [self.view.x[0].max(d[0]), self.view.x[1].min(d[1])]
            } else {
                self.view.x
            };
            if vis_x[0] >= vis_x[1] {
                s.curve = Arc::new(SampledCurve::default());
                s.render_curve = Arc::new(SampledCurve::default());
                s.morph = None;
                s.source_changed = false;
                s.sampling_elapsed = 0.0;
                s.status = PlotStatus::Ready;
                continue;
            }
            // 左右各扩展 50% 屏宽过采样（受定义域与有限范围约束），平移/缩放时曲线边缘无缝衔接。
            let mut sample_x = [
                (self.view.x[0] - overscan_pad).max(-1e150),
                (self.view.x[1] + overscan_pad).min(1e150),
            ];
            if let Some(d) = s.domain {
                sample_x = [sample_x[0].max(d[0]), sample_x[1].min(d[1])];
            }
            if !sample_x[0].is_finite() || !sample_x[1].is_finite() || sample_x[0] >= sample_x[1] {
                sample_x = vis_x;
            }
            let sample_span = sample_x[1] - sample_x[0];
            let width_scale = if vis_span > 0. {
                (sample_span / vis_span).clamp(1.0, 2.5)
            } else {
                1.0
            };
            let config = SamplingConfig {
                x: sample_x,
                y: self.view.y,
                pixels: [r.width() as f64 * width_scale, r.height() as f64],
                ..Default::default()
            };
            match FunctionSampler::new(config) {
                Ok(job) => {
                    s.job = Some(job);
                    s.status = PlotStatus::Sampling;
                }
                Err(e) => s.status = PlotStatus::Error(e.to_string()),
            }
        }
    }
    /// Bound the number of trusted callback calls per update. All active curves share this slice.
    pub fn set_evaluation_slice(&mut self, calls: usize) -> Result<(), PlotError> {
        if !(1..=4096).contains(&calls) {
            return Err(PlotError("invalid evaluation slice"));
        }
        self.evaluation_slice = calls;
        Ok(())
    }
    pub fn advance_sampling(&mut self) -> usize {
        let mut count = 0;
        let y_span = (self.view.y[1] - self.view.y[0]).abs();
        let curve_transition = self.curve_transition;
        let view_x = self.view.x;
        for s in &mut self.series {
            while count < self.evaluation_slice && s.visible {
                let Some(job) = s.job.as_mut() else {
                    break;
                };
                if let Some(x) = job.next_x() {
                    let Some(f) = &s.source else {
                        break;
                    };
                    count += 1;
                    if let Err(e) = job.submit(f(x)) {
                        s.job = None;
                        s.curve = Arc::new(SampledCurve::default());
                        s.render_curve = Arc::new(SampledCurve::default());
                        s.morph = None;
                        s.source_changed = false;
                        s.sampling_elapsed = 0.0;
                        s.status = PlotStatus::Error(e.to_string());
                        break;
                    }
                } else if let Some(job) = s.job.take() {
                    let full_curve = Arc::new(job.finish().expect("finished sampler"));
                    let vis_x = if let Some(d) = s.domain {
                        [view_x[0].max(d[0]), view_x[1].min(d[1])]
                    } else {
                        view_x
                    };
                    let visible_curve =
                        Arc::new(morph::filter_curve_to_x_range(&full_curve, vis_x));
                    if curve_transition
                        && s.source_changed
                        && !s.render_curve.segments.is_empty()
                        && !full_curve.segments.is_empty()
                    {
                        // 始终从纯净的 render_curve 出发做形变过渡，绝不递归烘焙半过渡曲线。
                        let _ = y_span;
                        s.morph = Some(morph::CurveMorph::new(s.render_curve.clone(), 13.0));
                    }
                    s.source_changed = false;
                    s.sampling_elapsed = 0.0;
                    s.status = if full_curve.limited {
                        PlotStatus::Limited
                    } else {
                        PlotStatus::Ready
                    };
                    s.curve = visible_curve;
                    s.render_curve = full_curve;
                    self.dirty = true;
                    break;
                } else {
                    break;
                }
            }
        }
        count
    }
    fn pan_candidate(&self, mut v: PlotView, delta: Vec2) -> Result<PlotView, PlotError> {
        if !finite(delta) {
            return Err(PlotError("invalid pan delta"));
        }
        let r = self.plot_rect();
        if r.width() <= 0. || r.height() <= 0. {
            return Ok(v);
        }
        let dx = if self.pan_axes.x() {
            -(delta.x as f64) / r.width() as f64 * (v.x[1] - v.x[0])
        } else {
            0.
        };
        let dy = if self.pan_axes.y() {
            (delta.y as f64) / r.height() as f64 * (v.y[1] - v.y[0])
        } else {
            0.
        };
        v.x = [v.x[0] + dx, v.x[1] + dx];
        v.y = [v.y[0] + dy, v.y[1] + dy];
        v.validate()?;
        Ok(v)
    }
    pub fn pan_pixels(&mut self, delta: Vec2) -> Result<bool, PlotError> {
        self.request_view(self.pan_candidate(self.view, delta)?)
    }
    pub fn zoom_at(&mut self, factor: f64, anchor: Vec2) -> Result<bool, PlotError> {
        if !factor.is_finite() || factor <= 0. {
            return Err(PlotError("invalid zoom factor"));
        }
        let Some(p) = self.screen_to_world(anchor) else {
            return Ok(false);
        };
        let mut v = self.view;
        for (r, at, enabled) in [
            (&mut v.x, p.x, self.zoom_axes.x()),
            (&mut v.y, p.y, self.zoom_axes.y()),
        ] {
            if enabled {
                *r = clamp_zoom_range(*r, at, factor);
            }
        }
        self.request_view(v)
    }
    fn request_view(&mut self, v: PlotView) -> Result<bool, PlotError> {
        let v = self.normalized_view(v)?;
        if v == self.view {
            return Ok(false);
        }
        if self.mode == PlotViewMode::Controlled {
            self.pending_view = Some(v);
            self.dirty = true;
            Ok(true)
        } else {
            self.install_view(v)
        }
    }
    pub fn take_view_request(&mut self) -> Option<PlotView> {
        self.notify_view = false;
        self.pending_view.take()
    }
    fn emit_view(&self, ctx: &mut EventContext<'_>, _v: PlotView) {
        ctx.emit_action(UiActionKind::ViewChanged);
        ctx.request_paint();
    }
    fn point_at(&self, cursor: Vec2) -> Option<(&str, PlotPoint)> {
        let rect = self.plot_rect();
        // The last painted handle wins only when distances tie.
        self.annotations
            .iter()
            .rev()
            .filter_map(|annotation| {
                let PlotAnnotation::Point {
                    position, label, ..
                } = annotation
                else {
                    return None;
                };
                let (id, _) = drag_label(label)?;
                let screen = self.world_to_screen(*position)?;
                let distance = (screen - cursor).length_squared();
                (contains(rect, screen) && distance <= 12. * 12.)
                    .then_some((distance, id, *position))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id, start)| (id, start))
    }
    fn cancel(&mut self, ctx: &mut EventContext<'_>) {
        if let Some(d) = self.drag.take() {
            if let Some(mut point) = d.point {
                point.request(ctx, point.start);
                ctx.set_cursor_icon(CursorIcon::Default);
            } else if self.mode == PlotViewMode::Autonomous {
                let _ = self.install_view(d.initial);
            }
            self.pending_view = None;
            ctx.release_pointer();
            ctx.emit_action(UiActionKind::Cancelled);
            ctx.request_paint();
            ctx.stop_propagation();
        }
    }
}
const MIN_PLOT_ZOOM_SPAN: f64 = 1e-6;
const MAX_PLOT_ZOOM_SPAN: f64 = 1e6;

fn clamp_zoom_range(range: [f64; 2], anchor: f64, factor: f64) -> [f64; 2] {
    let old_span = (range[1] - range[0]).abs();
    if !old_span.is_finite() || old_span <= 0.0 || !factor.is_finite() || factor <= 0.0 {
        return range;
    }
    let desired_span = (old_span / factor).clamp(MIN_PLOT_ZOOM_SPAN, MAX_PLOT_ZOOM_SPAN);
    let eff_factor = old_span / desired_span;
    [
        anchor + (range[0] - anchor) / eff_factor,
        anchor + (range[1] - anchor) / eff_factor,
    ]
}

use crate::support::{finite_point as finite, rect_contains as contains};

mod morph;
mod paint;

mod declarative;
pub(crate) use declarative::register as register_declarative;
