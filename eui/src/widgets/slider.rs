//! 可复用的单值／区间滑块。指针租约、键盘编辑和浮层共用 EUI 路由边界；
//! 视觉过渡不对实际数值插值。
use super::{
    UiAction, UiActionKind, UiActionValue,
    visual::{lerp_color, multiply_alpha},
    widget::{
        EventState, SemanticsRole, Widget, WidgetId, WidgetInvalidation, WidgetSemantics,
        WidgetUpdate, estimate_text_size,
    },
};
use crate::geometry::rect_contains_non_empty as rect_contains;
use crate::{
    frame::Shadow,
    motion::{InteractionMotion, MotionTheme},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use std::cell::Cell;
use uuid::Uuid;

/// 滑块轨道方向，确定布局和输入映射的主轴。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SliderOrientation {
    #[default]
    Horizontal,
    Vertical,
}
/// 滑块数值提示的显示策略，不改变数值或编辑生命周期。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SliderTooltipVisibility {
    #[default]
    Auto,
    Always,
    Hidden,
}
/// 具名刻度值；可作为独立于步长网格的精确选择候选。
#[derive(Clone, Debug, PartialEq)]
pub struct SliderMark {
    pub value: f32,
    pub label: String,
}
impl SliderMark {
    /// 保存刻度值与标签；范围筛选、去重和预算在 Slider::set_marks 中执行。
    pub fn new(value: f32, label: impl Into<String>) -> Self {
        Self {
            value,
            label: label.into(),
        }
    }
}

/// 拥有单值／区间值、范围约束及指针／键盘编辑基线的滑块；确认与取消通过统一动作流交付宿主。
#[derive(Clone, Debug)]
pub struct Slider {
    id: WidgetId,
    value: f32,
    upper: f32,
    min: f32,
    max: f32,
    step: Option<f32>,
    range: bool,
    orientation: SliderOrientation,
    reverse: bool,
    included: bool,
    draggable_track: bool,
    dots: bool,
    marks_only: bool,
    marks: Vec<SliderMark>,
    mark_label_width: Cell<f32>,
    tooltip_visibility: SliderTooltipVisibility,
    tooltip_format: String,
    viewport: Rect,
    enabled: bool,
    style: SliderStyle,
    bounds: Rect,
    dragging: bool,
    dragging_track: bool,
    active_handle: usize,
    hover_handle: Option<usize>,
    drag_offset: f32,
    last_axis: f32,
    drag_origin: f32,
    default_value: Option<f32>,
    last_click_at: Option<web_time::Instant>,
    last_click_pos: Vec2,
    drag_alt_fine: bool,
    fine_anchor: Option<(f32, f32)>,
    baseline: [f32; 2],
    keyboard_key: Option<crate::UiKey>,
    hovered: bool,
    focus_visible: bool,
    motion: InteractionMotion,
    theme_style: Option<fn(&crate::Theme, &mut SliderStyle)>,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}
impl Slider {
    /// 创建默认主题管理的单值滑块；非有限边界回退后排序，初值为归一范围下限。
    pub fn new(min: f32, max: f32) -> Self {
        Self::themed(min, max, SliderStyle::from_theme(&Theme::default()), true)
    }
    /// 使用调用方完整拥有的显式样式构造控件，后续默认主题切换不覆盖该样式。
    pub fn with_style(min: f32, max: f32, style: SliderStyle) -> Self {
        Self::themed(min, max, style, false)
    }
    fn themed(min: f32, max: f32, style: SliderStyle, theme_managed: bool) -> Self {
        let a = if min.is_finite() { min } else { 0. };
        let b = if max.is_finite() { max } else { a };
        let (min, max) = (a.min(b), a.max(b));
        Self {
            id: Uuid::new_v4(),
            value: min,
            upper: max,
            min,
            max,
            step: None,
            range: false,
            orientation: SliderOrientation::Horizontal,
            reverse: false,
            included: true,
            draggable_track: false,
            dots: false,
            marks_only: false,
            marks: vec![],
            mark_label_width: Cell::new(0.),
            tooltip_visibility: SliderTooltipVisibility::Auto,
            tooltip_format: "{}".into(),
            viewport: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            enabled: true,
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dragging: false,
            dragging_track: false,
            active_handle: 0,
            hover_handle: None,
            drag_offset: 0.,
            last_axis: 0.,
            drag_origin: 0.,
            default_value: None,
            last_click_at: None,
            last_click_pos: Vec2::ZERO,
            drag_alt_fine: false,
            fine_anchor: None,
            baseline: [min, max],
            keyboard_key: None,
            hovered: false,
            focus_visible: false,
            motion: InteractionMotion::default(),
            theme_managed,
            theme_style: None,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }
    pub fn value(&self) -> f32 {
        self.value
    }
    /// Update the numeric domain without replacing the control. A changed domain ends
    /// an edit because the old pointer position no longer denotes the same value.
    pub fn set_bounds(&mut self, min: f32, max: f32) {
        if !min.is_finite() || !max.is_finite() || min > max || (min, max) == (self.min, self.max) {
            return;
        }
        self.cancel_edit();
        self.min = min;
        self.max = max;
        self.marks.retain(|mark| (min..=max).contains(&mark.value));
        self.value = self.quantize(self.value);
        self.upper = if self.range {
            self.quantize(self.upper).max(self.value)
        } else {
            max
        };
        self.baseline = self.values();
        self.layout_dirty = true;
    }
    /// 配置双击滑块或轨道时恢复的默认值；未配置时双击无副作用。
    pub fn with_default_value(mut self, value: f32) -> Self {
        self.set_default_value(Some(value));
        self
    }
    /// 设置或清除双击滑块恢复的默认值。
    pub fn set_default_value(&mut self, value: Option<f32>) {
        self.default_value = value
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(self.min, self.max));
    }
    /// 返回双击恢复默认值（若有）。
    pub fn default_value(&self) -> Option<f32> {
        self.default_value
    }
    /// 区间模式下返回当前有序端点，单值模式返回 None。
    pub fn range_values(&self) -> Option<[f32; 2]> {
        self.range.then_some([self.value, self.upper])
    }
    /// 按当前范围、步长和刻度规则归一化值；非有限输入保留当前值，不修改状态。
    pub fn normalize_value(&self, value: f32) -> f32 {
        if value.is_finite() {
            self.quantize(value)
        } else {
            self.value
        }
    }
    /// 宿主回显可能重放同一有序帧中的较早值，不会退役指针租约；
    /// 所有者退役编辑时须显式调用 `cancel_edit`。
    pub fn set_value(&mut self, value: f32) {
        let mut value = self.normalize_value(value);
        if self.range {
            value = value.min(self.upper);
        }
        if value != self.value {
            self.value = value;
            self.dirty = true;
        }
    }
    /// 静默切换单值／区间模式，变化时退役编辑并将上端重置为最大值，仅请求 Paint。
    pub fn set_range(&mut self, range: bool) {
        if self.range != range {
            self.cancel_edit();
            self.range = range;
            self.active_handle = 0;
            self.hover_handle = None;
            self.upper = self.max;
            self.dirty = true;
        }
    }
    /// 静默启用区间并对有限端点量化和排序；含非有限值时整体忽略，进入区间模式时退役编辑。
    pub fn set_range_values(&mut self, values: [f32; 2]) {
        if !values.iter().all(|v| v.is_finite()) {
            return;
        }
        if !self.range {
            self.cancel_edit();
            self.active_handle = 0;
            self.hover_handle = None;
        }
        let a = self.quantize(values[0]);
        let b = self.quantize(values[1]);
        let next = [a.min(b), a.max(b)];
        if !self.range || [self.value, self.upper] != next {
            self.range = true;
            self.value = next[0];
            self.upper = next[1];
            self.dirty = true;
        }
    }
    /// 静默设置正有限步长，其他值等同 None；变化退役编辑、重新量化两端并请求 Paint。
    pub fn set_step(&mut self, step: Option<f32>) {
        let step = step.filter(|s| s.is_finite() && *s > 0.);
        if self.step != step {
            self.cancel_edit();
            self.step = step;
            self.value = self.quantize(self.value);
            self.upper = self.quantize(self.upper);
            self.dirty = true;
        }
    }
    /// 切换轨道方向并退役编辑；主题管理样式交换期望宽高，变化请求 Layout。
    pub fn set_orientation(&mut self, value: SliderOrientation) {
        if self.orientation != value {
            self.cancel_edit();
            self.orientation = value;
            if self.theme_managed {
                self.style.preferred_size =
                    Vec2::new(self.style.preferred_size.y, self.style.preferred_size.x);
            }
            self.layout_dirty = true;
            self.dirty = true;
        }
    }
    /// 返回当前排列方向。
    pub fn orientation(&self) -> SliderOrientation {
        self.orientation
    }
    /// 切换数值与轨道方向的映射；变化退役编辑并请求 Paint。
    pub fn set_reverse(&mut self, value: bool) {
        if self.reverse != value {
            self.cancel_edit();
            self.reverse = value;
            self.dirty = true;
        }
    }
    /// 切换已选区间填充，变化只请求 Paint。
    pub fn set_included(&mut self, value: bool) {
        if self.included != value {
            self.included = value;
            self.dirty = true;
        }
    }
    /// 配置区间整段拖动能力，不启动或提交编辑。
    pub fn set_draggable_track(&mut self, value: bool) {
        self.draggable_track = value;
    }
    /// 切换离散点绘制，变化只请求 Paint。
    pub fn set_dots(&mut self, value: bool) {
        if self.dots != value {
            self.dots = value;
            self.dirty = true;
        }
    }
    /// 丢弃非有限或越界刻度，排序去重并限为 128 项，每标签最多 256 字符；变化退役编辑、量化值并请求 Layout。
    pub fn set_marks(&mut self, mut marks: Vec<SliderMark>) {
        marks.retain(|m| m.value.is_finite() && m.value >= self.min && m.value <= self.max);
        marks.sort_by(|a, b| a.value.total_cmp(&b.value));
        marks.dedup_by(|a, b| a.value == b.value);
        marks.truncate(128);
        for mark in &mut marks {
            mark.label = mark.label.chars().take(256).collect();
        }
        if self.marks == marks {
            return;
        }
        self.cancel_edit();
        self.mark_label_width.set(
            marks
                .iter()
                .map(|m| estimate_text_size(&m.label, self.style.mark_font_size).x)
                .fold(0.0_f32, f32::max),
        );
        self.marks = marks;
        self.value = self.quantize(self.value);
        self.upper = self.quantize(self.upper);
        self.dirty = true;
        self.layout_dirty = true;
    }
    /// 切换仅允许刻度值的模式；变化退役编辑、重新量化两端并请求 Paint。
    pub fn set_marks_only(&mut self, value: bool) {
        if self.marks_only != value {
            self.cancel_edit();
            self.marks_only = value;
            self.value = self.quantize(self.value);
            self.upper = self.quantize(self.upper);
            self.dirty = true;
        }
    }
    /// 设置数值提示策略；变化只请求 Paint，不改变当前编辑。
    pub fn set_tooltip_visibility(&mut self, value: SliderTooltipVisibility) {
        if self.tooltip_visibility != value {
            self.tooltip_visibility = value;
            self.dirty = true;
        }
    }
    /// 保存最多 256 字符的提示格式并请求 Paint，不改变数值。
    pub fn set_tooltip_format(&mut self, value: impl Into<String>) {
        self.tooltip_format = value.into().chars().take(256).collect();
        self.dirty = true;
    }
    /// 查询当前启用门禁。
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }
    /// 静默切换门禁；变化退役编辑并清除悬停和焦点视觉，不发出确认或取消 Action。
    pub fn set_enabled(&mut self, value: bool) {
        if self.enabled != value {
            self.cancel_edit();
            self.enabled = value;
            self.hovered = false;
            self.hover_handle = None;
            self.focus_visible = false;
            self.motion.snap_to(false, false, false);
            self.dirty = true;
        }
    }
    /// 静默退役指针／键盘编辑标志并请求 Paint；不回滚当前值，也不发出 EditCancelled。
    pub fn cancel_edit(&mut self) {
        self.dragging = false;
        self.dragging_track = false;
        self.keyboard_key = None;
        self.dirty = true;
    }
    /// 返回当前解析后的样式配置。
    pub fn style(&self) -> &SliderStyle {
        &self.style
    }
    theme_style_setter!(SliderStyle);

    /// 取得样式的可变引用，转为调用方完整拥有，退出默认主题及声明式管理；立即请求 Layout 和重绘。
    pub fn style_mut(&mut self) -> &mut SliderStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }
    fn values(&self) -> [f32; 2] {
        [self.value, self.upper]
    }
    fn normalized_value(&self, value: f32) -> f32 {
        if self.max <= self.min {
            0.
        } else {
            ((f64::from(value) - f64::from(self.min)) / (f64::from(self.max) - f64::from(self.min)))
                .clamp(0., 1.) as f32
        }
    }
    fn value_from_normalized(&self, t: f32) -> f32 {
        self.quantize(
            (f64::from(self.min)
                + (f64::from(self.max) - f64::from(self.min)) * f64::from(t.clamp(0., 1.)))
                as f32,
        )
    }
    fn stops(&self) -> Vec<f32> {
        let mut values = vec![self.min, self.max];
        values.extend(self.marks.iter().map(|m| m.value));
        values.sort_by(f32::total_cmp);
        values.dedup();
        values
    }
    fn quantize(&self, value: f32) -> f32 {
        if !value.is_finite() {
            return self.value;
        }
        let value = value.clamp(self.min, self.max);
        if self.marks_only {
            return self
                .stops()
                .into_iter()
                .min_by(|a, b| {
                    (f64::from(*a) - f64::from(value))
                        .abs()
                        .total_cmp(&(f64::from(*b) - f64::from(value)).abs())
                        .then_with(|| b.total_cmp(a))
                })
                .unwrap_or(self.min);
        }
        if value == self.min || value == self.max {
            return value;
        }
        if let Some(step) = self.step {
            // 以 f64 相对最小值计算，再转换回现有 f32 接口。
            let min = canonical(self.min);
            let step = canonical(step);
            let candidate = min + ((canonical(value) - min) / step).round() * step;
            let mut snapped = (candidate as f32).clamp(self.min, self.max);
            let distance = |v: f32| (canonical(v) - canonical(value)).abs();
            // 刻度标记即使不在步长网格上也是有效候选值。
            for mark in &self.marks {
                if distance(mark.value) < distance(snapped) {
                    snapped = mark.value;
                }
            }
            if distance(self.min) <= distance(snapped) {
                snapped = self.min;
            }
            if distance(self.max) <= distance(snapped) {
                snapped = self.max;
            }
            snapped
        } else {
            value
        }
    }
    fn track_rect(&self) -> Rect {
        let p = self.style.padding;
        let vertical = self.orientation == SliderOrientation::Vertical;
        let mark_space = if self.marks.is_empty() {
            0.0
        } else {
            self.style.mark_font_size * 1.3 + 4.0
        };
        let (lo, hi) = if vertical {
            (self.bounds.min.y + p.y, self.bounds.max.y - p.y)
        } else {
            (self.bounds.min.x + p.x, self.bounds.max.x - p.x)
        };
        let hi = hi.max(lo);
        let size = self.style.track_height.max(0.);
        if vertical {
            let labels = if self.marks.is_empty() {
                0.
            } else {
                self.mark_label_width.get() + 14.
            };
            let x = self.bounds.min.x + ((self.bounds.width() - labels).max(size) - size) * 0.5;
            Rect::from_min_max(Vec2::new(x, lo), Vec2::new(x + size, hi))
        } else {
            let available = (self.bounds.height() - mark_space).max(size);
            let y = self.bounds.min.y + (available - size) * 0.5;
            Rect::from_min_max(Vec2::new(lo, y), Vec2::new(hi, y + size))
        }
    }
    fn axis(&self, p: Vec2) -> f32 {
        if self.orientation == SliderOrientation::Vertical {
            p.y
        } else {
            p.x
        }
    }
    fn track_ends(&self) -> (f32, f32) {
        let r = self.track_rect();
        (self.axis(r.min), self.axis(r.max))
    }
    fn visual_t(&self, value: f32) -> f32 {
        let mut t = self.normalized_value(value);
        if (self.orientation == SliderOrientation::Vertical) ^ self.reverse {
            t = 1. - t;
        }
        t
    }
    fn center_for(&self, value: f32) -> Vec2 {
        let r = self.track_rect();
        let t = self.visual_t(value);
        if self.orientation == SliderOrientation::Vertical {
            Vec2::new((r.min.x + r.max.x) * 0.5, r.min.y + r.height() * t)
        } else {
            Vec2::new(r.min.x + r.width() * t, (r.min.y + r.max.y) * 0.5)
        }
    }
    fn handle_rect_at(&self, index: usize, animated: bool) -> Rect {
        let center = self.center_for(self.values()[index]);
        let mut half = self.style.handle_shape.half_extents();
        if animated {
            half *= 1. + (self.style.handle_hover_scale.max(1.) - 1.) * self.handle_activity(index);
        }
        Rect::from_center_size(center, half * 2.)
    }
    fn handle_activity(&self, index: usize) -> f32 {
        let hovered = if self.hover_handle == Some(index) {
            self.motion.hover()
        } else {
            0.
        };
        let pressed = if self.active_handle == index || self.dragging_track {
            self.motion.press().max(self.motion.focus())
        } else {
            0.
        };
        hovered.max(pressed)
    }
    fn hit_handle(&self, p: Vec2) -> Option<usize> {
        let mut indices = vec![0];
        if self.range {
            indices.push(1);
        }
        indices
            .into_iter()
            .filter(|i| {
                let r = self.handle_rect_at(*i, false);
                let half = r.size() * 0.5;
                let hit = Vec2::new(
                    half.x.max(self.style.handle_hit_size * 0.5),
                    half.y.max(self.style.handle_hit_size * 0.5),
                );
                rect_contains(
                    Rect::from_center_size(self.center_for(self.values()[*i]), hit * 2.),
                    p,
                )
            })
            .min_by(|a, b| {
                (self.axis(p) - self.axis(self.center_for(self.values()[*a])))
                    .abs()
                    .total_cmp(
                        &(self.axis(p) - self.axis(self.center_for(self.values()[*b]))).abs(),
                    )
                    .then_with(|| {
                        if *a == self.active_handle {
                            std::cmp::Ordering::Less
                        } else {
                            std::cmp::Ordering::Greater
                        }
                    })
            })
    }
    fn fill_rect(&self) -> Rect {
        let track = self.track_rect();
        let a = if self.range {
            self.center_for(self.value)
        } else {
            self.center_for(self.min)
        };
        let b = self.center_for(if self.range { self.upper } else { self.value });
        if self.orientation == SliderOrientation::Vertical {
            Rect::from_min_max(
                Vec2::new(track.min.x, a.y.min(b.y)),
                Vec2::new(track.max.x, a.y.max(b.y)),
            )
        } else {
            Rect::from_min_max(
                Vec2::new(a.x.min(b.x), track.min.y),
                Vec2::new(a.x.max(b.x), track.max.y),
            )
        }
    }
    fn set_layout_rect(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
        self.layout_dirty = false;
    }
    fn accept_handle_value_unquantized(&mut self, index: usize, raw: f32) -> bool {
        let mut next = raw.clamp(self.min, self.max);
        let target = if self.range && index == 1 {
            next = next.max(self.value);
            &mut self.upper
        } else {
            if self.range {
                next = next.min(self.upper);
            }
            &mut self.value
        };
        if (*target - next).abs() > f32::EPSILON {
            *target = next;
            self.dirty = true;
            true
        } else {
            false
        }
    }
    fn accept_handle_value(&mut self, index: usize, value: f32) -> bool {
        let mut value = self.normalize_value(value);
        if self.range {
            value = if index == 0 {
                value.min(self.upper)
            } else {
                value.max(self.value)
            };
        }
        let current = if index == 0 {
            &mut self.value
        } else {
            &mut self.upper
        };
        if *current != value {
            *current = value;
            self.dirty = true;
            true
        } else {
            false
        }
    }
    fn pointer_value(&self, axis: f32) -> f32 {
        let (lo, hi) = self.track_ends();
        let mut t = if hi > lo {
            ((axis - lo) / (hi - lo)).clamp(0., 1.)
        } else {
            0.
        };
        if (self.orientation == SliderOrientation::Vertical) ^ self.reverse {
            t = 1. - t;
        }
        self.value_from_normalized(t)
    }
    fn update_from_pointer(&mut self, p: Vec2) -> bool {
        if self.dragging_track {
            let (lo, hi) = self.track_ends();
            if hi <= lo {
                return false;
            }
            let direction = if (self.orientation == SliderOrientation::Vertical) ^ self.reverse {
                -1.
            } else {
                1.
            };
            let delta = f64::from((self.axis(p) - self.drag_origin) / (hi - lo))
                * (f64::from(self.max) - f64::from(self.min))
                * direction;
            if self.marks_only {
                let stops = self.stops();
                let span = canonical(self.baseline[1]) - canonical(self.baseline[0]);
                let wanted = canonical(self.baseline[0]) + delta;
                let candidate = stops
                    .iter()
                    .filter_map(|low| {
                        let upper = (canonical(*low) + span) as f32;
                        stops.contains(&upper).then_some([*low, upper])
                    })
                    .min_by(|a, b| {
                        (canonical(a[0]) - wanted)
                            .abs()
                            .total_cmp(&(canonical(b[0]) - wanted).abs())
                    });
                if let Some(pair) = candidate
                    && self.values() != pair
                {
                    self.value = pair[0];
                    self.upper = pair[1];
                    self.dirty = true;
                    return true;
                }
                return false;
            }
            let low = self.quantize((canonical(self.baseline[0]) + delta) as f32);
            let delta = (canonical(low) - canonical(self.baseline[0])).clamp(
                canonical(self.min) - canonical(self.baseline[0]),
                canonical(self.max) - canonical(self.baseline[1]),
            );
            let next = [
                (canonical(self.baseline[0]) + delta) as f32,
                (canonical(self.baseline[1]) + delta) as f32,
            ];
            if self.values() != next {
                self.value = next[0];
                self.upper = next[1];
                self.dirty = true;
                true
            } else {
                false
            }
        } else if self.drag_alt_fine {
            let (lo, hi) = self.track_ends();
            if hi <= lo {
                return false;
            }
            let axis = self.axis(p);
            let current = self.values()[self.active_handle];
            let (anchor_axis, anchor_val) = *self.fine_anchor.get_or_insert((axis, current));
            let direction = if (self.orientation == SliderOrientation::Vertical) ^ self.reverse {
                -1.0
            } else {
                1.0
            };
            let delta = ((axis - anchor_axis) / (hi - lo))
                * (self.max - self.min)
                * direction
                * 0.1;
            let next = (anchor_val + delta).clamp(self.min, self.max);
            self.accept_handle_value_unquantized(self.active_handle, next)
        } else {
            self.fine_anchor = None;
            self.accept_handle_value(
                self.active_handle,
                self.pointer_value(self.axis(p) - self.drag_offset),
            )
        }
    }
    pub fn update_interaction(&mut self, interaction: EventState) -> SliderResponse {
        let mut response = SliderResponse {
            value: self.value,
            ..Default::default()
        };
        if !self.enabled {
            return response;
        }
        if self.focus_visible != interaction.focus_visible {
            self.focus_visible = interaction.focus_visible;
            self.dirty = true;
        }
        if let Some(pointer) = interaction.pointer {
            let inside = rect_contains(self.bounds, pointer.position);
            let handle = self.hit_handle(pointer.position);
            if self.hovered != inside || self.hover_handle != handle {
                self.hovered = inside;
                self.hover_handle = handle;
                self.dirty = true;
            }
            if pointer.pressed
                && !self.dragging
                && self.keyboard_key.is_none()
                && inside
                && self.max > self.min
            {
                self.baseline = self.values();
                self.dragging = true;
                self.dragging_track = false;
                response.drag_started = true;
                let on_visible_handle = handle.is_some_and(|index| {
                    let rect = self.handle_rect_at(index, false);
                    let edge = self.style.handle_border_width.max(0.);
                    rect_contains(
                        Rect::from_min_max(
                            rect.min - Vec2::splat(edge),
                            rect.max + Vec2::splat(edge),
                        ),
                        pointer.position,
                    )
                });
                if let Some(index) = handle
                    && (!self.range || !self.draggable_track || on_visible_handle)
                {
                    self.active_handle = index;
                    self.drag_offset = self.axis(pointer.position)
                        - self.axis(self.center_for(self.values()[index]));
                } else if self.range
                    && self.draggable_track
                    && rect_contains(self.fill_rect_expanded(), pointer.position)
                {
                    self.dragging_track = true;
                    self.drag_origin = self.axis(pointer.position);
                    self.drag_offset = 0.;
                } else {
                    self.active_handle = if self.range
                        && (self.axis(pointer.position) - self.axis(self.center_for(self.upper)))
                            .abs()
                            < (self.axis(pointer.position) - self.axis(self.center_for(self.value)))
                                .abs()
                    {
                        1
                    } else {
                        0
                    };
                    self.drag_offset = 0.;
                }
                self.dirty = true;
            }
            if self.dragging {
                let axis = self.axis(pointer.position);
                // 滑块手柄 Down 时精确保留已接受值，只有沿轨道移动才重新映射；
                // 垂直于轨道的移动不能引入抖动。
                if (response.drag_started && (handle.is_none() || self.dragging_track))
                    || (!response.drag_started && axis != self.last_axis)
                {
                    response.changed = self.update_from_pointer(pointer.position);
                }
                self.last_axis = axis;
                if pointer.released {
                    self.dragging = false;
                    self.dragging_track = false;
                    response.drag_ended = true;
                    self.dirty = true;
                }
            }
        }
        response.value = self.value;
        response
    }
    fn fill_rect_expanded(&self) -> Rect {
        let r = self.fill_rect();
        if self.orientation == SliderOrientation::Vertical {
            Rect::from_min_max(r.min - Vec2::new(8., 0.), r.max + Vec2::new(8., 0.))
        } else {
            Rect::from_min_max(r.min - Vec2::new(0., 8.), r.max + Vec2::new(0., 8.))
        }
    }
    pub(crate) fn advance_motion(&mut self, delta: f32, theme: MotionTheme) {
        if self.motion.update(
            self.enabled && self.hovered,
            self.enabled && self.dragging,
            self.enabled && self.focus_visible,
            delta,
            theme,
        ) {
            self.dirty = true;
        }
    }
    fn action_value(&self) -> UiActionValue {
        if self.range {
            UiActionValue::Range {
                start: canonical(self.value),
                end: canonical(self.upper),
            }
        } else {
            UiActionValue::Number(canonical(self.value))
        }
    }
    fn emit(&self, output: &mut WidgetUpdate, kind: UiActionKind) {
        output
            .actions
            .push(UiAction::new(self.id, kind).with_value(self.action_value()));
    }
    fn finish(&mut self) -> WidgetUpdate {
        let mut output = WidgetUpdate::default();
        if self.dragging || self.keyboard_key.is_some() {
            self.cancel_edit();
            self.emit(&mut output, UiActionKind::Released);
            self.emit(&mut output, UiActionKind::Completed);
            self.emit(&mut output, UiActionKind::EditConfirmed);
        }
        output
    }
    /// 取消用户编辑并按编辑基线恢复值，返回生命周期 Action；与静默退役 cancel_edit 区分。
    fn cancel(&mut self) -> WidgetUpdate {
        let mut output = WidgetUpdate::default();
        if self.dragging || self.keyboard_key.is_some() {
            self.value = self.baseline[0];
            self.upper = self.baseline[1];
            self.cancel_edit();
            self.emit(&mut output, UiActionKind::EditCancelled);
        }
        output
    }
    fn key_value(&self, key: crate::UiKey, count: u32, shift: bool, alt: bool) -> Option<f32> {
        use crate::UiKey::*;
        let current = self.values()[self.active_handle];
        let amount = match key {
            ArrowRight | ArrowUp => 1.,
            ArrowLeft | ArrowDown => -1.,
            PageUp => 2.,
            PageDown => -2.,
            Home => return Some(self.min),
            End => return Some(self.max),
            _ => return None,
        };
        let direction =
            if self.reverse && matches!(key, ArrowRight | ArrowUp | ArrowLeft | ArrowDown) {
                -1.
            } else {
                1.
            };
        let mult = if alt {
            0.1
        } else if shift {
            10.
        } else {
            1.
        };
        let offset = amount * direction * f64::from(count.max(1)) * mult;
        if self.marks_only {
            let stops = self.stops();
            let index = stops.iter().position(|v| *v == current).unwrap_or(0) as i64;
            return Some(
                stops[(index + (offset as i64)).clamp(0, stops.len() as i64 - 1) as usize],
            );
        }
        if !alt
            && !self.marks.is_empty()
            && let Some(step) = self.step
        {
            let direction = offset.signum();
            if offset.abs() > 1024. {
                return Some(if direction > 0. { self.max } else { self.min });
            }
            let minimum = canonical(self.min);
            let step = canonical(step);
            let stops = self.stops();
            let mut value = current;
            for _ in 0..offset.abs() as usize {
                let grid = (canonical(value) - minimum) / step;
                let next_index = if direction > 0. {
                    grid.floor() + 1.
                } else {
                    grid.ceil() - 1.
                };
                let mut next = ((minimum + next_index * step)
                    .clamp(canonical(self.min), canonical(self.max)))
                    as f32;
                for stop in &stops {
                    if (direction > 0. && *stop > value && *stop < next)
                        || (direction < 0. && *stop < value && *stop > next)
                    {
                        next = *stop;
                    }
                }
                if next == value {
                    break;
                }
                value = next;
            }
            return Some(value);
        }
        let step = self
            .step
            .map(canonical)
            .unwrap_or_else(|| (f64::from(self.max) - f64::from(self.min)) / 100.);
        Some((canonical(current) + step * offset) as f32)
    }
    fn tooltip_visible(&self) -> bool {
        self.enabled
            && match self.tooltip_visibility {
                SliderTooltipVisibility::Hidden => false,
                SliderTooltipVisibility::Always => true,
                SliderTooltipVisibility::Auto => {
                    self.dragging || self.focus_visible || self.hover_handle.is_some()
                }
            }
    }
    fn format_number(&self, value: f32) -> String {
        let raw = value.to_string();
        if value != 0. && (value.abs() < 1e-6 || value.abs() >= 1e9) {
            return format!("{value:e}");
        }
        // 网格外刻度是可精确选择的值，不是经过步长舍入的标签。
        if self.marks_only || self.marks.iter().any(|mark| mark.value == value) {
            return raw;
        }
        let fraction_digits = |value: f32| {
            let text = value.to_string();
            let (mantissa, exponent) = text.split_once(['e', 'E']).unwrap_or((&text, "0"));
            let fractional = mantissa
                .split_once('.')
                .map_or(0, |(_, tail)| tail.len() as i32);
            (fractional - exponent.parse::<i32>().unwrap_or(0)).clamp(0, 15) as usize
        };
        let decimals = if let Some(step) = self.step {
            fraction_digits(step).max(fraction_digits(self.min))
        } else {
            let span = (canonical(self.max) - canonical(self.min)).abs();
            if span > 0. {
                (3. - span.log10().floor()).clamp(2., 15.) as usize
            } else {
                2
            }
        };
        let mut text = format!("{value:.decimals$}");
        if text.contains('.') {
            while text.ends_with('0') {
                text.pop();
            }
            if text.ends_with('.') {
                text.pop();
            }
        }
        // 提示不能把很小的有限值显示成零。
        if value != 0. && text.parse::<f64>().ok() == Some(0.) {
            return raw;
        }
        text
    }
    fn tooltip_text(&self) -> String {
        let value = if self.dragging_track {
            format!(
                "{} – {}",
                self.format_number(self.value),
                self.format_number(self.upper)
            )
        } else {
            self.format_number(self.values()[self.hover_handle.unwrap_or(self.active_handle)])
        };
        self.tooltip_format.replace("{}", &value)
    }
    fn tooltip_rect(&self) -> Rect {
        let text = self.tooltip_text();
        let mut size = estimate_text_size(&text, self.style.tooltip_font_size) + Vec2::new(16., 8.);
        size.x = size.x.min(if self.viewport.width() > 0. {
            self.viewport.width().min(260.)
        } else {
            260.
        });
        let center =
            self.center_for(self.values()[self.hover_handle.unwrap_or(self.active_handle)]);
        let mut origin = if self.orientation == SliderOrientation::Vertical {
            center + Vec2::new(14., -size.y * 0.5)
        } else {
            center - Vec2::new(size.x * 0.5, 18. + size.y)
        };
        if self.viewport.width() > 0. && self.viewport.height() > 0. {
            if origin.y < self.viewport.min.y {
                origin.y = center.y + 18.;
            }
            if origin.x + size.x > self.viewport.max.x {
                origin.x = if self.orientation == SliderOrientation::Vertical {
                    center.x - size.x - 14.
                } else {
                    self.viewport.max.x - size.x
                };
            }
            origin.x = origin
                .x
                .max(self.viewport.min.x)
                .min((self.viewport.max.x - size.x).max(self.viewport.min.x));
            origin.y = origin
                .y
                .max(self.viewport.min.y)
                .min((self.viewport.max.y - size.y).max(self.viewport.min.y));
        }
        Rect::from_min_max(origin, origin + size)
    }

    /// 绘制滑轨底色与已选区间填充。
    fn render_track(&self, renderer: &mut Renderer) {
        let track = self.track_rect();
        let rounding = self
            .style
            .track_corner_radii
            .map(|r| r.min(self.style.track_height * 0.5));
        let rail = if self.enabled {
            lerp_color(
                self.style.track_color,
                self.style.rail_hover_color,
                self.motion.hover(),
            )
        } else {
            self.style.disabled_track_color
        };
        let stroke = self
            .style
            .track_border_color
            .map(|c| StrokeStyle::new(c, self.style.track_border_width));
        if self.style.track_shadow.is_some() {
            renderer.draw_rounded_rect_with_shadow(
                track,
                rounding,
                Some(rail),
                stroke,
                self.style.track_shadow,
            );
        } else {
            renderer.draw_rounded_rect_aa(track, rounding, Some(rail), stroke);
        }
        let fill = self.fill_rect();
        if self.included && fill.width() > 0. && fill.height() > 0. {
            renderer.draw_rounded_rect_aa(
                fill,
                self.style.fill_corner_radii.min(rounding),
                Some(if self.enabled {
                    lerp_color(
                        self.style.fill_color,
                        self.style.fill_hover_color,
                        self.motion.hover(),
                    )
                } else {
                    self.style.disabled_fill_color
                }),
                None,
            );
        }
    }

    /// 在 `value` 对应位置绘制一个刻度点，并按是否落在选中区间着色。
    fn draw_dot(&self, renderer: &mut Renderer, value: f32, selected: &impl Fn(f32) -> bool) {
        let c = self.center_for(value);
        renderer.draw_rounded_rect_aa(
            Rect::from_center_size(c, Vec2::splat(self.style.dot_size)),
            self.style.dot_size * 0.5,
            Some(self.style.handle_color),
            Some(StrokeStyle::new(
                if selected(value) {
                    self.style.fill_color
                } else {
                    self.style.track_color
                },
                2.,
            )),
        );
    }

    /// 绘制刻度点与刻度标签，并按是否落在选中区间着色。
    fn render_dots_and_marks(&self, renderer: &mut Renderer) {
        let selected = |value: f32| {
            if self.included {
                value >= if self.range { self.value } else { self.min }
                    && value <= if self.range { self.upper } else { self.value }
            } else {
                value == self.value || (self.range && value == self.upper)
            }
        };
        // 未生成步长网格点时，刻度值已在 set_marks 中排序去重，直接按序绘制，无需再收集、排序。
        let step_dots = if self.dots { self.step } else { None }.filter(|step| {
            ((f64::from(self.max) - f64::from(self.min)) / f64::from(*step)).floor() <= 256.
        });
        if let Some(step) = step_dots {
            let mut dots = self.marks.iter().map(|m| m.value).collect::<Vec<_>>();
            let count = ((f64::from(self.max) - f64::from(self.min)) / f64::from(step)).floor();
            for i in 0..=count as usize {
                dots.push(self.quantize((f64::from(self.min) + i as f64 * f64::from(step)) as f32));
            }
            dots.sort_by(f32::total_cmp);
            dots.dedup();
            for value in dots {
                self.draw_dot(renderer, value, &selected);
            }
        } else {
            for mark in &self.marks {
                self.draw_dot(renderer, mark.value, &selected);
            }
        }
        for mark in &self.marks {
            let p = self.center_for(mark.value);
            let measured =
                renderer.layout_text(&mark.label, self.style.mark_font_size, Vec2::ZERO, None);
            let size = measured.bounds.size();
            let origin = if self.orientation == SliderOrientation::Vertical {
                p + Vec2::new(14., -size.y * 0.5)
            } else {
                p + Vec2::new(-size.x * 0.5, 12.)
            };
            renderer.draw_text(
                origin,
                &mark.label,
                if selected(mark.value) {
                    self.style.mark_active_color
                } else {
                    self.style.mark_color
                },
                self.style.mark_font_size,
                None,
            );
        }
    }

    /// 绘制一个或两个滑块手柄，包括焦点环、描边与阴影。
    fn render_handles(&self, renderer: &mut Renderer) {
        for index in 0..if self.range { 2 } else { 1 } {
            let amount = self.handle_activity(index);
            let rect = self.handle_rect_at(index, true);
            let center = self.center_for(self.values()[index]);
            let border = self.style.handle_border_color.map(|color| {
                StrokeStyle::new(
                    if !self.enabled {
                        self.style.disabled_handle_border_color
                    } else {
                        lerp_color(
                            color,
                            self.style.handle_active_border_color,
                            amount.max(self.motion.hover() * 0.45),
                        )
                    },
                    self.style.handle_border_width
                        + (self.style.handle_hover_border_width - self.style.handle_border_width)
                            * amount,
                )
            });
            let border_width = border.as_ref().map_or(0., |b| b.width.max(0.));
            if amount > 0. && self.enabled {
                let extent =
                    border_width + self.style.focus_ring_gap + self.style.focus_ring_width * amount;
                self.style.handle_shape.draw(
                    renderer,
                    center,
                    Rect::from_min_max(
                        rect.min - Vec2::splat(extent),
                        rect.max + Vec2::splat(extent),
                    ),
                    multiply_alpha(self.style.focus_ring_color, 0.2 * amount),
                    None,
                    None,
                );
            }
            let color = if self.enabled {
                lerp_color(
                    lerp_color(
                        self.style.handle_color,
                        self.style.handle_hover_color,
                        self.motion.hover(),
                    ),
                    self.style.handle_drag_color,
                    if self.active_handle == index {
                        self.motion.press()
                    } else {
                        0.
                    },
                )
            } else {
                self.style.handle_color
            };
            if matches!(self.style.handle_shape, SliderHandleShape::Circle { .. }) {
                // 配置的 10/12px 尺寸表示白色内核；与 AntD 的外侧 box-shadow 一致，
                // 2/2.5px 外环不会缩小内核。
                if let Some(border) = border {
                    let outer = Rect::from_min_max(
                        rect.min - Vec2::splat(border_width),
                        rect.max + Vec2::splat(border_width),
                    );
                    self.style.handle_shape.draw(
                        renderer,
                        center,
                        outer,
                        border.color,
                        None,
                        self.style.handle_shadow,
                    );
                }
                self.style.handle_shape.draw(
                    renderer,
                    center,
                    rect,
                    color,
                    None,
                    if border.is_none() {
                        self.style.handle_shadow
                    } else {
                        None
                    },
                );
            } else {
                self.style.handle_shape.draw(
                    renderer,
                    center,
                    rect,
                    color,
                    border,
                    self.style.handle_shadow,
                );
            }
        }
    }
}
fn canonical(value: f32) -> f64 {
    value.to_string().parse().unwrap_or(f64::from(value))
}
fn key_from_input(key: &input::UiInputKey) -> Option<crate::UiKey> {
    use crate::UiKey as K;
    use input::UiInputKey as I;
    Some(match key {
        I::ArrowLeft => K::ArrowLeft,
        I::ArrowRight => K::ArrowRight,
        I::ArrowUp => K::ArrowUp,
        I::ArrowDown => K::ArrowDown,
        I::Home => K::Home,
        I::End => K::End,
        I::PageUp => K::PageUp,
        I::PageDown => K::PageDown,
        _ => return None,
    })
}
impl Widget for Slider {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn handle_event(&mut self, ctx: &mut crate::EventContext<'_>, event: &crate::UiEvent) {
        if let crate::UiEventKind::Frame { delta_seconds } = &event.kind {
            self.advance_motion(*delta_seconds, ctx.motion_theme());
            return;
        }
        if ctx.phase() != crate::UiEventPhase::Target {
            return;
        }
        use crate::{PointerEventKind as P, UiEventKind as E, UiFocusEventKind as F};
        let cancelled = matches!(&event.kind,E::Pointer(p) if p.kind==P::Cancel)
            || matches!(&event.kind,E::Key(k) if k.key==crate::UiKey::Escape)
            || matches!(&event.kind,E::Focus(f) if f.kind==F::Out&&!ctx.is_window_focused());
        if cancelled {
            let update = self.cancel();
            ctx.release_pointer();
            ctx.set_cursor_icon(crate::CursorIcon::Default);
            ctx.apply_widget_update(update);
            return;
        }
        if !self.enabled {
            if let E::Pointer(p) = &event.kind {
                let active_pointer = !matches!(p.kind, P::Leave | P::Cancel);
                ctx.set_cursor_icon(if active_pointer {
                    crate::CursorIcon::NotAllowed
                } else {
                    crate::CursorIcon::Default
                });
            }
            return;
        }
        if let E::FocusNavigation(direction) = &event.kind {
            if self.range && ctx.is_focused() {
                let next = match direction {
                    input::UiFocusNavigation::Next if self.active_handle == 0 => Some(1),
                    input::UiFocusNavigation::Previous if self.active_handle == 1 => Some(0),
                    _ => None,
                };
                if let Some(index) = next {
                    let update = self.finish();
                    ctx.apply_widget_update(update);
                    self.active_handle = index;
                    self.focus_visible = true;
                    self.dirty = true;
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
            }
            return;
        }
        if let E::KeyState {
            key,
            pressed: false,
            ..
        } = &event.kind
        {
            if self.keyboard_key.is_some() && key_from_input(key) == self.keyboard_key {
                let update = self.finish();
                ctx.apply_widget_update(update);
                ctx.stop_propagation();
            }
            return;
        }
        if let E::Key(key) = &event.kind
            && ctx.is_focused()
            && !self.dragging
            && self.max > self.min
            && let Some(value) = self.key_value(
                key.key,
                key.repeat_count,
                key.modifiers.shift,
                key.modifiers.alt,
            )
        {
            let mut output = WidgetUpdate::default();
            if self.keyboard_key.is_none() {
                self.baseline = self.values();
                self.emit(&mut output, UiActionKind::Pressed);
                self.emit(&mut output, UiActionKind::EditStarted);
            }
            self.keyboard_key = Some(key.key);
            self.focus_visible = ctx.is_focus_visible();
            let changed = if key.modifiers.alt && !self.marks_only {
                self.accept_handle_value_unquantized(self.active_handle, value)
            } else {
                self.accept_handle_value(self.active_handle, value)
            };
            if changed {
                self.emit(&mut output, UiActionKind::ValueChanged);
            }
            self.dirty = true;
            self.advance_motion(0., ctx.motion_theme());
            ctx.apply_widget_update(output);
            ctx.stop_propagation();
            return;
        }
        if let E::Focus(f) = &event.kind
            && f.kind == F::Out
        {
            if self.keyboard_key.is_some() {
                let update = self.finish();
                ctx.apply_widget_update(update);
            }
            self.focus_visible = false;
            self.dirty = true;
        }
        if let E::Pointer(pointer) = &event.kind {
            if pointer.button != crate::PointerButton::Primary {
                return;
            }
            if pointer.kind == P::Leave {
                self.hovered = false;
                self.hover_handle = None;
                self.dirty = true;
            }
            if pointer.modifiers.alt != self.drag_alt_fine {
                self.drag_alt_fine = pointer.modifiers.alt;
                self.fine_anchor = None;
            }
            if pointer.kind == P::Down {
                if self.keyboard_key.is_some() {
                    let update = self.finish();
                    ctx.apply_widget_update(update);
                }
                let now = web_time::Instant::now();
                let is_double_click = self.last_click_at.is_some_and(|prev| {
                    now.saturating_duration_since(prev).as_secs_f32() <= 0.45
                        && (pointer.position - self.last_click_pos).length() <= 6.0
                });
                self.last_click_at = Some(now);
                self.last_click_pos = pointer.position;
                if is_double_click
                    && let Some(default_val) = self.default_value
                    && self.max > self.min
                {
                    let handle = if self.range
                        && (self.axis(pointer.position) - self.axis(self.center_for(self.upper)))
                            .abs()
                            < (self.axis(pointer.position) - self.axis(self.center_for(self.value)))
                                .abs()
                    {
                        1
                    } else {
                        0
                    };
                    self.last_click_at = None;
                    self.active_handle = handle;
                    let mut output = WidgetUpdate::default();
                    if self.accept_handle_value(handle, default_val) {
                        self.emit(&mut output, UiActionKind::ValueChanged);
                        self.emit(&mut output, UiActionKind::EditConfirmed);
                    }
                    self.dirty = true;
                    ctx.apply_widget_update(output);
                    ctx.stop_propagation();
                    return;
                }
                if self.max > self.min {
                    ctx.capture_pointer();
                }
            }
            if pointer.kind == P::Up {
                self.drag_alt_fine = false;
                self.fine_anchor = None;
                ctx.release_pointer();
            }
        }
        if let Some(mut interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            if matches!(&event.kind,E::Pointer(p) if p.kind==P::Move)
                && !self.dragging
                && let Some(p) = &mut interaction.pointer
            {
                p.pressed = false;
            }
            let output = self.apply_event_state_impl(interaction, 0., ctx.motion_theme());
            ctx.apply_widget_update(output);
            if self.dragging {
                ctx.set_cursor_icon(crate::CursorIcon::Grabbing);
            } else if let E::Pointer(p) = &event.kind {
                if matches!(p.kind, P::Leave | P::Cancel) {
                    ctx.set_cursor_icon(crate::CursorIcon::Default);
                } else if self.hovered {
                    ctx.set_cursor_icon(crate::CursorIcon::Grab);
                } else {
                    ctx.set_cursor_icon(crate::CursorIcon::Default);
                }
            }
        }
    }
    fn preferred_size(&self) -> Vec2 {
        let mut size = self.style.preferred_size;
        if !self.marks.is_empty() {
            if self.orientation == SliderOrientation::Vertical {
                let width = self
                    .marks
                    .iter()
                    .map(|m| estimate_text_size(&m.label, self.style.mark_font_size).x)
                    .fold(0.0_f32, f32::max);
                self.mark_label_width.set(width);
                size.x += width + 14.;
            } else {
                size.y += self.style.mark_font_size * 1.3 + 4.;
            }
        }
        size
    }
    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let p = self.preferred_size();
        self.set_layout_rect(Rect::from_min_max(
            origin,
            origin + Vec2::new(p.x.min(max_size.x), p.y.min(max_size.y)),
        ));
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        self.render_track(renderer);
        self.render_dots_and_marks(renderer);
        self.render_handles(renderer);
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }
    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            let mut style = SliderStyle::from_theme(theme);
            if self.orientation == SliderOrientation::Vertical {
                style.preferred_size = Vec2::new(style.preferred_size.y, style.preferred_size.x);
            }
            if let Some(customize) = self.theme_style {
                customize(theme, &mut style);
            }
            self.apply_resolved_style(style);
        }
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            focus_policy: if self.enabled && self.max > self.min {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
            enabled: self.enabled,
            layout_support: crate::layout::LayoutSupport::Slot,
            needs_frame: self.motion.is_active(),
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(
        &mut self,
    ) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::OverlayWidget for Slider {
    fn overlay_descriptor(&self) -> Option<super::overlay::OverlayDescriptor> {
        self.tooltip_visible()
            .then(|| super::overlay::OverlayDescriptor {
                kind: super::overlay::OverlayKind::CustomTransient,
                bounds: self.tooltip_rect(),
                pointer_policy: super::overlay::OverlayPointerPolicy::PassThrough,
                dismiss_policy: super::overlay::OverlayDismissPolicy::MANUAL,
                focus_scope: false,
                portal: false,
                creates_stacking_context: false,
            })
    }
    fn prepare_overlay(&mut self, viewport: Rect) {
        self.viewport = viewport;
    }
    fn overlay_escapes_parent_clip(&self) -> bool {
        true
    }
    fn render_overlay(&self, renderer: &mut Renderer) {
        if !self.tooltip_visible() {
            return;
        }
        let rect = self.tooltip_rect();
        let anchor =
            self.center_for(self.values()[self.hover_handle.unwrap_or(self.active_handle)]);
        let (side, anchor_pos) = if self.orientation == SliderOrientation::Vertical {
            let y = anchor
                .y
                .clamp(rect.min.y + 9., (rect.max.y - 9.).max(rect.min.y + 9.));
            if rect.min.x > anchor.x {
                (TooltipArrowSide::Left, y)
            } else {
                (TooltipArrowSide::Right, y)
            }
        } else {
            let x = anchor
                .x
                .clamp(rect.min.x + 9., (rect.max.x - 9.).max(rect.min.x + 9.));
            if rect.max.y < anchor.y {
                (TooltipArrowSide::Bottom, x)
            } else {
                (TooltipArrowSide::Top, x)
            }
        };
        let contour = tooltip_bubble_contour(rect, 4., side, anchor_pos);
        renderer.draw_polygon_aa(&contour, Some(self.style.tooltip_background), None);
        renderer.push_clip(rect);
        renderer.draw_text_with_request_and_options(
            rect.min + Vec2::new(8., 4.),
            &self.tooltip_text(),
            self.style.tooltip_text_color,
            self.style.tooltip_font_size,
            crate::font::TextLayoutOptions::default().with_tabular_nums(true),
            &crate::font::FontRequest::default(),
        );
        renderer.pop_clip();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TooltipArrowSide {
    Top,
    Bottom,
    Left,
    Right,
}

/// 生成带箭头的一体化闭合圆角气泡轮廓（顺时针），单次填充无接缝。
fn tooltip_bubble_contour(
    rect: Rect,
    radius: f32,
    side: TooltipArrowSide,
    anchor: f32,
) -> Vec<Vec2> {
    const ARC_SEGMENTS: usize = 6;
    const ARROW_HALF: f32 = 5.0;
    const ARROW_DEPTH: f32 = 6.0;

    let r = radius.max(0.0).min(rect.width() * 0.5).min(rect.height() * 0.5);
    let mut pts = Vec::with_capacity((ARC_SEGMENTS + 1) * 4 + 3);
    let push_arc = |pts: &mut Vec<Vec2>, center: Vec2, start_angle: f32, end_angle: f32| {
        for i in 0..=ARC_SEGMENTS {
            let t = i as f32 / ARC_SEGMENTS as f32;
            let a = start_angle + (end_angle - start_angle) * t;
            pts.push(Vec2::new(center.x + a.cos() * r, center.y + a.sin() * r));
        }
    };

    // Top-left corner (-PI .. -PI/2)
    push_arc(
        &mut pts,
        Vec2::new(rect.min.x + r, rect.min.y + r),
        std::f32::consts::PI,
        std::f32::consts::PI * 1.5,
    );
    // Top edge (left -> right)
    if side == TooltipArrowSide::Top {
        let min_x = rect.min.x + r;
        let max_x = rect.max.x - r;
        let cx = anchor.clamp(min_x + ARROW_HALF, (max_x - ARROW_HALF).max(min_x + ARROW_HALF));
        pts.push(Vec2::new(cx - ARROW_HALF, rect.min.y));
        pts.push(Vec2::new(cx, rect.min.y - ARROW_DEPTH));
        pts.push(Vec2::new(cx + ARROW_HALF, rect.min.y));
    }
    // Top-right corner (-PI/2 .. 0)
    push_arc(
        &mut pts,
        Vec2::new(rect.max.x - r, rect.min.y + r),
        std::f32::consts::PI * 1.5,
        std::f32::consts::TAU,
    );
    // Right edge (top -> bottom)
    if side == TooltipArrowSide::Right {
        let min_y = rect.min.y + r;
        let max_y = rect.max.y - r;
        let cy = anchor.clamp(min_y + ARROW_HALF, (max_y - ARROW_HALF).max(min_y + ARROW_HALF));
        pts.push(Vec2::new(rect.max.x, cy - ARROW_HALF));
        pts.push(Vec2::new(rect.max.x + ARROW_DEPTH, cy));
        pts.push(Vec2::new(rect.max.x, cy + ARROW_HALF));
    }
    // Bottom-right corner (0 .. PI/2)
    push_arc(
        &mut pts,
        Vec2::new(rect.max.x - r, rect.max.y - r),
        0.0,
        std::f32::consts::FRAC_PI_2,
    );
    // Bottom edge (right -> left)
    if side == TooltipArrowSide::Bottom {
        let min_x = rect.min.x + r;
        let max_x = rect.max.x - r;
        let cx = anchor.clamp(min_x + ARROW_HALF, (max_x - ARROW_HALF).max(min_x + ARROW_HALF));
        pts.push(Vec2::new(cx + ARROW_HALF, rect.max.y));
        pts.push(Vec2::new(cx, rect.max.y + ARROW_DEPTH));
        pts.push(Vec2::new(cx - ARROW_HALF, rect.max.y));
    }
    // Bottom-left corner (PI/2 .. PI)
    push_arc(
        &mut pts,
        Vec2::new(rect.min.x + r, rect.max.y - r),
        std::f32::consts::FRAC_PI_2,
        std::f32::consts::PI,
    );
    // Left edge (bottom -> top)
    if side == TooltipArrowSide::Left {
        let min_y = rect.min.y + r;
        let max_y = rect.max.y - r;
        let cy = anchor.clamp(min_y + ARROW_HALF, (max_y - ARROW_HALF).max(min_y + ARROW_HALF));
        pts.push(Vec2::new(rect.min.x, cy + ARROW_HALF));
        pts.push(Vec2::new(rect.min.x - ARROW_DEPTH, cy));
        pts.push(Vec2::new(rect.min.x, cy - ARROW_HALF));
    }
    pts
}

impl crate::widgets::widget::BoundedSemanticsWidget for Slider {
    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if !self.enabled || self.dragging || self.keyboard_key.is_some() {
            return None;
        }
        let index = if target == self.id {
            self.active_handle
        } else if self.range && target == crate::virtual_semantics_id(self.id, "slider-lower") {
            0
        } else if self.range && target == crate::virtual_semantics_id(self.id, "slider-upper") {
            1
        } else {
            return None;
        };
        let crate::SemanticsAction::SetValue(text) = action else {
            return None;
        };
        self.active_handle = index;
        let value = text.parse::<f32>().ok().filter(|v| v.is_finite())?;
        let mut output = WidgetUpdate::default();
        let old = self.values();
        if self.accept_handle_value(index, value) {
            self.emit(&mut output, UiActionKind::EditStarted);
            self.emit(&mut output, UiActionKind::ValueChanged);
            self.emit(&mut output, UiActionKind::Completed);
            self.emit(&mut output, UiActionKind::EditConfirmed);
        } else {
            debug_assert_eq!(old, self.values());
        }
        Some(output)
    }
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: if self.range {
                SemanticsRole::Group
            } else {
                SemanticsRole::Slider
            },
            value: Some(if self.range {
                format!("{},{}", self.value, self.upper)
            } else {
                self.value.to_string()
            }),
            actions: if self.enabled && !self.range {
                vec![crate::SemanticsActionKind::SetValue]
            } else {
                vec![]
            },
            ..Default::default()
        }
    }
    fn semantics_children(&self) -> Vec<super::SemanticsNode> {
        if !self.range {
            return vec![];
        }
        (0..2)
            .map(|index| super::SemanticsNode {
                id: crate::virtual_semantics_id(
                    self.id,
                    if index == 0 {
                        "slider-lower"
                    } else {
                        "slider-upper"
                    },
                ),
                owner: self.id,
                clips_children: false,
                bounds: self.handle_rect_at(index, true),
                enabled: self.enabled,
                focused: self.focus_visible && self.active_handle == index,
                semantics: WidgetSemantics {
                    role: SemanticsRole::Slider,
                    label: Some(
                        if index == 0 {
                            "范围下限"
                        } else {
                            "范围上限"
                        }
                        .into(),
                    ),
                    value: Some(self.values()[index].to_string()),
                    actions: if self.enabled {
                        vec![crate::SemanticsActionKind::SetValue]
                    } else {
                        vec![]
                    },
                    ..Default::default()
                },
                children: vec![],
            })
            .collect()
    }
    fn semantics_focus_target(&self) -> Option<WidgetId> {
        Some(self.id)
    }
}

impl crate::widgets::widget::WidgetSurface for Slider {
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.set_layout_rect(rect);
    }
}

impl Slider {
    fn apply_event_state_impl(
        &mut self,
        interaction: EventState,
        delta: f32,
        theme: MotionTheme,
    ) -> WidgetUpdate {
        let response = self.update_interaction(interaction);
        self.advance_motion(delta, theme);
        let mut output = WidgetUpdate::default();
        if response.drag_started {
            self.emit(&mut output, UiActionKind::Pressed);
            self.emit(&mut output, UiActionKind::EditStarted);
        }
        if response.changed {
            self.emit(&mut output, UiActionKind::ValueChanged);
        }
        if response.drag_ended {
            self.emit(&mut output, UiActionKind::Released);
            self.emit(&mut output, UiActionKind::Completed);
            self.emit(&mut output, UiActionKind::EditConfirmed);
        }
        output
    }
}

/// 滑块轨道、填充、手柄、刻度和提示的外观配置，不持有交互值。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliderStyle {
    pub preferred_size: Vec2,
    pub padding: Vec2,
    pub track_height: f32,
    pub track_color: Color32,
    pub rail_hover_color: Color32,
    pub track_corner_radii: CornerRadii,
    pub track_shadow: Option<Shadow>,
    pub track_border_color: Option<Color32>,
    pub track_border_width: f32,
    pub fill_color: Color32,
    pub fill_hover_color: Color32,
    pub fill_corner_radii: CornerRadii,
    pub handle_shape: SliderHandleShape,
    pub handle_color: Color32,
    pub handle_hover_color: Color32,
    pub handle_drag_color: Color32,
    pub handle_border_color: Option<Color32>,
    pub handle_border_width: f32,
    pub handle_shadow: Option<Shadow>,
    pub handle_active_border_color: Color32,
    pub handle_hover_scale: f32,
    pub handle_hover_border_width: f32,
    pub handle_hit_size: f32,
    pub disabled_track_color: Color32,
    pub disabled_fill_color: Color32,
    pub disabled_handle_border_color: Color32,
    pub focus_ring_color: Color32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
    pub tooltip_background: Color32,
    pub tooltip_text_color: Color32,
    pub tooltip_font_size: f32,
    pub mark_font_size: f32,
    pub mark_color: Color32,
    pub mark_active_color: Color32,
    pub dot_size: f32,
}
impl SliderStyle {
    /// 从当前主题及给定角色生成样式快照；本方法不注册持续主题订阅。
    pub fn from_theme(theme: &Theme) -> Self {
        let p = theme.palette;
        let light = theme.mode == crate::style::ThemeMode::Light;
        let ink = if light {
            Color32::from_rgb(0, 0, 0)
        } else {
            Color32::from_rgb(255, 255, 255)
        };
        Self {
            preferred_size: Vec2::new(200., theme.metrics.control_height_compact),
            padding: Vec2::new(7., 6.),
            track_height: 4.,
            track_color: multiply_alpha(ink, if light { 0.12 } else { 0.18 }),
            rail_hover_color: multiply_alpha(ink, if light { 0.18 } else { 0.25 }),
            track_corner_radii: CornerRadii::same(2.),
            track_shadow: None,
            track_border_color: None,
            track_border_width: 0.,
            fill_color: p.accent,
            fill_hover_color: lerp_color(p.accent, Color32::white(), 0.15),
            fill_corner_radii: CornerRadii::same(2.),
            handle_shape: SliderHandleShape::Circle { radius: 5. },
            handle_color: Color32::white(),
            handle_hover_color: Color32::white(),
            handle_drag_color: Color32::white(),
            handle_border_color: Some(if light {
                Color32::from_rgba_unmultiplied(0, 0, 0, 42)
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, 64)
            }),
            handle_border_width: 1.,
            handle_shadow: Some(Shadow {
                offset: Vec2::new(0., 1.),
                spread: 0.,
                blur: 3.,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, if light { 56 } else { 110 }),
            }),
            handle_active_border_color: p.accent,
            handle_hover_scale: 1.2,
            handle_hover_border_width: 1.5,
            handle_hit_size: 24.,
            disabled_track_color: multiply_alpha(ink, 0.04),
            disabled_fill_color: multiply_alpha(ink, 0.04),
            disabled_handle_border_color: lerp_color(p.field, p.muted, 0.45),
            focus_ring_color: p.accent,
            focus_ring_width: 6.,
            focus_ring_gap: 0.,
            tooltip_background: Color32::from_rgba_unmultiplied(0, 0, 0, 220),
            tooltip_text_color: Color32::from_rgb(255, 255, 255),
            tooltip_font_size: 14.,
            mark_font_size: 14.,
            mark_color: p.muted,
            mark_active_color: p.text,
            dot_size: 8.,
        }
    }
    /// 比较会影响测量或排列的样式字段，供调用方区分 Layout 与 Paint 失效。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.preferred_size == other.preferred_size
            && self.padding == other.padding
            && self.mark_font_size == other.mark_font_size
    }
}
impl Default for SliderStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}
/// 一次内部滑块更新的标量结果与拖动边沿，由路由适配层转换为 Action。
#[derive(Clone, Copy, Debug, Default)]
pub struct SliderResponse {
    pub changed: bool,
    pub value: f32,
    pub drag_started: bool,
    pub drag_ended: bool,
}

/// 滑块的形状定义，支持矩形与圆形两种样式。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SliderHandleShape {
    Rect {
        size: Vec2,
        corner_radii: CornerRadii,
    },
    Circle {
        radius: f32,
    },
}

impl SliderHandleShape {
    fn half_extents(&self) -> Vec2 {
        match *self {
            SliderHandleShape::Rect { size, .. } => Vec2::new(size.x * 0.5, size.y * 0.5),
            SliderHandleShape::Circle { radius } => Vec2::splat(radius),
        }
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        center: Vec2,
        rect: Rect,
        color: Color32,
        border: Option<StrokeStyle>,
        shadow: Option<Shadow>,
    ) {
        match *self {
            SliderHandleShape::Rect { corner_radii, .. } => {
                if shadow.is_some() {
                    renderer.draw_rounded_rect_with_shadow(
                        rect,
                        corner_radii,
                        Some(color),
                        border,
                        shadow,
                    );
                } else {
                    renderer.draw_rounded_rect_aa(rect, corner_radii, Some(color), border);
                }
            }
            SliderHandleShape::Circle { .. } => {
                let radius = rect.width().min(rect.height()) * 0.5;
                let rounded_rect = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
                if shadow.is_some() {
                    renderer.draw_rounded_rect_with_shadow(
                        rounded_rect,
                        radius,
                        Some(color),
                        border,
                        shadow,
                    );
                } else {
                    renderer.draw_rounded_rect_aa(rounded_rect, radius, Some(color), border);
                }
            }
        }
    }
}

impl Slider {
    /// 应用已解析样式；相同值保持不动，按布局字段差异区分 Layout 与 Paint 失效。
    fn apply_resolved_style(&mut self, style: SliderStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 应用声明式解析样式并标记声明式所有权；变更始终重绘，仅布局字段变化时请求 Layout。
    pub(crate) fn set_declarative_style(&mut self, style: SliderStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl Slider {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::widget::{WidgetExt, WidgetSurface};

    #[test]
    fn setting_bounds_reuses_the_slider_and_normalizes_its_endpoints() {
        let mut slider = Slider::new(0., 10.);
        slider.set_range_values([2., 8.]);
        let id = slider.id();
        slider.set_bounds(5., 6.);
        assert_eq!(slider.id(), id);
        assert_eq!(slider.range_values(), Some([5., 6.]));
        slider.set_bounds(f32::NAN, 8.);
        assert_eq!(slider.range_values(), Some([5., 6.]));
        slider.set_bounds(4., 12.);
        assert_eq!(slider.range_values(), Some([5., 6.]));
        assert_eq!(slider.normalize_value(13.), 12.);
    }

    #[test]
    fn tooltip_text_preserves_fractional_origins_off_grid_marks_and_small_continuous_values() {
        let mut offset = Slider::new(0.15, 1.15);
        offset.set_step(Some(0.1));
        offset.set_value(0.25);
        assert_eq!(offset.tooltip_text(), "0.25");

        let mut marked = Slider::new(0.0, 100.0);
        marked.set_step(Some(10.0));
        marked.set_marks(vec![SliderMark::new(37.5, "exact mark")]);
        marked.set_value(37.5);
        assert_eq!(marked.tooltip_text(), "37.5");

        let mut continuous = Slider::new(0.0, 0.001);
        for value in [0.0000345_f32, 1e-18_f32] {
            continuous.set_value(value);
            let text = continuous.tooltip_text();
            assert!(
                text.parse::<f64>().unwrap() > 0.0,
                "{value} must not display as zero: {text}"
            );
            assert!(!text.ends_with('.'));
        }
        let mut ordinary = Slider::new(0.0, 100.0);
        ordinary.set_value(34.5);
        assert_eq!(ordinary.tooltip_text(), "34.5");
    }
    use crate::{font::FontAtlas, widgets::PointerState};

    #[test]
    fn slot_slider_uses_external_track_geometry_and_keeps_legacy_preferred_size() {
        let mut slider = Slider::new(0.0, 100.0);
        let preferred = slider.preferred_size();
        let origin = Vec2::new(20.0, 40.0);
        let size = Vec2::new(400.0, 80.0);
        slider.layout(origin, size);
        assert_eq!(slider.bounds().size(), preferred);

        let slot = Rect::from_min_max(origin, origin + size);
        slider.arrange_in_slot(slot);
        assert_eq!(slider.bounds(), slot);
        assert_eq!(slider.preferred_size(), preferred);
        let track = slider.track_rect();
        assert_eq!(track.min.x, slot.min.x + slider.style.padding.x);
        assert_eq!(track.max.x, slot.max.x - slider.style.padding.x);
        assert_eq!(
            (track.min.y + track.max.y) * 0.5,
            (slot.min.y + slot.max.y) * 0.5
        );
        slider.update_from_pointer(Vec2::new(track.min.x + track.width() * 0.75, track.min.y));
        assert!((slider.value() - 75.0).abs() < 0.01);
        assert_eq!(slider.layout_support(), crate::layout::LayoutSupport::Slot);
    }

    #[test]
    fn slider_uses_design_metrics_motion_and_aa_geometry() {
        let mut slider = Slider::new(0.0, 100.0);
        assert_eq!(slider.style().track_height, 4.0);
        assert!(matches!(
            slider.style().handle_shape,
            SliderHandleShape::Circle { radius } if (radius - 5.0).abs() < f32::EPSILON
        ));
        slider.layout(Vec2::ZERO, slider.preferred_size());
        slider.mark_clean();
        let response = slider.update_interaction(EventState {
            pointer: Some(PointerState {
                position: Vec2::new(100.0, 14.0),
                pressed: true,
                released: false,
            }),
            focus: true,
            focus_visible: true,
            ..EventState::default()
        });
        assert!(response.drag_started);
        assert!((slider.value() - 50.0).abs() < 1.0);
        slider.advance_motion(0.03, MotionTheme::default());
        assert!(slider.motion.hover() > 0.0);
        assert!(slider.motion.press() > 0.0);
        assert!(slider.motion.focus() > 0.0);
        assert_eq!(slider.invalidation(), WidgetInvalidation::Paint);

        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        slider.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert!(
            mesh.vertices
                .iter()
                .any(|vertex| vertex.color.a() == 0 || vertex.mode < 0.0)
        );
    }

    #[test]
    fn managed_slider_follows_runtime_theme() {
        let mut slider = Slider::new(0.0, 1.0);
        slider.apply_theme(&Theme::light());
        assert_eq!(slider.style().fill_color, Theme::light().palette.accent);
        assert_eq!(slider.style().handle_color, Color32::white());
    }

    #[test]
    fn disabled_slider_leaves_focus_and_pointer_interaction() {
        let mut slider = Slider::new(0.0, 100.0);
        slider.layout(Vec2::ZERO, slider.preferred_size());
        slider.set_enabled(false);

        let response = slider.update_interaction(EventState {
            pointer: Some(PointerState {
                position: Vec2::new(100.0, 14.0),
                pressed: true,
                released: false,
            }),
            focus: true,
            focus_visible: true,
            ..EventState::default()
        });

        assert!(!slider.is_focusable());
        assert!(!WidgetExt::is_enabled(&slider));
        assert!(!response.drag_started);
        assert_eq!(slider.value(), 0.0);
    }
}

#[cfg(test)]
mod normalization_tests {
    use super::*;
    #[test]
    fn normalization_matches_setter_without_mutation() {
        let mut slider = Slider::new(-2., 10.);
        slider.set_step(Some(3.));
        for requested in [-10., -1., 0.5, 4.4, 20.] {
            let before = slider.value();
            let normalized = slider.normalize_value(requested);
            assert_eq!(slider.value(), before);
            slider.set_value(requested);
            assert_eq!(slider.value(), normalized);
        }
    }

    #[test]
    fn slider_alt_fine_tune_moves_one_tenth_step_and_double_click_resets_default() {
        let mut slider = Slider::new(0.0, 100.0).with_default_value(25.0);
        slider.set_step(Some(1.0));
        slider.set_value(50.0);
        slider.layout(Vec2::ZERO, Vec2::new(220.0, 32.0));

        // Keyboard Alt+ArrowRight moves by 0.1 * step = 0.1
        let alt_val = slider
            .key_value(crate::UiKey::ArrowRight, 1, false, true)
            .expect("alt key value");
        assert!((alt_val - 50.1).abs() < 1e-4, "expected 50.1, got {alt_val}");
        assert!(slider.accept_handle_value_unquantized(0, alt_val));
        assert!((slider.value() - 50.1).abs() < 1e-4);

        // Shift+ArrowRight still moves by 10 * step = 10.0
        let shift_val = slider
            .key_value(crate::UiKey::ArrowRight, 1, true, false)
            .expect("shift key value");
        assert!((shift_val - 60.1).abs() < 1e-4);

        // Alt fine drag scales pointer movement by 0.1x
        slider.set_value(50.0);
        slider.drag_alt_fine = true;
        slider.fine_anchor = None;
        let (lo, hi) = slider.track_ends();
        let mid = (lo + hi) * 0.5;
        let _ = slider.update_from_pointer(Vec2::new(mid, 16.0)); // sets anchor
        let target_x = mid + (hi - lo) * 0.2; // normal would be +20, Alt should be +2
        assert!(slider.update_from_pointer(Vec2::new(target_x, 16.0)));
        assert!(
            (slider.value() - 52.0).abs() < 0.05,
            "expected ~52.0 under Alt fine drag, got {}",
            slider.value()
        );
    }
}
