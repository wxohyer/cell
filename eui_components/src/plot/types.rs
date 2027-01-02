use super::*;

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
    pub(super) fn x(self) -> bool {
        matches!(self, Self::X | Self::Both)
    }
    pub(super) fn y(self) -> bool {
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
pub(super) struct Series {
    pub(super) key: String,
    pub(super) label: String,
    pub(super) color: Color32,
    pub(super) visible: bool,
    pub(super) stroke_width: Option<f32>,
    pub(super) line_style: PlotLineStyle,
    pub(super) source: Option<Rc<dyn Fn(f64) -> Sample>>,
    pub(super) domain: Option<[f64; 2]>,
    pub(super) curve: Arc<SampledCurve>,
    /// 带左右各 50% 屏宽过采样（Overscan）的渲染与探针曲线缓存，拖动/缩放时消除边缘裁剪。
    pub(super) render_curve: Arc<SampledCurve>,
    /// 函数源或快照替换时的平滑形变过渡状态（临界阻尼弹簧）。
    pub(super) morph: Option<morph::CurveMorph>,
    /// 本次采样是否由数据源/参数变更引起（区别于纯平移/缩放视口变化）。
    pub(super) source_changed: bool,
    /// 上一次替换数据源的时钟时刻（用于区分“离散切预设”与“高频连续拖滑杆”）。
    pub(super) last_source_replace: Option<f64>,
    /// 上一次写入快照时的视口修订号（用于区分纯平移/缩放重采与参数变更，避免平移触发形变弹簧）。
    pub(super) last_view_revision: u64,
    /// 处于 Sampling 状态的累计时长（秒），仅长时间卡顿时才给极克制的提示。
    pub(super) sampling_elapsed: f32,
    pub(super) job: Option<FunctionSampler>,
    pub(super) status: PlotStatus,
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
pub(super) struct TraceSeries {
    pub(super) key: String,
    pub(super) color: Color32,
    pub(super) curve: Arc<SampledCurve>,
}
/// Only points opt in. The ID is independent of the user-facing caption.
pub(super) fn drag_label(label: &str) -> Option<(&str, &str)> {
    let rest = label.strip_prefix("@drag:")?;
    let (id, caption) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    (!id.is_empty()).then_some((id, caption.trim_start()))
}

pub(super) struct GrabbedPoint {
    pub(super) id: String,
    pub(super) start: PlotPoint,
    pub(super) last: PlotPoint,
    pub(super) rect: Rect,
}
impl GrabbedPoint {
    pub(super) fn request(&mut self, ctx: &mut EventContext<'_>, point: PlotPoint) {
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
pub(super) struct Drag {
    pub(super) origin: Vec2,
    pub(super) initial: PlotView,
    pub(super) button: PointerButton,
    pub(super) point: Option<GrabbedPoint>,
}
/// 临界阻尼弹簧视口动画状态：在 (cx, cy, ln_hx, ln_hy) 对数尺度空间中积分，
/// 缩放过程保持几何均匀，且中途改目标时保留速度以平滑折返。
pub(super) struct ViewSpring {
    pub(super) target: PlotView,
    pub(super) omega: f64,
    pub(super) vel: [f64; 4],
}
pub(super) fn view_to_log_state(v: PlotView) -> [f64; 4] {
    let cx = 0.5 * (v.x[0] + v.x[1]);
    let cy = 0.5 * (v.y[0] + v.y[1]);
    let hx = (0.5 * (v.x[1] - v.x[0])).max(1e-12);
    let hy = (0.5 * (v.y[1] - v.y[0])).max(1e-12);
    [cx, cy, hx.ln(), hy.ln()]
}
pub(super) fn log_state_to_view(s: [f64; 4]) -> Result<PlotView, PlotError> {
    let hx = s[2].exp();
    let hy = s[3].exp();
    PlotView::new([s[0] - hx, s[0] + hx], [s[1] - hy, s[1] + hy])
}
