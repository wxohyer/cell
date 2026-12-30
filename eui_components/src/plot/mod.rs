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

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlotView {
    pub x: [f64; 2],
    pub y: [f64; 2],
}
impl Default for PlotView {
    fn default() -> Self {
        Self {
            x: [-10., 10.],
            y: [-6., 6.],
        }
    }
}
impl PlotView {
    pub fn new(x: [f64; 2], y: [f64; 2]) -> Result<Self, PlotError> {
        let v = Self { x, y };
        v.validate()?;
        Ok(v)
    }
    pub fn validate(self) -> Result<(), PlotError> {
        for r in [self.x, self.y] {
            if !r.iter().all(|v| v.is_finite() && v.abs() <= 1e150)
                || r[0] >= r[1]
                || !(1e-12..=1e150).contains(&(r[1] - r[0]))
            {
                return Err(PlotError("invalid finite increasing range or span"));
            }
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlotAxes {
    None,
    X,
    Y,
    #[default]
    Both,
}
impl PlotAxes {
    fn x(self) -> bool {
        matches!(self, Self::X | Self::Both)
    }
    fn y(self) -> bool {
        matches!(self, Self::Y | Self::Both)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlotViewMode {
    #[default]
    Autonomous,
    Controlled,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlotAspect {
    #[default]
    Independent,
    EqualUnits,
}
/// Position of tick marks and labels; presentation only, independent of the view owner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlotTickPlacement {
    Axes,
    #[default]
    Frame,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlotError(pub &'static str);
impl std::fmt::Display for PlotError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for PlotError {}
#[derive(Clone, Debug)]
pub struct PlotStyle {
    pub background: Color32,
    pub grid: Color32,
    pub axis: Color32,
    pub text: Color32,
    pub curve_width: f32,
}
impl Default for PlotStyle {
    /// 与深色主题令牌对齐的默认值：网格退后、坐标轴只深一档、曲线 2.5px。
    /// 运行时主题经 `apply_theme` 覆盖，浅色主题走同一套派生规则。
    fn default() -> Self {
        Self {
            background: Color32::from_rgb(0x21, 0x25, 0x2c),
            grid: Color32::from_rgb(0x39, 0x3f, 0x4a).with_alpha(72),
            axis: Color32::from_rgb(0xa7, 0xb2, 0xc2).with_alpha(180),
            text: Color32::from_rgb(0xe8, 0xed, 0xf5),
            curve_width: 2.5,
        }
    }
}
pub use declarative::parse_annotations as parse_annotations_attr;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlotLineStyle {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlotAnnotation {
    Point {
        position: PlotPoint,
        label: String,
        color: Color32,
    },
    Vertical {
        x: f64,
        label: String,
        color: Color32,
    },
    Horizontal {
        y: f64,
        label: String,
        color: Color32,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub enum PlotStatus {
    Ready,
    AwaitingRuntime,
    Sampling,
    Limited,
    Error(String),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlotConfiguration {
    pub view: PlotView,
    pub pan: PlotAxes,
    pub zoom: PlotAxes,
    pub aspect: PlotAspect,
}
impl PlotConfiguration {
    /// Pure declaration parsing shared with author validation and factories.
    pub fn from_element(element: &eui::UiElement) -> Result<Self, eui::DeclarativeError> {
        declarative::configuration(element)
    }
}
struct Series {
    key: String,
    label: String,
    color: Color32,
    visible: bool,
    stroke_width: Option<f32>,
    line_style: PlotLineStyle,
    source: Option<Rc<dyn Fn(f64) -> Sample>>,
    domain: Option<[f64; 2]>,
    curve: Arc<SampledCurve>,
    /// 带左右各 50% 屏宽过采样（Overscan）的渲染与探针曲线缓存，拖动/缩放时消除边缘裁剪。
    render_curve: Arc<SampledCurve>,
    /// 函数源或快照替换时的平滑形变过渡状态（临界阻尼弹簧）。
    morph: Option<morph::CurveMorph>,
    /// 本次采样是否由数据源/参数变更引起（区别于纯平移/缩放视口变化）。
    source_changed: bool,
    /// 上一次替换数据源的时钟时刻（用于区分“离散切预设”与“高频连续拖滑杆”）。
    last_source_replace: Option<f64>,
    /// 上一次写入快照时的视口修订号（用于区分纯平移/缩放重采与参数变更，避免平移触发形变弹簧）。
    last_view_revision: u64,
    /// 处于 Sampling 状态的累计时长（秒），仅长时间卡顿时才给极克制的提示。
    sampling_elapsed: f32,
    job: Option<FunctionSampler>,
    status: PlotStatus,
}
impl Series {
    pub(super) fn display_curve(&self, y_span: f64) -> std::borrow::Cow<'_, SampledCurve> {
        if let Some(morph) = &self.morph {
            std::borrow::Cow::Owned(morph::interpolate_curve(
                &morph.from,
                &self.render_curve,
                morph.progress,
                y_span,
            ))
        } else {
            std::borrow::Cow::Borrowed(self.render_curve.as_ref())
        }
    }
}
struct TraceSeries {
    key: String,
    color: Color32,
    curve: Arc<SampledCurve>,
}
/// Only points opt in. The ID is independent of the user-facing caption.
fn drag_label(label: &str) -> Option<(&str, &str)> {
    let rest = label.strip_prefix("@drag:")?;
    let (id, caption) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    (!id.is_empty()).then_some((id, caption.trim_start()))
}

struct GrabbedPoint {
    id: String,
    start: PlotPoint,
    last: PlotPoint,
    rect: Rect,
}
impl GrabbedPoint {
    fn request(&mut self, ctx: &mut EventContext<'_>, point: PlotPoint) {
        if point == self.last || !point.x.is_finite() || !point.y.is_finite() {
            return;
        }
        self.last = point;
        ctx.emit_action_value(
            UiActionKind::Moved,
            UiActionValue::Property {
                key: self.id.clone(),
                value: UiPropertyValue::Vector2([point.x, point.y]),
            },
        );
    }
}
struct Drag {
    origin: Vec2,
    initial: PlotView,
    button: PointerButton,
    point: Option<GrabbedPoint>,
}
/// 临界阻尼弹簧视口动画状态：在 (cx, cy, ln_hx, ln_hy) 对数尺度空间中积分，
/// 缩放过程保持几何均匀，且中途改目标时保留速度以平滑折返。
struct ViewSpring {
    target: PlotView,
    omega: f64,
    vel: [f64; 4],
}
fn view_to_log_state(v: PlotView) -> [f64; 4] {
    let cx = 0.5 * (v.x[0] + v.x[1]);
    let cy = 0.5 * (v.y[0] + v.y[1]);
    let hx = (0.5 * (v.x[1] - v.x[0])).max(1e-12);
    let hy = (0.5 * (v.y[1] - v.y[0])).max(1e-12);
    [cx, cy, hx.ln(), hy.ln()]
}
fn log_state_to_view(s: [f64; 4]) -> Result<PlotView, PlotError> {
    let hx = s[2].exp();
    let hy = s[3].exp();
    PlotView::new([s[0] - hx, s[0] + hx], [s[1] - hy, s[1] + hy])
}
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
        if let Some(w) = stroke_width {
            if !w.is_finite() || !(0.5..=12.).contains(&w) {
                return Err(PlotError("invalid curve width"));
            }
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

fn finite(p: Vec2) -> bool {
    p.x.is_finite() && p.y.is_finite()
}
fn contains(r: Rect, p: Vec2) -> bool {
    p.x >= r.min.x && p.x <= r.max.x && p.y >= r.min.y && p.y <= r.max.y
}
impl Widget for Plot {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(640., 400.)
    }
    fn measure(&self, c: LayoutConstraints) -> Vec2 {
        c.constrain(self.preferred_size())
    }
    fn layout(&mut self, o: Vec2, s: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(o, o + s));
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
    }
    fn apply_theme(&mut self, t: &eui::Theme) {
        // 设计语言：安静网格（border 低 alpha）、坐标轴用 muted 只深一档，
        // 曲线与关键点说话；强调色与圆角直接取主题令牌。
        self.style.background = t.palette.surface;
        self.style.text = t.palette.text;
        self.style.grid = t.palette.border.with_alpha(72);
        self.style.axis = t.palette.muted.with_alpha(180);
        self.accent = t.palette.accent;
        self.corner_radius = t.metrics.overlay_corner_radius;
        self.dirty = true;
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, e: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        match &e.kind {
            UiEventKind::Frame { delta_seconds } => {
                let dt = if delta_seconds.is_finite() {
                    delta_seconds.clamp(0.0, 0.05)
                } else {
                    0.0
                };
                self.clock_seconds += dt as f64;
                if self.step_view_spring(dt as f64) {
                    self.notify_view = true;
                    ctx.request_paint();
                }
                self.advance_sampling();
                let mut anim_dirty = false;
                for s in &mut self.series {
                    if !s.visible {
                        continue;
                    }
                    if matches!(s.status, PlotStatus::Sampling) {
                        let prev_slow = s.sampling_elapsed >= 0.35;
                        s.sampling_elapsed += dt;
                        if !prev_slow && s.sampling_elapsed >= 0.35 {
                            anim_dirty = true;
                        }
                    } else {
                        s.sampling_elapsed = 0.0;
                    }
                    if let Some(morph) = &mut s.morph {
                        anim_dirty = true;
                        if !morph.step(dt) {
                            s.morph = None;
                        }
                    }
                }
                if anim_dirty {
                    self.dirty = true;
                    ctx.request_paint();
                }
                if std::mem::take(&mut self.notify_view) {
                    ctx.emit_action(UiActionKind::ViewChanged);
                }
            }
            UiEventKind::Pointer(p)
                if !finite(p.position) || p.kind == PointerEventKind::Cancel =>
            {
                self.cancel(ctx)
            }
            UiEventKind::Pointer(p) => match p.kind {
                PointerEventKind::Down if contains(self.plot_rect(), p.position) => {
                    if p.button == PointerButton::Primary
                        && let Some(btn_idx) = self.overlay_button_at(p.position)
                    {
                        let rect = self.plot_rect();
                        let center = (rect.min + rect.max) * 0.5;
                        let changed = match btn_idx {
                            0 => self.animate_zoom_at(1.25, center, 14.0),
                            1 => self.animate_zoom_at(0.8, center, 14.0),
                            _ => self.animate_reset_view(),
                        };
                        if changed == Ok(true) {
                            ctx.request_paint();
                            if self.mode == PlotViewMode::Controlled {
                                self.emit_view(ctx, self.pending_view.unwrap_or(self.view));
                            }
                        }
                        ctx.request_focus();
                        ctx.stop_propagation();
                        return;
                    }
                    if self.drag.is_none() {
                        let point = if p.button == PointerButton::Primary {
                            self.point_at(p.position).map(|(id, start)| GrabbedPoint {
                                id: id.to_owned(),
                                start,
                                last: start,
                                rect: self.plot_rect(),
                            })
                        } else {
                            None
                        };
                        if point.is_none() && self.pan_axes == PlotAxes::None {
                            return;
                        }
                        // 双击画布平滑复位视口（对齐原型：双击复位）。
                        if p.button == PointerButton::Primary && point.is_none() {
                            if let Some((t0, pos0)) = self.last_click
                                && (self.clock_seconds - t0) <= 0.35
                                && (p.position - pos0).length() <= 6.0
                            {
                                self.last_click = None;
                                if self.animate_reset_view() == Ok(true) {
                                    ctx.request_paint();
                                    if self.mode == PlotViewMode::Controlled {
                                        self.emit_view(ctx, self.pending_view.unwrap_or(self.view));
                                    }
                                }
                                ctx.request_focus();
                                ctx.stop_propagation();
                                return;
                            }
                            self.last_click = Some((self.clock_seconds, p.position));
                        }
                        ctx.set_cursor_icon(CursorIcon::Grabbing);
                        self.drag = Some(Drag {
                            origin: p.position,
                            initial: self.view,
                            button: p.button,
                            point,
                        });
                        self.hover = None;
                        ctx.request_paint();
                        ctx.capture_pointer();
                        ctx.request_focus();
                        ctx.emit_action(UiActionKind::Pressed);
                    }
                    ctx.stop_propagation();
                }
                PointerEventKind::Move | PointerEventKind::Up
                    if let Some(mut d) = self.drag.take() =>
                {
                    if p.kind == PointerEventKind::Up && p.button != d.button {
                        self.drag = Some(d);
                        ctx.stop_propagation();
                        return;
                    }
                    if let Some(point) = &mut d.point {
                        if p.kind == PointerEventKind::Move {
                            ctx.set_cursor_icon(CursorIcon::Grabbing);
                        }
                        if d.initial != self.view || point.rect != self.plot_rect() {
                            self.drag = Some(d);
                            self.cancel(ctx);
                            return;
                        }
                        // Keep the initial grab offset even as the host replaces annotations.
                        if let (Some(start), Some(current)) = (
                            self.screen_to_world(d.origin),
                            self.screen_to_world(p.position),
                        ) {
                            point.request(
                                ctx,
                                PlotPoint::new(
                                    (point.start.x + (current.x - start.x))
                                        .clamp(self.view.x[0], self.view.x[1]),
                                    (point.start.y + (current.y - start.y))
                                        .clamp(self.view.y[0], self.view.y[1]),
                                ),
                            );
                        }
                    } else {
                        if p.kind == PointerEventKind::Move {
                            ctx.set_cursor_icon(CursorIcon::Grabbing);
                        }
                        let changed = self
                            .pan_candidate(d.initial, p.position - d.origin)
                            .and_then(|v| self.request_view(v));
                        let candidate = self.pending_view.unwrap_or(self.view);
                        if changed == Ok(true) {
                            self.emit_view(ctx, candidate);
                        }
                    }
                    if p.kind == PointerEventKind::Up {
                        if contains(self.plot_rect(), p.position) {
                            ctx.set_cursor_icon(CursorIcon::Crosshair);
                        } else {
                            ctx.set_cursor_icon(CursorIcon::Default);
                        }
                        ctx.release_pointer();
                        ctx.emit_action(UiActionKind::Released);
                        ctx.request_paint();
                    } else {
                        self.drag = Some(d);
                    }
                    ctx.stop_propagation();
                }
                PointerEventKind::Move if contains(self.plot_rect(), p.position) => {
                    if let Some(btn_idx) = self.overlay_button_at(p.position) {
                        ctx.set_cursor_icon(CursorIcon::Pointer);
                        self.hovered_overlay = Some(btn_idx);
                        self.hover = None;
                    } else {
                        self.hovered_overlay = None;
                        if self.point_at(p.position).is_some() {
                            ctx.set_cursor_icon(CursorIcon::Pointer);
                        } else {
                            ctx.set_cursor_icon(CursorIcon::Crosshair);
                        }
                        self.hover = Some(p.position);
                    }
                    self.dirty = true;
                    ctx.request_paint();
                }
                PointerEventKind::Leave => {
                    ctx.set_cursor_icon(CursorIcon::Default);
                    self.hover = None;
                    self.hovered_overlay = None;
                    self.dirty = true;
                    ctx.request_paint();
                }
                _ => {}
            },
            UiEventKind::Zoom { position, factor } if self.accepts_wheel_input_at(*position) => {
                let changed = if self.mode == PlotViewMode::Autonomous {
                    self.animate_zoom_at(*factor, *position, 18.0)
                } else {
                    self.zoom_at(*factor, *position)
                };
                if changed == Ok(true) {
                    ctx.request_paint();
                    if self.mode == PlotViewMode::Controlled {
                        self.emit_view(ctx, self.pending_view.unwrap_or(self.view));
                    }
                }
                ctx.stop_propagation();
            }
            UiEventKind::Wheel(w) if self.accepts_wheel_input_at(w.position) && finite(w.delta) => {
                let factor = (-w.delta.y as f64 * 0.002).clamp(-2., 2.).exp();
                let changed = if self.mode == PlotViewMode::Autonomous {
                    self.animate_zoom_at(factor, w.position, 18.0)
                } else {
                    self.zoom_at(factor, w.position)
                };
                if changed == Ok(true) {
                    ctx.request_paint();
                    if self.mode == PlotViewMode::Controlled {
                        self.emit_view(ctx, self.pending_view.unwrap_or(self.view));
                    }
                }
                ctx.stop_propagation();
            }
            UiEventKind::Text(text)
                if ctx.is_focused() && matches!(text.text.as_str(), "+" | "=" | "-") =>
            {
                let factor = if text.text == "-" { 0.8 } else { 1.25 };
                let rect = self.plot_rect();
                let center = (rect.min + rect.max) * 0.5;
                let changed = if self.mode == PlotViewMode::Autonomous {
                    self.animate_zoom_at(factor, center, 16.0)
                } else {
                    self.zoom_at(factor, center)
                };
                if changed == Ok(true) {
                    ctx.request_paint();
                    if self.mode == PlotViewMode::Controlled {
                        self.emit_view(ctx, self.pending_view.unwrap_or(self.view));
                    }
                }
                ctx.stop_propagation();
            }
            UiEventKind::Key(k) if ctx.is_focused() => {
                let d = match k.key {
                    UiKey::ArrowLeft => Some(Vec2::new(32., 0.)),
                    UiKey::ArrowRight => Some(Vec2::new(-32., 0.)),
                    UiKey::ArrowUp => Some(Vec2::new(0., 32.)),
                    UiKey::ArrowDown => Some(Vec2::new(0., -32.)),
                    _ => None,
                };
                let changed =
                    if let Some(d) = d {
                        self.pan_pixels(d)
                    } else {
                        match k.key {
                            UiKey::Escape => {
                                self.cancel(ctx);
                                return;
                            }
                            UiKey::Home => {
                                let v = self.initial;
                                self.request_view(v)
                            }
                            UiKey::PageUp => self
                                .zoom_at(1.25, (self.plot_rect().min + self.plot_rect().max) * 0.5),
                            UiKey::PageDown => self
                                .zoom_at(0.8, (self.plot_rect().min + self.plot_rect().max) * 0.5),
                            _ => return,
                        }
                    };
                if changed == Ok(true) {
                    self.emit_view(ctx, self.pending_view.unwrap_or(self.view));
                }
                ctx.stop_propagation();
            }
            UiEventKind::Focus(f) if f.kind == UiFocusEventKind::Out => self.cancel(ctx),
            _ => {}
        }
    }
    fn render(&self, r: &mut Renderer) {
        self.paint(r);
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            focus_policy: FocusPolicy::Strong,
            escape_cancels_pointer_capture: true,
            layout_support: LayoutSupport::Slot,
            needs_frame: self.notify_view
                || self.view_spring.is_some()
                || self
                    .series
                    .iter()
                    .any(|s| s.visible && (s.job.is_some() || s.morph.is_some())),
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::BoundedSemanticsWidget for Plot {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            label: Some("函数曲线图".into()),
            description: Some(format!(
                "x {} 到 {}，y {} 到 {}。拖动平移，滚轮缩放；方向键平移，Page Up/Down缩放，Home复位。",
                self.view.x[0], self.view.x[1], self.view.y[0], self.view.y[1]
            )),
            ..Default::default()
        }
    }
}

impl eui::WidgetSurface for Plot {
    fn measure_with(&self, i: MeasureInput) -> Vec2 {
        i.constraints.constrain(Vec2::new(
            i.known_outer_size[0].unwrap_or(640.),
            i.known_outer_size[1].unwrap_or(400.),
        ))
    }
    fn arrange_in_slot(&mut self, r: Rect) {
        if self.bounds != r {
            let old_rect = self.plot_rect();
            let size_changed = self.bounds.size() != r.size();
            self.bounds = r;
            if size_changed {
                if self.aspect == PlotAspect::EqualUnits {
                    let new_rect = self.plot_rect();
                    let candidate = if old_rect.width() > 0. && old_rect.height() > 0. {
                        let pixels = if self.mode == PlotViewMode::Controlled {
                            self.accepted_pixels.unwrap_or(old_rect.size())
                        } else {
                            old_rect.size()
                        };
                        let scale = ((self.view.x[1] - self.view.x[0]) / pixels.x as f64)
                            .max((self.view.y[1] - self.view.y[0]) / pixels.y as f64);
                        let cx = self.view.x[0] * 0.5 + self.view.x[1] * 0.5;
                        let cy = self.view.y[0] * 0.5 + self.view.y[1] * 0.5;
                        PlotView::new(
                            [
                                cx - scale * new_rect.width() as f64 * 0.5,
                                cx + scale * new_rect.width() as f64 * 0.5,
                            ],
                            [
                                cy - scale * new_rect.height() as f64 * 0.5,
                                cy + scale * new_rect.height() as f64 * 0.5,
                            ],
                        )
                    } else {
                        self.normalized_view(self.view)
                    };
                    if let Ok(view) = candidate {
                        if self.mode == PlotViewMode::Controlled {
                            if view != self.view {
                                self.pending_view = Some(view);
                                self.notify_view = true;
                            }
                        } else {
                            let _ = self.install_view(view);
                        }
                    }
                }
                self.restart();
            }
            self.dirty = true;
        }
    }
    fn accepts_wheel_input(&self) -> bool {
        self.zoom_axes != PlotAxes::None
    }
    fn accepts_wheel_input_at(&self, p: Vec2) -> bool {
        self.accepts_wheel_input() && contains(self.plot_rect(), p)
    }
}
mod morph;
mod paint;

mod declarative;
pub(crate) use declarative::register as register_declarative;
