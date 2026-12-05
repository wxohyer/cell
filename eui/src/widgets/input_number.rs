//! 可编辑数值控件，支持键盘输入、上下微调和最小/最大值约束。

use math::{Color32, CornerRadii, Rect, Vec2};
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    sync::Arc,
};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind, UiActionValue,
    visual::{expand_radii, expand_rect, lerp_color, multiply_alpha},
    widget::{
        EventState, SemanticsRole, TextEditState, Widget, WidgetId, WidgetInvalidation,
        WidgetSemantics, WidgetUpdate,
    },
};
use crate::{
    motion::{InteractionMotion, MotionTheme},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 报告数字输入的值变化及用户增减操作。
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum InputNumberEvent {
    #[default]
    None,
    Changed(f64),
    Incremented(f64),
    Decremented(f64),
}

/// 标识数字输入框的文本区、递增按钮与递减按钮命中区域。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InputRegion {
    Field,
    Increment,
    Decrement,
}

/// 缓存数字文本的测量依据、布局几何和测量标记，供光标与命中复用。
#[derive(Clone, Debug)]
struct NumberGeometry {
    text: String,
    field: Rect,
    font_size: f32,
    padding: Vec2,
    prefix: String,
    geometry: Arc<crate::font::TextGeometry>,
    stamp: crate::font::MeasurementStamp,
    origin: Vec2,
}

/// 控件捕获导出只观察独立于作者状态的绘制状态；
/// 新生成的几何不得替换常规 Scene 当前的命中快照。
struct RestoreNumberExport<'a> {
    input: &'a InputNumber,
    caret: Option<Rect>,
    caret_stamp: Option<crate::font::MeasurementStamp>,
    query: Option<NumberGeometry>,
    painted: Option<NumberGeometry>,
    scroll: f32,
}

impl Drop for RestoreNumberExport<'_> {
    fn drop(&mut self) {
        self.input.caret_rect.set(self.caret);
        self.input.caret_stamp.set(self.caret_stamp);
        *self.input.text_geometry.borrow_mut() = self.query.take();
        *self.input.painted_geometry.borrow_mut() = self.painted.take();
        self.input.text_scroll.set(self.scroll);
    }
}

// 使用最短十进制操作数，避免重复十进制步进累积二进制尾差。
// 受限算术执行溢出检查；无法表示的极值回退到 IEEE 运算。
fn decimal_parts(value: f64) -> Option<(i128, i32)> {
    let text = value.to_string();
    let (mantissa, exponent) = text.split_once(['e', 'E']).unwrap_or((&text, "0"));
    let exponent: i32 = exponent.parse().ok()?;
    let fraction = mantissa.split_once('.').map_or(0, |(_, f)| f.len() as i32);
    let coefficient = mantissa.replace('.', "").parse().ok()?;
    Some((coefficient, exponent - fraction))
}

fn decimal_step(base: f64, step: f64, count: f64) -> f64 {
    let exact = || -> Option<f64> {
        if !count.is_finite() || count.fract() != 0.0 || count.abs() >= i64::MAX as f64 {
            return None;
        }
        let (base_c, base_e) = decimal_parts(base)?;
        let (step_c, step_e) = decimal_parts(step)?;
        let exponent = base_e.min(step_e);
        let scale =
            |c: i128, e: i32| c.checked_mul(10_i128.checked_pow((e - exponent).try_into().ok()?)?);
        let coefficient = scale(base_c, base_e)?
            .checked_add(scale(step_c, step_e)?.checked_mul(count as i128)?)?;
        format!("{coefficient}e{exponent}").parse().ok()
    };
    exact().unwrap_or(base + step * count)
}

/// 保留数字运行值、文本草稿和编辑租约，组合文本选择与整步按钮拖动。
#[derive(Clone, Debug)]
pub struct InputNumber {
    id: WidgetId,
    field_label: Option<crate::semantics::FieldLabel>,
    bounds: Rect,
    control_bounds: Rect,
    field_bounds: Rect,
    increment_bounds: Rect,
    decrement_bounds: Rect,
    style: InputNumberStyle,
    value: f64,
    min: Option<f64>,
    max: Option<f64>,
    step: f64,
    format: Option<String>,
    prefix: String,
    prefix_color: Option<Color32>,
    suffix: String,
    caret_rect: Cell<Option<Rect>>,
    caret_stamp: Cell<Option<crate::font::MeasurementStamp>>,
    hovered: Option<InputRegion>,
    active: Option<InputRegion>,
    dragging: bool,
    drag_origin: Vec2,
    scrub_value: f64,
    scrub_fine: bool,
    drag_to_adjust: bool,
    field_text_mode: bool,
    drag_moved: bool,
    pointer_selecting: bool,
    buffer_modified: bool,
    text_geometry: RefCell<Option<NumberGeometry>>,
    painted_geometry: RefCell<Option<NumberGeometry>>,
    text_scroll: Cell<f32>,
    drag_start_value: f64,
    focused: bool,
    focus_visible: bool,
    edit_buffer: String,
    composition_pending: bool,
    edit_revision: u64,
    edit_session: bool,
    edit_session_value: f64,
    submitted_value: Option<f64>,
    cursor: usize,
    selection_anchor: Option<usize>,
    enabled: bool,
    read_only: bool,
    error: Option<String>,
    motion: InteractionMotion,
    spinner_motion: InteractionMotion,
    upper_motion: InteractionMotion,
    lower_motion: InteractionMotion,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Default for InputNumber {
    fn default() -> Self {
        Self::new()
    }
}

impl InputNumber {
    /// 按默认主题创建值为零、步长为一的可用数字输入。
    pub fn new() -> Self {
        Self::themed(InputNumberStyle::from_theme(&Theme::default()), true)
    }

    /// 以显式字段与步进按钮样式创建数字输入，不自动跟随主题。
    pub fn with_style(style: InputNumberStyle) -> Self {
        Self::themed(style, false)
    }

    fn themed(style: InputNumberStyle, theme_managed: bool) -> Self {
        let mut input = Self {
            id: Uuid::new_v4(),
            field_label: None,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            control_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            field_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            increment_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            decrement_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            style,
            value: 0.0,
            min: None,
            max: None,
            step: 1.0,
            format: None,
            prefix: String::new(),
            prefix_color: None,
            suffix: String::new(),
            caret_rect: Cell::new(None),
            caret_stamp: Cell::new(None),
            hovered: None,
            active: None,
            dragging: false,
            drag_origin: Vec2::ZERO,
            scrub_value: 0.0,
            scrub_fine: false,
            drag_to_adjust: false,
            field_text_mode: false,
            drag_moved: false,
            pointer_selecting: false,
            buffer_modified: false,
            text_geometry: RefCell::new(None),
            painted_geometry: RefCell::new(None),
            text_scroll: Cell::new(0.0),
            drag_start_value: 0.0,
            focused: false,
            focus_visible: false,
            edit_buffer: String::new(),
            composition_pending: false,
            edit_revision: 0,
            edit_session: false,
            edit_session_value: 0.,
            submitted_value: None,
            cursor: 0,
            selection_anchor: None,
            enabled: true,
            read_only: false,
            error: None,
            motion: InteractionMotion::default(),
            spinner_motion: InteractionMotion::default(),
            upper_motion: InteractionMotion::default(),
            lower_motion: InteractionMotion::default(),
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        };
        input.sync_buffer_with_value();
        input
    }

    /// 返回当前数字运行值，不解析未确认文本缓冲区。
    pub fn value(&self) -> f64 {
        self.value
    }

    /// 按与 set_value 相同的约束归一化宿主值，不修改控件状态。
    pub fn normalize_value(&self, value: f64) -> f64 {
        if value.is_finite() {
            self.clamp_value(value)
        } else {
            self.value
        }
    }

    /// 按有限值与上下限静默设置运行值；相同回显保留草稿，实际变化替换文本缓冲区。
    pub fn set_value(&mut self, value: f64) {
        let clamped = self.normalize_value(value);
        if self.value != clamped {
            self.value = clamped;
            // 权威值变化会替换当前草稿，聚焦期间也如此。
            // 重复设置相同值保留进行中的草稿。
            self.sync_buffer_with_value();
            self.dirty = true;
        }
    }

    /// 保存可选上下限，再按同一约束重新接纳当前运行值，不产生用户动作。
    pub fn set_bounds(&mut self, min: Option<f64>, max: Option<f64>) {
        self.min = min;
        self.max = max;
        self.set_value(self.value);
    }

    /// 仅接受有限正步长；有效更新结束当前拖动，必要时约束运行值。
    pub fn set_step(&mut self, step: f64) {
        if step.is_finite() && step > 0.0 {
            self.step = step;
            if self.dragging {
                self.dragging = false;
            }
            let clamped = self.clamp_value(self.value);
            if self.value != clamped {
                self.value = clamped;
                if !self.focused {
                    self.sync_buffer_with_value();
                }
                self.dirty = true;
            }
        }
    }

    /// 兼容设置：右侧按钮拖动始终按完整 `step` 调整。
    /// 文本选择不会改值，旧接口传入 `false` 时也遵守此规则。
    pub fn set_drag_snap_to_step(&mut self, _snap: bool) {}

    pub fn drag_snap_to_step(&self) -> bool {
        true
    }

    /// 设置显示格式，支持以下十进制模式：
    /// `0.00`、`#.##`、`%.2f` 和 `{:.2}`。未指定格式时，整数不显示小数部分，
    /// 其他值最多显示六位小数，或按步长精度显示。
    /// `roundtrip` 用最短形式保留有限值，
    /// 极小／极大数量级使用科学计数法。
    pub fn set_format(&mut self, format: impl Into<String>) {
        let format = format.into();
        let format = format.trim();
        let next = (!format.is_empty()).then(|| format.to_owned());
        if self.format != next {
            self.format = next;
            self.sync_buffer_with_value();
        }
    }

    /// 返回当前显示格式配置。
    pub fn format(&self) -> Option<&str> {
        self.format.as_deref()
    }

    /// 设置固定的前置标签列，独立于数字编辑缓冲区。
    /// 空前缀会移除此列；点击该列将文本光标置于开头。
    pub fn set_prefix(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.prefix != text {
            self.prefix = text;
            self.caret_rect.set(None);
            self.dirty = true;
        }
    }

    /// 返回独立于数字缓冲区的前置标签。
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// 覆盖前置标签颜色；禁用字段使用主题的禁用文字色。
    pub fn set_prefix_color(&mut self, color: Color32) {
        if self.prefix_color != Some(color) {
            self.prefix_color = Some(color);
            self.dirty = true;
        }
    }

    /// 非编辑状态下，在格式化数字后追加仅供显示的单位。
    /// 单位不参与解析、文本选择或剪贴板内容。
    pub fn set_suffix(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.suffix != text {
            self.suffix = text;
            self.dirty = true;
        }
    }

    /// 返回仅用于显示的后置单位。
    pub fn suffix(&self) -> &str {
        &self.suffix
    }

    fn prefix_column_width(&self, measured_width: f32) -> f32 {
        if self.prefix.is_empty() {
            0.0
        } else {
            // 即使使用比例字体，X、Y、Z 仍占相同列宽。
            measured_width.max(self.style.font_size) + 6.0
        }
    }

    fn arrange_regions(&mut self, new_bounds: Rect, control_height: f32) {
        self.caret_rect.set(None);
        let origin = new_bounds.min;
        if self.bounds != new_bounds {
            self.bounds = new_bounds;
            self.dirty = true;
        }

        let new_control_bounds = Rect::from_min_max(
            origin,
            Vec2::new(new_bounds.max.x, origin.y + control_height),
        );
        if self.control_bounds != new_control_bounds {
            self.control_bounds = new_control_bounds;
            self.dirty = true;
        }

        let spinner_width = self.style.spinner_width.min(self.control_bounds.width());
        let field_max_x =
            (self.control_bounds.max.x - spinner_width).max(self.control_bounds.min.x);
        let new_field_bounds = Rect::from_min_max(
            Vec2::new(self.control_bounds.min.x, self.control_bounds.min.y),
            Vec2::new(field_max_x, self.control_bounds.max.y),
        );
        if self.field_bounds != new_field_bounds {
            self.field_bounds = new_field_bounds;
            self.dirty = true;
        }

        if spinner_width > 0.0 && control_height > 0.0 {
            let spinner_min_x = new_field_bounds.max.x;
            let spinner_max_x = self.control_bounds.max.x;
            let spinner_rect = Rect::from_min_max(
                Vec2::new(spinner_min_x, self.control_bounds.min.y),
                Vec2::new(spinner_max_x, self.control_bounds.max.y),
            );
            let half = spinner_rect.height() * 0.5;
            self.increment_bounds = Rect::from_min_max(
                spinner_rect.min,
                Vec2::new(spinner_rect.max.x, spinner_rect.min.y + half),
            );
            self.decrement_bounds = Rect::from_min_max(
                Vec2::new(spinner_rect.min.x, spinner_rect.min.y + half),
                spinner_rect.max,
            );
        } else {
            let collapsed = Rect::from_min_max(self.control_bounds.max, self.control_bounds.max);
            self.increment_bounds = collapsed;
            self.decrement_bounds = collapsed;
        }

        let clamped_cursor = self.cursor.min(self.edit_buffer.len());
        if self.cursor != clamped_cursor {
            self.cursor = clamped_cursor;
            self.dirty = true;
        }
        self.layout_dirty = false;
    }

    fn is_editing(&self) -> bool {
        self.focused
            && self.enabled
            && !self.read_only
            && (!self.drag_to_adjust || self.field_text_mode || self.focus_visible)
    }

    /// 返回控件当前可用状态。
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// 切换可用性并提高编辑代际；禁用时退役编辑、拖动、文本选择和焦点，恢复运行值文本。
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled == enabled {
            return;
        }
        self.edit_revision = self.edit_revision.wrapping_add(1);
        self.enabled = enabled;
        if !enabled {
            self.hovered = None;
            self.active = None;
            self.pointer_selecting = false;
            self.edit_session = false;
            self.dragging = false;
            self.focused = false;
            self.focus_visible = false;
            self.sync_buffer_with_value();
            self.motion.snap_to(false, false, false);
        }
        self.dirty = true;
    }

    /// 取消所有者或依据已过期的手势，不改变可用性，也不抢占焦点。
    /// 此操作不提交数值，也不发出 ValueChanged 动作。
    pub fn cancel_edit(&mut self) {
        self.edit_session = false;
        self.field_text_mode = false;
        self.pointer_selecting = false;
        self.active = None;
        self.dragging = false;
        self.sync_buffer_with_value();
    }

    /// 返回数字字段当前只读状态。
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// 切换只读状态并提高编辑代际；清除编辑与指针暂态，恢复运行值文本但不抢占焦点。
    pub fn set_read_only(&mut self, read_only: bool) {
        if self.read_only != read_only {
            self.edit_revision = self.edit_revision.wrapping_add(1);
            self.read_only = read_only;
            self.pointer_selecting = false;
            self.edit_session = false;
            self.active = None;
            self.dragging = false;
            self.sync_buffer_with_value();
            self.dirty = true;
        }
    }

    /// 返回当前逻辑焦点状态。
    pub fn is_focused(&self) -> bool {
        self.focused
    }

    /// 仅在存在实际数字草稿或未确认 IME 组合文本时返回 true。
    /// 单纯聚焦、导航、选择或显示舍入不算编辑。
    pub fn has_unconfirmed_edit(&self) -> bool {
        self.is_editing()
            && (self.composition_pending
                || self.buffer_modified
                || (self.dragging && self.value.to_bits() != self.drag_start_value.to_bits()))
    }

    /// 返回当前是否需要绘制键盘焦点环。
    pub fn is_focus_visible(&self) -> bool {
        self.focus_visible
    }

    /// 返回当前错误说明。
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// 裁剪错误说明首尾空白；空文本等价于清除错误，实际变化请求布局与绘制。
    pub fn set_error(&mut self, message: impl Into<String>) {
        let message = message.into();
        let message = message.trim();
        if message.is_empty() {
            self.clear_error();
            return;
        }
        if self.error.as_deref() != Some(message) {
            self.error = Some(message.to_string());
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 清除错误说明，仅在原有错误存在时请求布局与绘制。
    pub fn clear_error(&mut self) {
        if self.error.take().is_some() {
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &InputNumberStyle {
        &self.style
    }

    /// 取得完整可变样式并退出主题与声明式样式管理；访问即请求布局与绘制，即使调用方不改值。
    pub fn style_mut(&mut self) -> &mut InputNumberStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    pub(crate) fn advance_motion(&mut self, delta_seconds: f32, theme: MotionTheme) {
        if self.motion.update(
            self.enabled
                && matches!(
                    self.hovered,
                    Some(InputRegion::Field | InputRegion::Increment | InputRegion::Decrement)
                ),
            self.enabled && self.dragging,
            self.enabled && self.focus_visible,
            delta_seconds,
            theme,
        ) {
            self.dirty = true;
        }
        let visible = self.enabled && !self.read_only && (self.hovered.is_some() || self.dragging);
        self.dirty |= self
            .spinner_motion
            .update(visible, false, false, delta_seconds, theme);
        self.dirty |= self.upper_motion.update(
            visible && self.hovered == Some(InputRegion::Increment),
            false,
            false,
            delta_seconds,
            theme,
        );
        self.dirty |= self.lower_motion.update(
            visible && self.hovered == Some(InputRegion::Decrement),
            false,
            false,
            delta_seconds,
            theme,
        );
    }

    fn spinner_rects(&self) -> (Rect, Rect) {
        let split = self.control_bounds.min.y
            + self.control_bounds.height()
                * (0.5 + 0.1 * self.upper_motion.hover() - 0.1 * self.lower_motion.hover());
        (
            Rect::from_min_max(
                self.increment_bounds.min,
                Vec2::new(self.increment_bounds.max.x, split),
            ),
            Rect::from_min_max(
                Vec2::new(self.decrement_bounds.min.x, split),
                self.decrement_bounds.max,
            ),
        )
    }

    fn error_height(&self) -> f32 {
        if self.has_error() {
            self.style.error_gap + self.style.error_font_size * 1.2
        } else {
            0.0
        }
    }

    fn has_error(&self) -> bool {
        self.enabled
            && self
                .error
                .as_deref()
                .is_some_and(|error| !error.trim().is_empty())
    }

    fn sync_buffer_with_value(&mut self) {
        self.composition_pending = false;
        self.edit_revision = self.edit_revision.wrapping_add(1);
        // 显示精度变化不算编辑；用户实际修改数字缓冲区之前，
        // Enter／失焦必须精确保留已接受值的可回读精度。
        self.buffer_modified = false;
        self.edit_buffer = self.format_value();
        self.cursor = self.edit_buffer.len();
        self.selection_anchor = None;
        self.dirty = true;
    }

    fn format_value(&self) -> String {
        if self.format.as_deref() == Some("roundtrip") {
            return if self.value != 0. && (self.value.abs() < 1e-6 || self.value.abs() >= 1e12) {
                format!("{:e}", self.value)
            } else {
                self.value.to_string()
            };
        }
        if self.format.is_none()
            && self.value != 0.0
            && (self.value.abs() < 1e-6 || self.value.abs() >= 1e12)
        {
            let scientific = format!("{:.6e}", self.value);
            if let Some((mantissa, exponent)) = scientific.split_once('e') {
                return format!(
                    "{}e{exponent}",
                    mantissa.trim_end_matches('0').trim_end_matches('.')
                );
            }
            return scientific;
        }
        let decimals = self
            .format
            .as_deref()
            .and_then(decimal_places)
            .unwrap_or_else(|| {
                decimal_parts(self.step)
                    .map(|(_, e)| (-e).max(6) as usize)
                    .unwrap_or(6)
                    .min(15)
            })
            .min(100);
        let mut text = format!(
            "{value:.decimals$}",
            value = self.value,
            decimals = decimals
        );
        if let Some((_, fraction)) = self
            .format
            .as_deref()
            .and_then(|pattern| pattern.split_once('.'))
            && fraction.chars().all(|ch| matches!(ch, '0' | '#'))
            && let Some(dot) = text.find('.')
        {
            let required = fraction.trim_end_matches('#').len().min(decimals);
            while text.len() > dot + 1 + required && text.ends_with('0') {
                text.pop();
            }
            if text.ends_with('.') {
                text.pop();
            }
        }
        if self.format.is_none() && text.contains('.') {
            while text.ends_with('0') {
                text.pop();
            }
            if text.ends_with('.') {
                text.pop();
            }
            if text == "-0" {
                text = "0".into();
            }
        }
        text
    }

    fn clamp_value(&self, value: f64) -> f64 {
        let mut clamped = value;
        if let Some(min) = self.min
            && clamped < min
        {
            clamped = min;
        }
        if let Some(max) = self.max
            && clamped > max
        {
            clamped = max;
        }
        clamped
    }

    fn effective_step(&self) -> f64 {
        self.step
    }

    fn hit_test(&self, position: Vec2) -> Option<InputRegion> {
        let (upper, lower) = self.spinner_rects();
        if rect_contains(upper, position) {
            Some(InputRegion::Increment)
        } else if rect_contains(lower, position) {
            Some(InputRegion::Decrement)
        } else if rect_contains(self.field_bounds, position) {
            Some(InputRegion::Field)
        } else {
            None
        }
    }

    fn adjust_by_step(&mut self, direction: f64) -> Option<InputNumberEvent> {
        if !self.enabled || self.read_only {
            return None;
        }
        let next = self.clamp_value(decimal_step(self.value, self.effective_step(), direction));
        if !next.is_finite() {
            return None;
        }
        if next != self.value {
            self.value = next;
            self.sync_buffer_with_value();
            self.dirty = true;
            if direction > 0.0 {
                Some(InputNumberEvent::Incremented(self.value))
            } else {
                Some(InputNumberEvent::Decremented(self.value))
            }
        } else {
            None
        }
    }

    /// 设置数字文本区是否支持横向拖动调值，默认关闭。
    pub fn set_drag_to_adjust(&mut self, enabled: bool) {
        self.drag_to_adjust = enabled;
        self.field_text_mode = false;
    }

    /// 返回文本区横向拖动调值的配置。
    pub fn drag_to_adjust(&self) -> bool {
        self.drag_to_adjust
    }

    fn drag_steps(&self, position: Vec2) -> f64 {
        let sensitivity =
            if self.style.drag_sensitivity.is_finite() && self.style.drag_sensitivity > 0.0 {
                self.style.drag_sensitivity
            } else {
                8.0
            };
        f64::from((self.drag_origin.y - position.y) / sensitivity).trunc()
    }

    fn field_drag_enabled(&self) -> bool {
        self.drag_to_adjust && !self.field_text_mode && self.enabled && !self.read_only
    }

    fn starts_field_drag(&self, position: Vec2) -> bool {
        self.field_drag_enabled()
            && self.active == Some(InputRegion::Field)
            && !self.dragging
            && (position.x - self.drag_origin.x).abs() >= 3.0
    }

    fn update_drag_value(&mut self, position: Vec2) -> Option<InputNumberEvent> {
        if !self.dragging || self.read_only || !self.enabled {
            return None;
        }
        let target = if self.active == Some(InputRegion::Field) {
            self.scrub_target(position.x)
        } else {
            let increments = self.drag_steps(position);
            self.drag_moved |= increments != 0.0;
            self.clamp_value(decimal_step(
                self.drag_start_value,
                self.effective_step(),
                increments,
            ))
        };
        if target.is_finite() && target != self.value {
            self.value = target;
            self.sync_buffer_with_value();
            Some(InputNumberEvent::Changed(self.value))
        } else {
            None
        }
    }

    fn scrub_target(&mut self, x: f32) -> f64 {
        let delta = f64::from(x - self.drag_origin.x);
        if delta == 0.0 || !delta.is_finite() {
            return self.value;
        }
        let integer = self.effective_step() >= 1.0;
        let precision = self.effective_step().min(1.0);
        let magnitude = self.scrub_value.abs();
        // 每个逻辑像素推进当前数量级的一步，Shift 降至十分之一。
        let mut step = if magnitude < 10.0 * precision {
            precision
        } else {
            10.0_f64.powf(magnitude.log10().floor() - 1.0)
        };
        if self.scrub_fine {
            step *= 0.1;
        }
        if integer {
            step = step.max(1.0);
        }
        self.scrub_value = self.clamp_value(self.scrub_value + delta * step);
        self.drag_origin.x = x;
        let scale = 10.0_f64.powf((-precision.log10().floor()).clamp(0.0, 100.0));
        self.clamp_value((self.scrub_value * scale).round() / scale)
    }

    fn text_origin(&self) -> Vec2 {
        let prefix = if self.prefix.is_empty() {
            0.0
        } else {
            let Ok(layout) = super::widget::editing_text_layout_with_request(
                &self.prefix,
                self.style.font_size,
                None,
                &crate::font::FontRequest::default(),
            ) else {
                self.text_geometry.borrow_mut().take();
                self.caret_rect.set(None);
                return Vec2::ZERO;
            };
            self.prefix_column_width(layout.bounds.width())
        };
        Vec2::new(
            self.field_bounds.min.x + self.style.padding.x + prefix - self.text_scroll.get(),
            self.field_bounds.min.y + self.style.padding.y,
        )
    }

    fn cache_geometry(
        &self,
        text: &str,
        layout: &crate::font::MeasuredText,
        origin: Vec2,
        placement_reusable: bool,
    ) {
        // 前缀度量也决定文本起点；任一测量发生临时失败时，
        // 即使目录标记未变化，也必须重试。
        *self.text_geometry.borrow_mut() = (placement_reusable && layout.is_reusable())
            .then(|| self.make_geometry(text, layout, origin));
    }

    fn make_geometry(
        &self,
        text: &str,
        layout: &crate::font::MeasuredText,
        origin: Vec2,
    ) -> NumberGeometry {
        NumberGeometry {
            text: text.to_owned(),
            field: self.field_bounds,
            font_size: self.style.font_size,
            padding: self.style.padding,
            prefix: self.prefix.clone(),
            geometry: Arc::clone(&layout.geometry),
            stamp: layout.stamp,
            origin,
        }
    }

    fn geometry_matches(&self, cache: &NumberGeometry) -> bool {
        cache.text == self.edit_buffer
            && cache.field == self.field_bounds
            && cache.font_size == self.style.font_size
            && cache.padding == self.style.padding
            && cache.prefix == self.prefix
            && cache.stamp == super::widget::font_measurement_stamp()
    }

    fn cursor_from_pointer(&self, position: Vec2) -> usize {
        if let Some(cache) = self.painted_geometry.borrow().as_ref()
            && self.geometry_matches(cache)
        {
            return cache
                .geometry
                .hit_test(position - cache.origin)
                .min(self.edit_buffer.len());
        }
        let cache = self.text_geometry.borrow();
        if let Some(cache) = cache.as_ref()
            && self.geometry_matches(cache)
        {
            return cache
                .geometry
                .hit_test(position - cache.origin)
                .min(self.edit_buffer.len());
        }
        drop(cache);
        let Ok(layout) = super::widget::editing_text_layout_with_request(
            &self.edit_buffer,
            self.style.font_size,
            None,
            &crate::font::FontRequest::default(),
        ) else {
            self.text_geometry.borrow_mut().take();
            self.caret_rect.set(None);
            return 0;
        };
        layout
            .geometry
            .hit_test(position - self.text_origin())
            .min(self.edit_buffer.len())
    }

    fn edited_buffer_changes_value(&self) -> bool {
        self.buffer_modified
            && self
                .edit_buffer
                .trim()
                .parse::<f64>()
                .ok()
                .is_some_and(|value| value.is_finite() && value != self.value)
    }

    /// 解析并接纳有效文本候选，无效或非有限输入恢复运行值文本，不冒充有效提交。
    fn commit_edit_buffer(&mut self) -> Option<InputNumberEvent> {
        if !self.buffer_modified {
            return None;
        }
        let trimmed = self.edit_buffer.trim();
        if trimmed.is_empty() || trimmed == "-" || trimmed == "." || trimmed == "-." {
            self.sync_buffer_with_value();
            return None;
        }
        if let Ok(parsed) = trimmed.parse::<f64>()
            && parsed.is_finite()
        {
            let clamped = self.clamp_value(parsed);
            if clamped != self.value {
                self.value = clamped;
                self.sync_buffer_with_value();
                self.dirty = true;
                return Some(InputNumberEvent::Changed(self.value));
            }
        }
        self.sync_buffer_with_value();
        None
    }

    /// ASCII 数字编辑缓冲区内已选择的字节范围。
    pub fn selection_range(&self) -> Option<Range<usize>> {
        let anchor = self.selection_anchor?;
        (anchor != self.cursor).then(|| anchor.min(self.cursor)..anchor.max(self.cursor))
    }

    fn delete_selection(&mut self) -> bool {
        let Some(range) = self.selection_range() else {
            // Shift 导航可使光标回到锚点；普通删除在移动光标或缩短缓冲区前，
            // 必须清除该已折叠的选择锚点。
            self.selection_anchor = None;
            return false;
        };
        self.cursor = range.start;
        self.edit_buffer.drain(range);
        self.selection_anchor = None;
        true
    }

    fn collapse_selection(&mut self, to_end: bool) -> bool {
        let Some(range) = self.selection_range() else {
            return false;
        };
        self.cursor = if to_end { range.end } else { range.start };
        self.selection_anchor = None;
        true
    }

    fn apply_text_edit(&mut self, edit: &TextEditState) -> bool {
        if !self.read_only {
            if let Some(preedit) = &edit.preedit {
                self.composition_pending = !preedit.is_empty();
            }
            if edit.insert.is_some() {
                self.composition_pending = false;
            }
        }
        self.edit_revision = self.edit_revision.wrapping_add(1);
        let before = (self.cursor, self.selection_anchor);
        let mut changed = false;
        if edit.select_all {
            self.selection_anchor = Some(0);
            self.cursor = self.edit_buffer.len();
        }
        if !self.read_only {
            if let Some(insert) = &edit.insert {
                // 按替换后实际保留的文本验证；被选中的小数点与符号
                // 不得抑制新数值中的小数点与符号。
                let range = self.selection_range().unwrap_or(self.cursor..self.cursor);
                let mut remaining = self.edit_buffer.clone();
                remaining.drain(range.clone());
                let sanitized = sanitize_insert(&remaining, range.start, insert);
                if !sanitized.is_empty() {
                    self.edit_buffer.replace_range(range.clone(), &sanitized);
                    self.cursor = range.start + sanitized.len();
                    self.selection_anchor = None;
                    changed = true;
                }
            }
            let mut backspace = edit.backspace;
            if backspace > 0 && self.delete_selection() {
                backspace -= 1;
                changed = true;
            }
            for _ in 0..backspace {
                if self.cursor > 0 {
                    self.cursor -= 1;
                    self.edit_buffer.remove(self.cursor);
                    changed = true;
                }
            }
            let mut delete = edit.delete;
            if delete > 0 && self.delete_selection() {
                delete -= 1;
                changed = true;
            }
            for _ in 0..delete {
                if self.cursor < self.edit_buffer.len() {
                    self.edit_buffer.remove(self.cursor);
                    changed = true;
                }
            }
        }
        let navigating =
            edit.move_left > 0 || edit.move_right > 0 || edit.move_to_start || edit.move_to_end;
        if navigating {
            if edit.extend_selection {
                self.selection_anchor.get_or_insert(self.cursor);
            }
            for _ in 0..edit.move_left {
                if edit.extend_selection || !self.collapse_selection(false) {
                    self.cursor = self.cursor.saturating_sub(1);
                }
            }
            for _ in 0..edit.move_right {
                if edit.extend_selection || !self.collapse_selection(true) {
                    self.cursor = (self.cursor + 1).min(self.edit_buffer.len());
                }
            }
            if edit.move_to_start {
                self.cursor = 0;
            }
            if edit.move_to_end {
                self.cursor = self.edit_buffer.len();
            }
            if !edit.extend_selection {
                self.selection_anchor = None;
            }
        }
        self.buffer_modified |= changed;
        changed || before != (self.cursor, self.selection_anchor)
    }

    /// 处理数字文本与步进按钮输入，返回本次数字变化；编辑生命周期由统一路由回执承载。
    pub fn update_interaction(&mut self, interaction: EventState) -> InputNumberEvent {
        self.submitted_value = None;
        let mut result = InputNumberEvent::None;

        if !self.enabled {
            if self.hovered.is_some()
                || self.focused
                || self.focus_visible
                || self.dragging
                || self.active.is_some()
            {
                self.hovered = None;
                self.active = None;
                self.dragging = false;
                self.focused = false;
                self.focus_visible = false;
                self.dirty = true;
            }
            return InputNumberEvent::None;
        }

        // 先聚焦再做指针命中测试，防止格式化清除新选择。
        if !self.focused && interaction.focus {
            self.focused = true;
            if !self.field_text_mode {
                self.sync_buffer_with_value();
            }
        }
        if let Some(pointer) = interaction.pointer {
            let region = self.hit_test(pointer.position);
            if self.hovered != region {
                self.hovered = region;
                self.dirty = true;
            }
            if pointer.pressed && self.active.is_none() {
                self.active = region;
                self.edit_revision = self.edit_revision.wrapping_add(1);
                if region == Some(InputRegion::Field) {
                    if self.field_drag_enabled() {
                        self.drag_origin = pointer.position;
                    } else {
                        self.cursor = self.cursor_from_pointer(pointer.position);
                        self.selection_anchor = Some(self.cursor);
                        self.pointer_selecting = true;
                    }
                } else if region.is_some() && !self.read_only {
                    // 应用步进前，先按已输入值延续文本草稿。
                    result = self.commit_edit_buffer().unwrap_or(result);
                    self.dragging = true;
                    self.drag_moved = false;
                    self.drag_origin = pointer.position;
                    self.drag_start_value = self.value;
                    self.selection_anchor = None;
                }
                self.dirty = true;
            }
            if self.pointer_selecting {
                let cursor = self.cursor_from_pointer(pointer.position);
                if self.cursor != cursor {
                    self.cursor = cursor;
                    self.edit_revision = self.edit_revision.wrapping_add(1);
                    self.dirty = true;
                }
            }
            // 单击仍定位文本光标，横移达到一个完整步长才开始调值。
            if self.starts_field_drag(pointer.position) {
                result = self.commit_edit_buffer().unwrap_or(result);
                self.dragging = true;
                self.drag_start_value = self.value;
                self.scrub_value = self.value;
                self.selection_anchor = None;
            }
            if self.dragging {
                result = self.update_drag_value(pointer.position).unwrap_or(result);
            }
            if pointer.released {
                if self.field_drag_enabled()
                    && self.active == region
                    && region == Some(InputRegion::Field)
                    && !self.dragging
                {
                    self.field_text_mode = true;
                    self.cursor = self.edit_buffer.len();
                    self.selection_anchor = Some(0);
                }
                if !self.drag_moved && self.active == region {
                    if self.active == Some(InputRegion::Increment) {
                        result = self.adjust_by_step(1.0).unwrap_or(result);
                    } else if self.active == Some(InputRegion::Decrement) {
                        result = self.adjust_by_step(-1.0).unwrap_or(result);
                    }
                }
                self.active = None;
                self.dragging = false;
                self.pointer_selecting = false;
                self.drag_moved = false;
                self.dirty = true;
            }
        }

        if self.focused != interaction.focus {
            self.focused = interaction.focus;
            self.dirty = true;
            if self.focused {
                self.sync_buffer_with_value();
            } else {
                self.field_text_mode = false;
                self.active = None;
                self.dragging = false;
                self.pointer_selecting = false;
                if !self.read_only {
                    if let Some(event) = self.commit_edit_buffer() {
                        result = event;
                    }
                }
                self.sync_buffer_with_value();
            }
        }

        if self.focus_visible != interaction.focus_visible {
            self.focus_visible = interaction.focus_visible;
            self.dirty = true;
        }

        if self.focused
            && !self.dragging
            && let Some(edit) = interaction.text_edit
        {
            if edit.move_up > 0 || edit.move_down > 0 {
                if !self.read_only {
                    result = self.commit_edit_buffer().unwrap_or(result);
                    result = self
                        .adjust_by_step(edit.move_up as f64 - edit.move_down as f64)
                        .unwrap_or(result);
                }
            } else if self.apply_text_edit(&edit) {
                self.dirty = true;
            }
            if edit.submit && !self.read_only && !self.composition_pending {
                self.field_text_mode = false;
                self.submitted_value = if self.buffer_modified {
                    self.edit_buffer
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite())
                        .map(|v| self.clamp_value(v))
                } else {
                    Some(self.value)
                };
            }
            if edit.submit
                && !self.read_only
                && !self.composition_pending
                && let Some(event) = self.commit_edit_buffer()
            {
                result = event;
            }
        }

        result
    }
}

fn decimal_places(format: &str) -> Option<usize> {
    if !format.is_empty() && format.chars().all(|ch| matches!(ch, '0' | '#')) {
        return Some(0);
    }
    if let Some(percent) = format.rfind('%')
        && let Some(dot) = format[percent..].find('.')
    {
        let digits = format[percent + dot + 1..]
            .chars()
            .take_while(|ch| ch.is_ascii_digit())
            .collect::<String>();
        if !digits.is_empty() {
            return digits.parse().ok();
        }
    }
    let dot = format.rfind('.')?;
    let digits = format[dot + 1..]
        .chars()
        .take_while(|ch| *ch == '0' || *ch == '#')
        .count();
    (digits > 0).then_some(digits)
}

impl Widget for InputNumber {
    fn set_field_label(&mut self, label: crate::semantics::FieldLabel) -> bool {
        self.field_label = Some(label);
        true
    }
    fn handle_event(&mut self, ctx: &mut crate::EventContext<'_>, event: &crate::UiEvent) {
        if ctx.phase() != crate::UiEventPhase::Target {
            return;
        }
        let cancelled = matches!(&event.kind,crate::UiEventKind::Pointer(p) if p.kind==crate::PointerEventKind::Cancel)
            || matches!(&event.kind,crate::UiEventKind::Key(k) if k.key==crate::UiKey::Escape)
            || matches!(&event.kind,crate::UiEventKind::Focus(f) if f.kind==crate::UiFocusEventKind::Out&&!ctx.is_window_focused());
        if cancelled {
            let had_edit = self.edit_session;
            if had_edit {
                self.value = self.edit_session_value;
            }
            self.edit_session = false;
            self.cancel_edit();
            ctx.release_pointer();
            ctx.set_cursor_icon(crate::CursorIcon::Default);
            if had_edit || self.focused {
                // 取消回执携带已恢复的规范值，绑定可按相同有序回执回收模型，
                // 避免下一次宿主投影重新安装已丢弃的拖动预览。
                ctx.emit_action_value(
                    crate::UiActionKind::EditCancelled,
                    crate::UiActionValue::Number(self.value),
                );
                ctx.stop_propagation();
            }
            return;
        }
        if let crate::UiEventKind::Pointer(p) = &event.kind {
            self.scrub_fine = p.modifiers.shift;
            if p.kind == crate::PointerEventKind::Leave {
                if !self.dragging {
                    ctx.set_cursor_icon(crate::CursorIcon::Default);
                }
                self.hovered = None;
                self.dirty = true;
            }
            if p.kind == crate::PointerEventKind::Enter
                && self.field_drag_enabled()
                && self.hit_test(p.position) == Some(InputRegion::Field)
            {
                ctx.set_cursor_icon(crate::CursorIcon::HorizontalScrub);
            }
            if p.kind == crate::PointerEventKind::Down {
                ctx.capture_pointer();
            } else if p.kind == crate::PointerEventKind::Up {
                ctx.release_pointer();
            }
        }
        if let Some(mut interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            // 取消、失焦或所有者退役后，旧持键产生的 Move 不能开启新编辑；
            // 只有路由后的 Down 才能取得新指针租约。
            if matches!(&event.kind,crate::UiEventKind::Pointer(p) if p.kind==crate::PointerEventKind::Move)
                && self.active.is_none()
                && let Some(pointer) = &mut interaction.pointer
            {
                pointer.pressed = false;
            }
            let was_text_mode = self.field_text_mode;
            let was_dragging = self.dragging;
            let update = self.apply_event_state(interaction, 0., ctx.motion_theme());
            ctx.apply_widget_update(update);
            if (!was_text_mode && self.field_text_mode)
                || (!was_dragging && self.dragging && self.active == Some(InputRegion::Field))
            {
                ctx.request_focus();
            }
            if self.drag_to_adjust
                && self.enabled
                && (self.active == Some(InputRegion::Field)
                    || (!self.dragging && self.hovered == Some(InputRegion::Field)))
            {
                let adjust = self.field_drag_enabled();
                ctx.set_cursor_icon(if adjust {
                    crate::CursorIcon::HorizontalScrub
                } else {
                    crate::CursorIcon::Text
                });
            } else if self.dragging {
                // Down 立即取得指针所有权，但仍按单击处理，
                // 直到纵向移动达到完整步进的既有阈值。
                ctx.set_cursor_icon(if self.drag_moved {
                    crate::CursorIcon::NsResize
                } else {
                    crate::CursorIcon::Default
                });
            } else if matches!(&event.kind, crate::UiEventKind::Pointer(_)) {
                ctx.set_cursor_icon(crate::CursorIcon::Default);
            }
        }
    }

    fn clipboard_snapshot(&self) -> Option<crate::ClipboardSnapshot> {
        Some(crate::ClipboardSnapshot {
            edit_revision: self.edit_revision,
            selected_text: self
                .selection_range()
                .map(|range| self.edit_buffer[range].to_owned()),
            can_cut: self.enabled
                && !self.read_only
                && !self.dragging
                && self.selection_range().is_some(),
            can_paste: self.enabled && !self.read_only && !self.dragging,
        })
    }
    fn apply_clipboard_edit(&mut self, edit: &crate::ClipboardEdit) -> Option<WidgetUpdate> {
        if edit.target.widget != self.id
            || edit.target.edit_revision != self.edit_revision
            || !self.enabled
            || self.read_only
            || self.dragging
        {
            return None;
        }
        let baseline = self.value;
        let before = self.edit_buffer.clone();
        let changed = match edit.operation {
            crate::ClipboardOperation::Paste => self.apply_text_edit(&TextEditState {
                insert: Some(edit.text.clone()?),
                ..Default::default()
            }),
            crate::ClipboardOperation::Cut => {
                self.edit_revision = self.edit_revision.wrapping_add(1);
                self.delete_selection()
            }
            crate::ClipboardOperation::Copy => return None,
        };
        self.dirty |= changed;
        let mut update = WidgetUpdate::default();
        if before != self.edit_buffer || (changed && self.edited_buffer_changes_value()) {
            self.buffer_modified = true;
            if !self.edit_session {
                self.edit_session = true;
                self.edit_session_value = baseline;
                update
                    .actions
                    .push(UiAction::new(self.id, UiActionKind::EditStarted));
            }
        }
        Some(update)
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn activation_focus_policy(&self) -> crate::ActivationFocusPolicy {
        crate::ActivationFocusPolicy::TargetPosition
    }

    fn preserves_pointer_focus_at(&self, position: Vec2) -> bool {
        self.field_drag_enabled() && self.hit_test(position) == Some(InputRegion::Field)
    }

    fn is_focusable(&self) -> bool {
        self.enabled
    }

    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if target != self.id || !self.enabled || self.read_only {
            return None;
        }
        let crate::SemanticsAction::SetValue(text) = action else {
            return None;
        };
        let value = text.parse::<f64>().ok().filter(|v| v.is_finite())?;
        let mut update = self.apply_event_state(
            EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    select_all: true,
                    insert: Some(value.to_string()),
                    submit: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
            0.,
            MotionTheme::default(),
        );
        update.actions.retain(|a| a.kind != UiActionKind::Submitted);
        Some(update)
    }

    fn semantics(&self) -> WidgetSemantics {
        self.bounded_semantics(&mut crate::SemanticsBudget::unlimited())
            .expect("unlimited built-in semantics")
    }
    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: SemanticsRole::SpinButton,
            label: budget.field_name(self.field_label.as_ref(), None)?,
            actions: if self.read_only {
                vec![]
            } else {
                vec![crate::SemanticsActionKind::SetValue]
            },
            description: budget.copy_optional_text(self.error.as_deref())?,
            value: Some(budget.copy_text(&self.value.to_string())?),
            read_only: self.read_only,
            ..WidgetSemantics::default()
        })
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(0)
    }

    fn update_frame(&mut self, delta_seconds: f32, motion_theme: MotionTheme) -> WidgetUpdate {
        self.advance_motion(delta_seconds, motion_theme);
        WidgetUpdate::default()
    }

    fn apply_event_state(
        &mut self,
        interaction: EventState,
        delta_seconds: f32,
        motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let mut interaction = interaction;
        let field_drag_begin = interaction
            .pointer
            .is_some_and(|p| self.starts_field_drag(p.position));
        let pointer_begin = field_drag_begin
            || interaction.pointer.is_some_and(|p| {
                p.pressed
                    && self.active.is_none()
                    && matches!(
                        self.hit_test(p.position),
                        Some(InputRegion::Increment | InputRegion::Decrement)
                    )
            });
        let text_begin = interaction.focus
            && interaction.text_edit.as_ref().is_some_and(|e| {
                (!e.paste_requested && e.paste.is_none() && e.insert.is_some())
                    || e.preedit.as_ref().is_some_and(|s| !s.is_empty())
                    || e.backspace > 0
                    || e.delete > 0
                    || e.move_up > 0
                    || e.move_down > 0
            });
        let buffer_before = self.edit_buffer.clone();
        let composition_before = self.composition_pending;
        let value_before = self.value;
        let mut begin =
            !self.edit_session && self.enabled && !self.read_only && (pointer_begin || text_begin);
        if begin {
            self.edit_session = true;
            self.edit_session_value = self.value;
        }
        if self.dragging && self.active == Some(InputRegion::Field) {
            interaction.text_edit = None;
        }
        let confirm = self.edit_session
            && (interaction.pointer.is_some_and(|p| p.released)
                && (self.dragging || field_drag_begin)
                || interaction.text_edit.as_ref().is_some_and(|e| {
                    (e.submit && !self.composition_pending) || e.move_up > 0 || e.move_down > 0
                })
                || (self.focused && !interaction.focus));
        let clipboard = interaction.text_edit.as_mut().map(|edit| {
            let request = (
                edit.copy,
                edit.cut,
                edit.paste_requested || edit.paste.is_some(),
                edit.paste.take(),
            );
            if request.2 {
                edit.insert = None;
            }
            edit.copy = false;
            edit.cut = false;
            edit.paste_requested = false;
            request
        });
        let event = InputNumber::update_interaction(self, interaction);
        if begin
            && !pointer_begin
            && buffer_before == self.edit_buffer
            && composition_before == self.composition_pending
            && value_before == self.value
            && !self.edited_buffer_changes_value()
        {
            // 被拒绝的文本与导航不构成作者事务；接受已舍入显示值属于实际编辑，
            // 即使显示字符没有变化也是如此。
            begin = false;
            self.edit_session = false;
        }
        let mut update = WidgetUpdate::default();
        if begin {
            update
                .actions
                .push(UiAction::new(self.id, UiActionKind::EditStarted));
        }
        if self.enabled
            && self.focused
            && !self.dragging
            && let Some((copy, cut, paste, text)) = clipboard
        {
            if (copy || cut)
                && let Some(range) = self.selection_range()
            {
                update.clipboard_intents.push(crate::ClipboardIntent {
                    source: self.id,
                    edit_revision: self.edit_revision,
                    operation: if cut && !self.read_only {
                        crate::ClipboardOperation::Cut
                    } else {
                        crate::ClipboardOperation::Copy
                    },
                    text: Some(self.edit_buffer[range].to_owned()),
                });
            }
            if paste && !self.read_only {
                update.clipboard_intents.push(crate::ClipboardIntent {
                    source: self.id,
                    edit_revision: self.edit_revision,
                    operation: crate::ClipboardOperation::Paste,
                    text,
                });
            }
        }
        self.advance_motion(delta_seconds, motion_theme);
        let scalar = match event {
            InputNumberEvent::None => None,
            InputNumberEvent::Changed(v) => Some((UiActionKind::ValueChanged, v)),
            InputNumberEvent::Incremented(v) => Some((UiActionKind::Incremented, v)),
            InputNumberEvent::Decremented(v) => Some((UiActionKind::Decremented, v)),
        };
        if let Some((kind, value)) = scalar {
            update
                .actions
                .push(UiAction::new(self.id, kind).with_value(UiActionValue::Number(value)));
        }
        // Submitted 是向运行行为公开的显式 Enter 事件，
        // 独立于通用编辑回执（后者还覆盖拖动 Up 和普通失焦）。
        if let Some(value) = self.submitted_value.take() {
            update.actions.push(
                UiAction::new(self.id, UiActionKind::Submitted)
                    .with_value(UiActionValue::Number(value)),
            );
        }
        if confirm && self.edit_session {
            self.edit_session = false;
            update.actions.push(
                UiAction::new(self.id, UiActionKind::EditConfirmed)
                    .with_value(UiActionValue::Number(self.value)),
            );
        }
        update
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(self.style.size.x, self.style.size.y + self.error_height())
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.caret_rect.set(None);
        let preferred = self.preferred_size();
        let width = preferred.x.min(max_size.x).max(0.0);
        let error_height = self.error_height();
        let control_height = (preferred.y - error_height).max(0.0);
        let total_height = (control_height + error_height).min(max_size.y);
        let control_available = (total_height - error_height).max(0.0);
        let control_height = control_available.min(control_height).max(0.0);

        self.arrange_regions(
            Rect::from_min_max(origin, origin + Vec2::new(width, total_height)),
            control_height,
        );
    }

    fn layout_support(&self) -> crate::layout::LayoutSupport {
        crate::layout::LayoutSupport::Slot
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        let error = if rect.height() >= self.style.size.y + self.error_height() {
            self.error_height()
        } else {
            0.
        };
        self.arrange_regions(rect, (rect.height() - error).max(0.));
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let _export_restore = renderer
            .is_recording_widgets()
            .then(|| RestoreNumberExport {
                input: self,
                caret: self.caret_rect.get(),
                caret_stamp: self.caret_stamp.get(),
                query: self.text_geometry.borrow().clone(),
                painted: self.painted_geometry.borrow().clone(),
                scroll: self.text_scroll.get(),
            });
        self.caret_rect.set(None);
        self.painted_geometry.borrow_mut().take();
        let mut painted_candidate = None;
        let mut border_color = if !self.enabled {
            self.style.border_disabled
        } else if self.focus_visible {
            self.style.focused_border_color
        } else {
            self.style.border_color
        };

        let (field_background, text_color) = if !self.enabled {
            (self.style.background_disabled, self.style.text_disabled)
        } else if self.read_only {
            (self.style.background_read_only, self.style.text_read_only)
        } else {
            let background = lerp_color(
                lerp_color(
                    self.style.background_color,
                    self.style.background_hover,
                    self.motion.hover(),
                ),
                self.style.background_focus,
                self.motion.press(),
            );
            let background =
                lerp_color(background, self.style.background_focus, self.motion.focus());
            (background, self.style.text_color)
        };

        if self.has_error() {
            border_color = self.style.border_error;
        };

        if self.motion.focus() > 0.0 {
            let focus_extent = self.style.focus_ring_gap + self.style.focus_ring_width * 0.5;
            renderer.draw_rounded_rect_aa(
                expand_rect(self.control_bounds, focus_extent),
                expand_radii(self.style.corner_radii, focus_extent),
                None,
                Some(StrokeStyle::new(
                    multiply_alpha(self.style.focus_ring_color, self.motion.focus()),
                    self.style.focus_ring_width,
                )),
            );
        }

        renderer.draw_rounded_rect_aa(
            self.control_bounds,
            self.style.corner_radii,
            Some(field_background),
            None,
        );
        let visibility = self.spinner_motion.hover();
        if self.style.spinner_width > 0.0 && self.enabled && !self.read_only && visibility > 0.0 {
            let (upper, lower) = self.spinner_rects();
            let mut spinner_style = self.style.clone();
            spinner_style.spinner_background = multiply_alpha(field_background, visibility);
            spinner_style.spinner_hover_background =
                multiply_alpha(self.style.spinner_hover_background, visibility);
            spinner_style.spinner_pressed_background =
                multiply_alpha(self.style.spinner_pressed_background, visibility);
            draw_spinner_button(
                renderer,
                upper,
                true,
                &spinner_style,
                SpinnerInteraction {
                    hovered: self.hovered == Some(InputRegion::Increment),
                    pressed: self.active == Some(InputRegion::Increment),
                    hover_amount: self.upper_motion.hover(),
                    press_amount: self.motion.press(),
                    opacity: visibility,
                },
            );
            draw_spinner_button(
                renderer,
                lower,
                false,
                &spinner_style,
                SpinnerInteraction {
                    hovered: self.hovered == Some(InputRegion::Decrement),
                    pressed: self.active == Some(InputRegion::Decrement),
                    hover_amount: self.lower_motion.hover(),
                    press_amount: self.motion.press(),
                    opacity: visibility,
                },
            );
            let color = multiply_alpha(self.style.spinner_separator_color, visibility);
            let width = self.style.separator_width.max(0.0);
            let inset = self.style.border_width.max(0.0);
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(self.field_bounds.max.x, self.control_bounds.min.y + inset),
                    Vec2::new(
                        self.field_bounds.max.x + width,
                        self.control_bounds.max.y - inset,
                    ),
                ),
                Some(color),
                None,
            );
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(self.field_bounds.max.x + width, lower.min.y),
                    Vec2::new(self.control_bounds.max.x - inset, lower.min.y + width),
                ),
                Some(color),
                None,
            );
        }

        // 先绘制内部步进按钮表面，最后绘制外描边，
        // 防止不透明的悬停／按压填充覆盖描边。
        if self.style.border_width > 0.0 {
            let half = self.style.border_width * 0.5;
            let border_bounds = Rect::from_min_max(
                self.control_bounds.min + Vec2::splat(half),
                self.control_bounds.max - Vec2::splat(half),
            );
            renderer.draw_rounded_rect_aa(
                border_bounds,
                self.style.corner_radii.shrink(half),
                None,
                Some(StrokeStyle::new(border_color, self.style.border_width)),
            );
        }

        let mut text_rect = Rect::from_min_max(
            Vec2::new(
                self.field_bounds.min.x + self.style.padding.x,
                self.field_bounds.min.y + self.style.padding.y,
            ),
            Vec2::new(
                self.field_bounds.max.x - self.style.padding.x,
                self.field_bounds.max.y - self.style.padding.y,
            ),
        );
        let mut prefix_reusable = true;
        if !self.prefix.is_empty() && text_rect.width() > 0.0 && text_rect.height() > 0.0 {
            let Ok(prefix_layout) = renderer.measure_text_with_request(
                &self.prefix,
                self.style.font_size,
                crate::font::TextLayoutOptions::default(),
                &crate::font::FontRequest::default(),
            ) else {
                self.text_geometry.borrow_mut().take();
                self.caret_rect.set(None);
                return;
            };
            prefix_reusable = prefix_layout.is_reusable();
            let prefix_size = prefix_layout.bounds.size();
            let origin = Vec2::new(
                text_rect.min.x,
                text_rect.min.y + (text_rect.height() - prefix_size.y).max(0.0) * 0.5,
            );
            let column = self.prefix_column_width(prefix_layout.bounds.width());
            let prefix_clip = Rect::from_min_max(
                text_rect.min,
                Vec2::new(
                    (text_rect.min.x + column - 6.0).min(text_rect.max.x),
                    text_rect.max.y,
                ),
            );
            renderer.push_clip(prefix_clip);
            let draw_result = renderer.draw_measured_text(
                &prefix_layout,
                origin,
                if self.enabled {
                    self.prefix_color.unwrap_or(text_color)
                } else {
                    self.style.text_disabled
                },
            );
            renderer.pop_clip();
            if draw_result.is_err() {
                self.text_geometry.borrow_mut().take();
                self.caret_rect.set(None);
                return;
            }
            text_rect.min.x = (text_rect.min.x + column).min(text_rect.max.x);
        }
        if text_rect.max.x > text_rect.min.x && text_rect.max.y > text_rect.min.y {
            let display_value = if self.focused {
                self.edit_buffer.clone()
            } else {
                self.format_value()
            };
            let Ok(text_layout) = renderer.measure_text_with_request(
                &display_value,
                self.style.font_size,
                crate::font::TextLayoutOptions::default(),
                &crate::font::FontRequest::default(),
            ) else {
                self.text_geometry.borrow_mut().take();
                self.caret_rect.set(None);
                return;
            };
            let text_size = text_layout.bounds.size();
            let mut text_origin = Vec2::new(
                text_rect.min.x,
                text_rect.min.y + (text_rect.height() - text_size.y).max(0.0) * 0.5,
            );
            let scroll = if self.focused {
                let caret = text_layout
                    .geometry
                    .caret(self.cursor.min(display_value.len()))
                    .min
                    .x;
                let width = (text_rect.width() - self.style.caret_width).max(1.0);
                let previous = self
                    .text_scroll
                    .get()
                    .clamp(0.0, (text_layout.bounds.width() - width).max(0.0));
                if caret < previous {
                    caret.max(0.0)
                } else if caret > previous + width {
                    (caret - width).max(0.0)
                } else {
                    previous.min((text_layout.bounds.width() - width).max(0.0))
                }
            } else {
                0.0
            };
            self.text_scroll.set(scroll);
            if scroll > 0.0 {
                text_origin.x -= scroll;
            }
            self.cache_geometry(&display_value, &text_layout, text_origin, prefix_reusable);
            renderer.push_clip(text_rect);
            if self.focused
                && self.enabled
                && let Some(range) = self.selection_range()
            {
                for rect in text_layout.geometry.selection(range.start, range.end) {
                    renderer.draw_rect(
                        Rect::from_min_max(rect.min + text_origin, rect.max + text_origin),
                        Some(multiply_alpha(self.style.focused_border_color, 0.28)),
                        None,
                    );
                }
            }
            if renderer
                .draw_measured_text(&text_layout, text_origin, text_color)
                .is_err()
            {
                self.text_geometry.borrow_mut().take();
                self.caret_rect.set(None);
                renderer.pop_clip();
                return;
            }

            if !self.is_editing() && !self.suffix.is_empty() {
                let suffix_x =
                    text_origin.x + text_layout.geometry.caret(display_value.len()).min.x;
                renderer.draw_text(
                    Vec2::new(suffix_x, text_origin.y),
                    &self.suffix,
                    text_color,
                    self.style.font_size,
                    None,
                );
            }

            if self.is_editing() {
                let caret_offset = text_layout
                    .geometry
                    .caret(self.cursor.min(self.edit_buffer.len()))
                    .min
                    .x;
                let caret_x = (text_origin.x + caret_offset).min(self.field_bounds.max.x - 1.0);
                let caret_min = Vec2::new(caret_x, self.field_bounds.min.y + self.style.padding.y);
                let caret_max = Vec2::new(
                    caret_x + self.style.caret_width,
                    self.field_bounds.max.y - self.style.padding.y,
                );
                let caret_rect = Rect::from_min_max(caret_min, caret_max);
                renderer.draw_rect(caret_rect, Some(self.style.caret_color), None);
                self.caret_rect.set(Some(caret_rect));
                self.caret_stamp.set(Some(text_layout.stamp));
            }
            renderer.pop_clip();
            painted_candidate = Some(self.make_geometry(&display_value, &text_layout, text_origin));
        }

        if let Some(error) = self
            .error
            .as_deref()
            .filter(|error| !error.trim().is_empty())
        {
            renderer.draw_text(
                Vec2::new(
                    self.control_bounds.min.x,
                    self.control_bounds.max.y + self.style.error_gap,
                ),
                error,
                self.style.error_color,
                self.style.error_font_size,
                None,
            );
        }
        if renderer.formula_font_atlas().last_error().is_none() {
            *self.painted_geometry.borrow_mut() = painted_candidate;
        } else {
            self.caret_rect.set(None);
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn ime_cursor_rect(&self) -> Option<Rect> {
        let caret = self.is_editing().then(|| self.caret_rect.get()).flatten()?;
        super::widget::active_font_measurement_stamp()
            .is_none_or(|stamp| self.caret_stamp.get() == Some(stamp))
            .then_some(caret)
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn is_dirty(&self) -> bool {
        self.dirty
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

    fn needs_frame(&self) -> bool {
        self.motion.is_active()
            || self.spinner_motion.is_active()
            || self.upper_motion.is_active()
            || self.lower_motion.is_active()
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(InputNumberStyle::from_theme(theme));
        }
    }
}

/// 汇集单个步进按钮的悬停与按压状态，供绘制和动画采样。
#[derive(Clone, Copy)]
struct SpinnerInteraction {
    hovered: bool,
    pressed: bool,
    hover_amount: f32,
    press_amount: f32,
    opacity: f32,
}

fn draw_spinner_button(
    renderer: &mut Renderer,
    rect: Rect,
    increment: bool,
    style: &InputNumberStyle,
    interaction: SpinnerInteraction,
) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let background = if interaction.hovered {
        lerp_color(
            style.spinner_background,
            style.spinner_hover_background,
            interaction.hover_amount,
        )
    } else {
        style.spinner_background
    };
    let background = if interaction.pressed {
        lerp_color(
            background,
            style.spinner_pressed_background,
            interaction.press_amount,
        )
    } else {
        background
    };
    let radii = if increment {
        CornerRadii::new(0.0, style.corner_radii.top_right, 0.0, 0.0)
    } else {
        CornerRadii::new(0.0, 0.0, style.corner_radii.bottom_right, 0.0)
    };
    renderer.draw_rounded_rect_aa(rect, radii, Some(background), None);

    let center = Vec2::new(
        (rect.min.x + rect.max.x) * 0.5,
        (rect.min.y + rect.max.y) * 0.5,
    );
    // AntD 使用 7px 图标框；箭头尺寸独立于
    // 动画中 50%／60% 的按钮高度，避免字形自身膨胀。
    let half_width = 3.0_f32.min((rect.width() - 2.0).max(0.0) * 0.5);
    let half_height = 1.5_f32.min((rect.height() - 2.0).max(0.0) * 0.5);
    let direction = if increment { -1.0 } else { 1.0 };
    let points = [
        Vec2::new(center.x - half_width, center.y - direction * half_height),
        Vec2::new(center.x, center.y + direction * half_height),
        Vec2::new(center.x + half_width, center.y - direction * half_height),
    ];
    let icon_color = lerp_color(
        style.spinner_icon_color,
        style.focused_border_color,
        interaction.hover_amount,
    );
    renderer.draw_polyline_aa(
        &points,
        StrokeStyle::new(multiply_alpha(icon_color, interaction.opacity), 0.8),
    );
}

// 将整个替换内容作为数字草稿验证；逐字符过滤可能悄悄将
// “1e999”或“12oops”等内容变成另一个数字。
fn sanitize_insert(buffer: &str, cursor: usize, insert: &str) -> String {
    let insert = insert.trim();
    if buffer.len().saturating_add(insert.len()) > 1024 || !buffer.is_char_boundary(cursor) {
        return String::new();
    }
    let mut candidate = buffer.to_owned();
    candidate.insert_str(cursor, insert);
    if numeric_draft(&candidate) {
        insert.to_owned()
    } else {
        String::new()
    }
}
fn numeric_draft(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    if bytes.first().is_some_and(|c| matches!(c, b'+' | b'-')) {
        i += 1;
    }
    let start = i;
    while bytes.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    let mut digits = i - start;
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        let start = i;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        digits += i - start;
    }
    if bytes.get(i).is_some_and(|c| matches!(c, b'e' | b'E')) {
        if digits == 0 {
            return false;
        }
        i += 1;
        if bytes.get(i).is_some_and(|c| matches!(c, b'+' | b'-')) {
            i += 1;
        }
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
    }
    i == bytes.len()
}

/// 配置数字输入框的尺寸、文本、装饰、步进按钮与状态颜色。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputNumberStyle {
    pub size: Vec2,
    pub corner_radii: CornerRadii,
    pub background_color: Color32,
    pub background_hover: Color32,
    pub background_focus: Color32,
    pub background_read_only: Color32,
    pub background_disabled: Color32,
    pub text_color: Color32,
    pub text_read_only: Color32,
    pub text_disabled: Color32,
    pub font_size: f32,
    pub padding: Vec2,
    pub spinner_width: f32,
    pub spinner_background: Color32,
    pub spinner_hover_background: Color32,
    pub spinner_pressed_background: Color32,
    pub spinner_icon_color: Color32,
    pub spinner_separator_color: Color32,
    pub border_color: Color32,
    pub focused_border_color: Color32,
    pub border_error: Color32,
    pub border_disabled: Color32,
    pub border_width: f32,
    pub separator_width: f32,
    pub caret_color: Color32,
    pub caret_width: f32,
    pub focus_ring_color: Color32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
    pub error_color: Color32,
    pub error_font_size: f32,
    pub error_gap: f32,
    pub drag_sensitivity: f32,
    /// 为兼容保留的旧样式键；拖动增量不再叠加到文本上。
    pub drag_delta_color: Color32,
}

impl InputNumberStyle {
    /// 从主题解析数字字段与步进按钮的默认视觉参数。
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        let metrics = theme.metrics;
        Self {
            size: Vec2::new(246.0, 34.0),
            corner_radii: CornerRadii::same(metrics.corner_radius),
            background_color: palette.field,
            background_hover: palette.elevated,
            background_focus: palette.field,
            background_read_only: multiply_alpha(palette.field, 0.75),
            background_disabled: multiply_alpha(palette.field, 0.65),
            text_color: palette.text,
            text_read_only: palette.muted,
            text_disabled: multiply_alpha(palette.muted, 0.55),
            font_size: 14.0,
            padding: Vec2::new(10.0, 6.0),
            spinner_width: 22.0,
            spinner_background: palette.surface,
            spinner_hover_background: multiply_alpha(palette.surface, 0.86),
            spinner_pressed_background: palette.elevated,
            spinner_icon_color: multiply_alpha(
                if theme.mode == crate::style::ThemeMode::Light {
                    Color32::from_rgb(0, 0, 0)
                } else {
                    Color32::from_rgb(255, 255, 255)
                },
                0.45,
            ),
            spinner_separator_color: palette.border,
            border_color: palette.border,
            focused_border_color: palette.accent,
            border_error: palette.danger,
            border_disabled: multiply_alpha(palette.border, 0.55),
            border_width: 1.0,
            separator_width: 1.0,
            caret_color: palette.accent,
            caret_width: 1.5,
            focus_ring_color: palette.accent,
            focus_ring_width: metrics.focus_ring_width,
            focus_ring_gap: metrics.focus_ring_gap,
            error_color: palette.danger,
            error_font_size: 12.0,
            error_gap: 4.0,
            drag_sensitivity: 8.0,
            drag_delta_color: palette.text,
        }
    }
}

impl Default for InputNumberStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    rect.width() > 0.0
        && rect.height() > 0.0
        && point.x >= rect.min.x
        && point.x <= rect.max.x
        && point.y >= rect.min.y
        && point.y <= rect.max.y
}

impl InputNumber {
    fn apply_resolved_style(&mut self, style: InputNumberStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: InputNumberStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl InputNumberStyle {
    /// 只比较影响测量与排列的样式字段，供纯视觉更新保留布局。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.size == other.size
            && self.corner_radii == other.corner_radii
            && self.font_size == other.font_size
            && self.padding == other.padding
            && self.spinner_width == other.spinner_width
            && self.border_width == other.border_width
            && self.separator_width == other.separator_width
            && self.caret_width == other.caret_width
            && self.focus_ring_width == other.focus_ring_width
            && self.focus_ring_gap == other.focus_ring_gap
            && self.error_font_size == other.error_font_size
            && self.error_gap == other.error_gap
            && self.drag_sensitivity == other.drag_sensitivity
    }
}

impl InputNumber {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{font::FontAtlas, widgets::TextEditState};

    #[test]
    fn input_number_theme_motion_and_error_layout_are_distinct() {
        let mut input = InputNumber::new();
        assert_eq!(input.style().background_color, Theme::dark().palette.field);
        assert_eq!(input.style().size, Vec2::new(246.0, 34.0));
        assert_eq!(input.style().spinner_width, 22.0);
        input.layout(Vec2::ZERO, Vec2::new(220.0, 64.0));
        input.mark_clean();

        input.update_interaction(EventState {
            focus: true,
            focus_visible: true,
            ..EventState::default()
        });
        input.advance_motion(0.06, MotionTheme::default());
        assert!(input.motion.hover() >= 0.0);
        assert!(input.needs_frame());
        assert_eq!(input.invalidation(), WidgetInvalidation::Paint);

        input.set_error("无效的数值");
        assert_eq!(input.invalidation(), WidgetInvalidation::Layout);
        assert!(input.preferred_size().y > input.style().size.y);
        input.layout(Vec2::ZERO, Vec2::new(220.0, 80.0));

        input.update_interaction(EventState {
            pointer: Some(crate::PointerState {
                position: input.increment_bounds.min + Vec2::splat(3.0),
                pressed: false,
                released: false,
            }),
            ..Default::default()
        });
        input.advance_motion(1.0, MotionTheme::default());
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        input.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert!(mesh.vertices.iter().any(|vertex| vertex.color.a() == 0));
    }

    #[test]
    fn managed_input_number_follows_runtime_theme() {
        let mut managed = InputNumber::new();
        managed.apply_theme(&Theme::light());
        assert_eq!(
            managed.style().background_color,
            Theme::light().palette.field
        );
        assert_eq!(managed.style().text_color, Theme::light().palette.text);

        let explicit_style = InputNumberStyle {
            background_color: Color32::from_rgb(10, 11, 12),
            ..InputNumberStyle::default()
        };
        let mut explicit = InputNumber::with_style(explicit_style);
        explicit.apply_theme(&Theme::light());
        assert_eq!(
            explicit.style().background_color,
            explicit_style.background_color
        );
    }

    #[test]
    fn empty_error_clears_layout_and_rendering_height() {
        let mut input = InputNumber::new();
        input.set_error("无效");
        input.layout(Vec2::ZERO, Vec2::new(220.0, 80.0));
        let error_height = input.preferred_size().y - input.style().size.y;
        assert!(error_height > 0.0);

        input.set_error("   ");
        input.layout(Vec2::ZERO, Vec2::new(220.0, 80.0));
        assert_eq!(input.preferred_size().y, input.style().size.y);

        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        input.render(&mut renderer);
    }

    #[test]
    fn disabled_and_read_only_inputs_reject_changes() {
        let mut input = InputNumber::new();
        input.layout(Vec2::ZERO, Vec2::new(220.0, 64.0));
        input.mark_clean();
        assert!(input.is_focusable());
        input.set_value(12.0);
        input.set_read_only(true);
        let event = input.update_interaction(EventState {
            focus: true,
            focus_visible: true,
            text_edit: Some(TextEditState {
                insert: Some("34".into()),
                ..TextEditState::default()
            }),
            ..EventState::default()
        });
        assert_eq!(event, InputNumberEvent::None);
        assert!((input.value() - 12.0).abs() < f64::EPSILON);

        input.set_enabled(false);
        assert!(!input.is_focusable());
        assert_eq!(input.invalidation(), WidgetInvalidation::Paint);
    }

    #[test]
    fn integer_format_patterns_do_not_add_fractional_zeroes() {
        for format in ["#", "0"] {
            let mut input = InputNumber::new();
            input.set_format(format);
            input.set_value(42.0);
            assert_eq!(input.edit_buffer, "42");
            input.update_interaction(EventState {
                focus: true,
                ..Default::default()
            });
            assert_eq!(input.edit_buffer, "42");
            input.set_value(42.125);
            assert_eq!(input.edit_buffer, "42");
            input.update_interaction(EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    submit: true,
                    ..Default::default()
                }),
                ..Default::default()
            });
            assert_eq!(input.value(), 42.125);
        }
    }

    #[test]
    fn default_and_explicit_number_formats_are_stable() {
        let mut input = InputNumber::new();
        input.set_value(12.345);
        assert_eq!(input.edit_buffer, "12.345");
        input.set_format("0.00");
        assert_eq!(input.format(), Some("0.00"));
        assert_eq!(input.edit_buffer, "12.35");
        input.set_format("%.0f");
        assert_eq!(input.edit_buffer, "12");
        input.set_format("");
        assert_eq!(input.format(), None);
        assert_eq!(input.edit_buffer, "12.345");
    }

    #[test]
    fn formatted_focus_enter_and_blur_preserve_unedited_precision() {
        for format in ["", "0.00", "%.0f"] {
            let mut input = InputNumber::new();
            input.set_format(format);
            let original = 1.23456789012345_f64;
            input.set_value(original);
            let display = input.format_value();
            assert_ne!(display, original.to_string());
            assert_eq!(
                input.update_interaction(EventState {
                    focus: true,
                    ..Default::default()
                }),
                InputNumberEvent::None
            );
            assert_eq!(input.edit_buffer, display);
            assert_eq!(
                input.update_interaction(EventState {
                    focus: true,
                    text_edit: Some(TextEditState {
                        submit: true,
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                InputNumberEvent::None
            );
            assert_eq!(
                input.update_interaction(EventState::default()),
                InputNumberEvent::None
            );
            assert_eq!(input.value().to_bits(), original.to_bits());
            assert_eq!(input.edit_buffer, display);
            input.set_read_only(true);
            input.update_interaction(EventState {
                focus: true,
                ..Default::default()
            });
            assert_eq!(
                input.edit_buffer, display,
                "read-only focus retains display formatting"
            );
            input.update_interaction(EventState::default());
            assert_eq!(input.value().to_bits(), original.to_bits());
        }
    }

    #[test]
    fn actual_text_edit_commits_full_precision_and_blur_restores_display_format() {
        let mut input = InputNumber::new();
        input.set_format("0.00");
        input.set_value(1.23456789);
        let edited = 9.87654321012345_f64;
        let event = input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                select_all: true,
                insert: Some(edited.to_string()),
                submit: true,
                ..Default::default()
            }),
            ..Default::default()
        });
        assert_eq!(event, InputNumberEvent::Changed(edited));
        assert_eq!(input.edit_buffer, "9.88");
        assert_eq!(
            input.update_interaction(EventState::default()),
            InputNumberEvent::None
        );
        assert_eq!(input.value().to_bits(), edited.to_bits());
        assert_eq!(input.edit_buffer, "9.88");
    }

    #[test]
    fn optional_decimal_places_do_not_pad_transform_values() {
        let mut input = InputNumber::new();
        input.set_format("#.##");
        for (value, expected) in [(0., "0"), (0.97, "0.97"), (25., "25"), (1.5, "1.5")] {
            input.set_value(value);
            assert_eq!(input.format_value(), expected);
        }
        input.set_format("0.0#");
        input.set_value(25.);
        assert_eq!(input.format_value(), "25.0");
    }

    #[test]
    fn exact_slot_arranges_numeric_field_and_spinner_without_changing_preferred_size() {
        let mut input = InputNumber::new();
        let preferred = input.preferred_size();
        let rect = Rect::from_min_max(Vec2::new(10., 20.), Vec2::new(220., 50.));
        input.arrange_in_slot(rect);
        assert_eq!(input.bounds(), rect);
        assert_eq!(input.preferred_size(), preferred);
        assert_eq!(input.increment_bounds.max.x, rect.max.x);
        assert_eq!(input.decrement_bounds.max.y, rect.max.y);
        input.style_mut().spinner_width = 0.;
        input.set_error("Invalid number");
        input.arrange_in_slot(rect);
        assert_eq!(
            input.field_bounds, rect,
            "compact errors keep the input editable"
        );
    }

    #[test]
    fn decorations_stay_out_of_numeric_edits_and_clipboard() {
        let mut input = InputNumber::new();
        input.set_value(12.5);
        input.set_format("0.00");
        input.set_prefix("X");
        input.set_prefix_color(Color32::from_rgb(220, 70, 70));
        input.set_suffix("°");
        assert_eq!(input.format_value(), "12.50");
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                select_all: true,
                ..Default::default()
            }),
            ..Default::default()
        });
        assert_eq!(input.selection_range(), Some(0..5));
        assert_eq!(
            input.clipboard_snapshot().unwrap().selected_text.as_deref(),
            Some("12.50")
        );
        // 装饰更新不得替换草稿，也不得使其剪贴板租约失效。
        let revision = input.edit_revision;
        input.set_prefix("Y");
        input.set_suffix(" rad");
        assert_eq!(input.edit_revision, revision);
        let event = input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                insert: Some("-90.5".into()),
                submit: true,
                ..Default::default()
            }),
            ..Default::default()
        });
        assert_eq!(event, InputNumberEvent::Changed(-90.5));
        assert_eq!(input.edit_buffer, "-90.50");
        assert_eq!(input.prefix(), "Y");
        assert_eq!(input.suffix(), " rad");
    }

    #[test]
    fn prefix_shifts_caret_and_ime_together_without_changing_field_hit_or_selection() {
        let mut input = InputNumber::with_style(InputNumberStyle {
            spinner_width: 0.0,
            ..Default::default()
        });
        input.set_value(123.5);
        input.layout(Vec2::new(20.0, 30.0), Vec2::new(220.0, 40.0));
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                select_all: true,
                ..Default::default()
            }),
            ..Default::default()
        });
        let render_caret = |input: &InputNumber| {
            let mut font = FontAtlas::default();
            let mut renderer = Renderer::new(&mut font, None);
            input.render(&mut renderer);
            input.ime_cursor_rect().unwrap()
        };
        let plain = render_caret(&input);
        input.set_prefix("X");
        input.set_suffix("°");
        let decorated = render_caret(&input);
        assert!(decorated.min.x >= plain.min.x + input.style.font_size + 6.0);
        assert_eq!(decorated.min.y, plain.min.y);
        assert_eq!(decorated.height(), plain.height());
        assert_eq!(input.selection_range(), Some(0..5));
        assert_eq!(
            input.hit_test(Vec2::new(31.0, 40.0)),
            Some(InputRegion::Field)
        );
        input.set_suffix("very long display-only unit");
        assert_eq!(
            render_caret(&input),
            decorated,
            "editing hides suffix without reserving its width"
        );
        input.set_prefix("");
        assert_eq!(
            render_caret(&input),
            plain,
            "removing prefix restores original text geometry"
        );
        input.set_enabled(false);
        assert_eq!(input.ime_cursor_rect(), None);
    }

    #[test]
    fn shortening_scrolled_numeric_text_is_visible_on_the_first_render() {
        let mut input = InputNumber::new();
        input.set_format("roundtrip");
        input.set_value(1234567890123456.0);
        input.layout(Vec2::ZERO, Vec2::new(90.0, 34.0));
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                move_to_end: true,
                ..Default::default()
            }),
            ..Default::default()
        });
        let mut font = FontAtlas::default();
        {
            let mut renderer = Renderer::new(&mut font, None);
            input.render(&mut renderer);
        }
        assert!(
            input.text_scroll.get() > 0.0,
            "fixture must scroll the actual long layout"
        );
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                select_all: true,
                insert: Some("1".into()),
                submit: true,
                ..Default::default()
            }),
            ..Default::default()
        });
        let mut renderer = Renderer::new(&mut font, None);
        input.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert_eq!(input.text_scroll.get(), 0.0);
        let geometry = input.text_geometry.borrow();
        let geometry = geometry
            .as_ref()
            .expect("actual render publishes text geometry");
        assert_eq!(geometry.text, "1");
        assert!(geometry.origin.x >= input.field_bounds.min.x + input.style.padding.x);
        assert!(geometry.origin.x + geometry.geometry.caret(1).min.x < input.field_bounds.max.x);
        assert!(!mesh.vertices.is_empty());
    }

    #[test]
    fn hovered_spinner_dividers_are_painted_over_button_fills() {
        let mut input = InputNumber::new();
        input.layout(Vec2::ZERO, Vec2::new(220.0, 34.0));
        input.update_interaction(EventState {
            pointer: Some(crate::PointerState {
                position: input.increment_bounds.min + Vec2::splat(3.0),
                pressed: false,
                released: false,
            }),
            ..Default::default()
        });
        input.advance_motion(1.0, MotionTheme::default());
        let (_, lower) = input.spinner_rects();
        let width = input.style.separator_width;
        let points = [
            Vec2::new(
                input.field_bounds.max.x + width * 0.5,
                input.control_bounds.min.y + 5.0,
            ),
            Vec2::new(input.field_bounds.max.x + 3.0, lower.min.y + width * 0.5),
        ];
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        input.render(&mut renderer);
        let mesh = renderer.into_mesh();
        let cross = |a: Vec2, b: Vec2| a.x * b.y - a.y * b.x;
        for point in points {
            let mut covering = Vec::new();
            for triangle in mesh.indices.chunks_exact(3) {
                let vertices = [
                    mesh.vertices[triangle[0] as usize],
                    mesh.vertices[triangle[1] as usize],
                    mesh.vertices[triangle[2] as usize],
                ];
                let [a, b, c] = vertices.map(|vertex| vertex.pos);
                let sides = [
                    cross(b - a, point - a),
                    cross(c - b, point - b),
                    cross(a - c, point - c),
                ];
                if (sides.iter().all(|v| *v >= -0.0001) || sides.iter().all(|v| *v <= 0.0001))
                    && cross(b - a, c - a).abs() > 0.0001
                {
                    covering.push(vertices[0].color);
                }
            }
            assert!(
                covering.len() >= 2,
                "fixture must contain an underlying fill and the separator at {point:?}"
            );
            assert_eq!(
                covering.last().copied(),
                Some(input.style.spinner_separator_color),
                "later button fills must not cover either separator at {point:?}"
            );
        }
    }

    #[test]
    fn spinner_surfaces_keep_the_outer_stroke_on_top() {
        let mut input = InputNumber::new();
        input.layout(Vec2::ZERO, Vec2::new(220.0, 32.0));
        assert_eq!(input.increment_bounds.max.x, input.control_bounds.max.x);
        assert_eq!(input.decrement_bounds.max.y, input.control_bounds.max.y);

        input.update_interaction(EventState {
            pointer: Some(crate::PointerState {
                position: input.increment_bounds.min + Vec2::splat(3.0),
                pressed: false,
                released: false,
            }),
            ..Default::default()
        });
        input.advance_motion(1.0, MotionTheme::default());
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        input.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert_eq!(
            mesh.primitive_ranges().last().map(|range| range.kind),
            Some(cell_graphics::UiPrimitiveKind::Stroke),
            "the unified outer border must be the final mesh primitive"
        );
        assert!(
            mesh.vertices.iter().any(|vertex| vertex.color.a() == 0),
            "spinner triangles and rounded surfaces should carry AA feather vertices"
        );
    }
}

#[cfg(test)]
mod owner_reset_tests {
    use super::*;

    #[test]
    fn cancel_edit_preserves_focus_and_availability_without_committing() {
        let mut input = InputNumber::new();
        input.set_value(1.0);
        input.focused = true;
        input.edit_buffer = "25".into();
        input.active = Some(InputRegion::Field);
        input.dragging = true;
        input.cancel_edit();
        assert!(input.is_focused());
        assert!(input.is_enabled());
        assert_eq!(input.value(), 1.0);
        assert_eq!(input.edit_buffer, "1");
        assert!(input.active.is_none());
        assert!(!input.dragging);
    }
}

#[cfg(test)]
mod normalization_tests {
    use super::*;
    #[test]
    fn normalization_matches_setter_without_mutation_or_step_rounding() {
        let mut input = InputNumber::new();
        input.set_bounds(Some(-2.), Some(10.));
        input.set_step(3.);
        for requested in [-10., -1., 0.5, 4.4, 20.] {
            let before = input.value();
            let normalized = input.normalize_value(requested);
            assert_eq!(input.value(), before);
            input.set_value(requested);
            assert_eq!(input.value(), normalized);
        }
    }
    #[test]
    fn unconfirmed_edit_reports_actual_buffer_and_ime_not_idle_focus() {
        let mut input = InputNumber::new();
        input.set_value(1.23456789);
        input.set_format("0.00");
        assert!(!input.has_unconfirmed_edit());
        input.update_interaction(EventState {
            focus: true,
            ..Default::default()
        });
        assert!(!input.has_unconfirmed_edit());
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                select_all: true,
                ..Default::default()
            }),
            ..Default::default()
        });
        assert!(!input.has_unconfirmed_edit());
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                insert: Some("9.5".into()),
                ..Default::default()
            }),
            ..Default::default()
        });
        assert!(input.has_unconfirmed_edit());
        input.cancel_edit();
        assert!(!input.has_unconfirmed_edit());
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                preedit: Some("12".into()),
                ..Default::default()
            }),
            ..Default::default()
        });
        assert!(input.has_unconfirmed_edit());
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                preedit: Some(String::new()),
                ..Default::default()
            }),
            ..Default::default()
        });
        assert!(!input.has_unconfirmed_edit());
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                insert: Some("6".into()),
                submit: true,
                ..Default::default()
            }),
            ..Default::default()
        });
        assert!(!input.has_unconfirmed_edit());
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                preedit: Some("2".into()),
                ..Default::default()
            }),
            ..Default::default()
        });
        input.set_read_only(true);
        assert!(!input.has_unconfirmed_edit());
        input.set_read_only(false);
        input.set_enabled(false);
        assert!(!input.has_unconfirmed_edit());
    }
}

#[cfg(test)]
mod drag_snap_tests {
    use super::*;
    use crate::{UiRuntime, UiScene};
    use input::{UiInputCollector, UiInputCommand, UiInputKey};
    const SIZE: Vec2 = Vec2::new(260., 50.);
    fn fixture(snap: bool, base: f64, step: f64) -> (UiRuntime, WidgetId, UiInputCollector, Vec2) {
        let mut number = InputNumber::new();
        number.set_value(base);
        number.set_step(step);
        number.set_drag_snap_to_step(snap);
        let id = number.id();
        let mut runtime = UiRuntime::new(UiScene::new(number));
        runtime.update(SIZE);
        let origin = runtime
            .scene()
            .with_widget(id, |w| {
                Vec2::new(w.bounds().max.x - 10., w.bounds().min.y + 8.)
            })
            .unwrap();
        (runtime, id, UiInputCollector::default(), origin)
    }
    fn frame(runtime: &mut UiRuntime, collector: &mut UiInputCollector) -> crate::UiFrame {
        runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.))
    }
    /// 返回当前数字运行值，不解析未确认文本缓冲区。
    fn value(runtime: &UiRuntime, id: WidgetId) -> f64 {
        runtime
            .scene()
            .with_widget(id, |w| {
                w.as_any().downcast_ref::<InputNumber>().unwrap().value()
            })
            .unwrap()
    }
    fn down(runtime: &mut UiRuntime, collector: &mut UiInputCollector, origin: Vec2) {
        collector.pointer_moved(origin);
        collector.primary_pressed();
        assert_eq!(
            frame(runtime, collector)
                .actions
                .iter()
                .map(|a| a.kind)
                .collect::<Vec<_>>(),
            vec![UiActionKind::EditStarted]
        );
    }
    #[test]
    fn field_drag_is_opt_in_and_confirms_once_on_release() {
        for enabled in [false, true] {
            let (mut runtime, id, mut collector, spinner) = fixture(true, 4.7, 0.01);
            let origin = Vec2::new(42., spinner.y);
            runtime
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    let input = widget.as_any_mut().downcast_mut::<InputNumber>().unwrap();
                    assert!(!input.drag_to_adjust());
                    input.set_drag_to_adjust(enabled);
                    input.set_bounds(None, Some(9.));
                });
            collector.pointer_moved(origin);
            let hover = frame(&mut runtime, &mut collector);
            assert_eq!(
                hover.cursor_icon == Some(crate::CursorIcon::HorizontalScrub),
                enabled
            );
            collector.primary_pressed();
            collector.pointer_moved(origin + Vec2::new(2., 0.));
            assert!(frame(&mut runtime, &mut collector).actions.is_empty());
            collector.pointer_moved(origin + Vec2::new(40., 0.));
            let draft = frame(&mut runtime, &mut collector);
            if enabled {
                assert_eq!(
                    draft.actions.iter().map(|a| a.kind).collect::<Vec<_>>(),
                    [UiActionKind::EditStarted, UiActionKind::ValueChanged]
                );
                assert_eq!(value(&runtime, id), 8.7);
            } else {
                assert!(draft.actions.is_empty());
            }
            collector.pointer_moved(origin + Vec2::new(60., SIZE.y));
            collector.primary_released();
            let released = frame(&mut runtime, &mut collector);
            if enabled {
                assert_eq!(
                    released.actions.iter().map(|a| a.kind).collect::<Vec<_>>(),
                    [UiActionKind::ValueChanged, UiActionKind::EditConfirmed]
                );
                assert_eq!(value(&runtime, id), 9.);
            } else {
                assert!(released.actions.is_empty());
                assert_eq!(value(&runtime, id), 4.7);
            }
        }
    }

    #[test]
    fn field_click_switches_to_text_cursor_and_keeps_normal_selection() {
        let (mut runtime, id, mut collector, spinner) = fixture(true, 12., 1.);
        let origin = Vec2::new(7., spinner.y);
        runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<InputNumber>()
                    .unwrap()
                    .set_drag_to_adjust(true);
            });
        collector.pointer_moved(origin);
        collector.primary_pressed();
        let pressed = frame(&mut runtime, &mut collector);
        assert_eq!(
            pressed.cursor_icon,
            Some(crate::CursorIcon::HorizontalScrub)
        );
        assert!(pressed.actions.is_empty());
        assert_eq!(runtime.scene().focused_widget(), None);
        collector.primary_released();
        let released = frame(&mut runtime, &mut collector);
        assert_eq!(released.cursor_icon, Some(crate::CursorIcon::Text));
        assert!(released.actions.is_empty());
        assert_eq!(runtime.scene().focused_widget(), Some(id));

        collector.primary_pressed();
        collector.pointer_moved(origin + Vec2::new(35., 0.));
        collector.primary_released();
        assert!(frame(&mut runtime, &mut collector).actions.is_empty());
        assert_eq!(value(&runtime, id), 12.);
        assert!(
            runtime
                .scene()
                .with_widget(id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<InputNumber>()
                        .unwrap()
                        .selection_range()
                        .is_some()
                })
                .unwrap()
        );
    }

    #[test]
    fn field_drag_escape_restores_value_and_retires_capture() {
        let (mut runtime, id, mut collector, spinner) = fixture(true, 12., 1.);
        let origin = Vec2::new(42., spinner.y);
        runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<InputNumber>()
                    .unwrap()
                    .set_drag_to_adjust(true);
            });
        collector.pointer_moved(origin);
        collector.primary_pressed();
        collector.pointer_moved(origin + Vec2::new(16., 0.));
        frame(&mut runtime, &mut collector);
        assert_eq!(value(&runtime, id), 28.);
        collector.key_input(UiInputKey::Escape, true, false);
        let cancelled = frame(&mut runtime, &mut collector);
        assert_eq!(cancelled.actions.len(), 1);
        assert_eq!(cancelled.actions[0].kind, UiActionKind::EditCancelled);
        assert_eq!(cancelled.actions[0].value, UiActionValue::Number(12.));
        collector.pointer_moved(origin + Vec2::new(32., 0.));
        collector.primary_released();
        assert!(frame(&mut runtime, &mut collector).actions.is_empty());
        assert_eq!(value(&runtime, id), 12.);
    }

    #[test]
    fn real_collector_spinner_drag_is_whole_steps_even_with_legacy_false() {
        assert!(InputNumber::new().drag_snap_to_step());
        for snap in [false, true] {
            let (mut runtime, id, mut collector, origin) = fixture(snap, 12., 1.);
            down(&mut runtime, &mut collector, origin);
            collector.pointer_moved(origin + Vec2::new(0., -3.));
            assert!(frame(&mut runtime, &mut collector).actions.is_empty());
            assert_eq!(value(&runtime, id), 12.);
            collector.pointer_moved(origin + Vec2::new(0., -9.));
            let moved = frame(&mut runtime, &mut collector);
            assert_eq!(value(&runtime, id), 13.);
            assert!(moved.actions.iter().any(|a| a.source == id
                && a.kind == UiActionKind::ValueChanged
                && a.value == UiActionValue::Number(13.)));
            collector.primary_released();
            frame(&mut runtime, &mut collector);
            assert_eq!(value(&runtime, id), 13.);
        }
    }
    #[test]
    fn snapped_drag_uses_declared_step_and_never_repairs_a_fractional_baseline() {
        for (base, step, expected) in [(12., 3., 15.), (12.25, 1., 13.25)] {
            let (mut runtime, id, mut collector, origin) = fixture(true, base, step);
            down(&mut runtime, &mut collector, origin);
            collector.pointer_moved(origin + Vec2::new(0., -8.));
            frame(&mut runtime, &mut collector);
            assert_eq!(value(&runtime, id), expected);
        }
    }
    #[test]
    fn snap_option_does_not_round_real_text_confirmation_setters_or_normalization() {
        let (mut runtime, id, mut collector, _) = fixture(true, 12., 1.);
        runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |w| {
                w.as_any_mut()
                    .downcast_mut::<InputNumber>()
                    .unwrap()
                    .set_format("#")
            });
        runtime.focus_widget(id);
        runtime.update(SIZE);
        collector.command(UiInputCommand::SelectAll);
        collector.insert_text("12.5");
        frame(&mut runtime, &mut collector);
        collector.key_input(UiInputKey::Enter, true, false);
        let confirmed = frame(&mut runtime, &mut collector);
        assert_eq!(value(&runtime, id), 12.5);
        assert!(
            confirmed
                .actions
                .iter()
                .any(|a| a.source == id && a.value == UiActionValue::Number(12.5))
        );
        runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |w| {
                let input = w.as_any_mut().downcast_mut::<InputNumber>().unwrap();
                assert_eq!(input.normalize_value(2.75), 2.75);
                input.set_value(3.25);
                assert_eq!(input.value(), 3.25);
            });
    }
    #[test]
    fn lifecycle_keeps_ordered_same_batch_begin_updates_and_last_up_confirmation() {
        let (mut runtime, id, mut collector, origin) = fixture(false, 12., 1.);
        collector.pointer_moved(origin);
        collector.primary_pressed();
        for i in 1..=100 {
            collector.pointer_moved(origin + Vec2::new(0., -(i as f32)));
        }
        collector.primary_released();
        let actions = frame(&mut runtime, &mut collector).actions;
        assert_eq!(actions.first().unwrap().kind, UiActionKind::EditStarted);
        assert_eq!(actions.last().unwrap().kind, UiActionKind::EditConfirmed);
        assert_eq!(actions.last().unwrap().value, UiActionValue::Number(24.));
        assert_eq!(
            actions
                .iter()
                .filter(|a| a.kind == UiActionKind::EditStarted)
                .count(),
            1
        );
        assert_eq!(
            actions
                .iter()
                .filter(|a| a.kind == UiActionKind::EditConfirmed)
                .count(),
            1
        );
        assert!(
            actions
                .iter()
                .filter(|a| a.kind == UiActionKind::ValueChanged)
                .count()
                == 12
        );
        assert!(actions.iter().all(|a| a.source == id));
    }
    #[test]
    fn lifecycle_escape_or_window_blur_cancels_and_held_move_cannot_restart() {
        for blur in [false, true] {
            let (mut runtime, id, mut collector, origin) = fixture(false, 12., 1.);
            down(&mut runtime, &mut collector, origin);
            collector.pointer_moved(origin + Vec2::new(0., -20.));
            frame(&mut runtime, &mut collector);
            if blur {
                collector.focus_lost();
            } else {
                collector.key_input(UiInputKey::Escape, true, false);
            }
            let cancelled = frame(&mut runtime, &mut collector);
            assert!(
                cancelled
                    .actions
                    .iter()
                    .any(|a| a.kind == UiActionKind::EditCancelled)
            );
            assert!(
                !cancelled
                    .actions
                    .iter()
                    .any(|a| a.kind == UiActionKind::EditConfirmed)
            );
            assert_eq!(value(&runtime, id), 12.);
            if blur {
                collector.focus_gained();
                frame(&mut runtime, &mut collector);
            }
            collector.pointer_moved(origin + Vec2::new(0., -50.));
            let held = frame(&mut runtime, &mut collector);
            assert!(!held.actions.iter().any(|a| matches!(
                a.kind,
                UiActionKind::EditStarted | UiActionKind::ValueChanged
            )));
            assert_eq!(value(&runtime, id), 12.);
        }
    }
    #[test]
    fn lifecycle_text_enter_confirms_and_later_same_batch_escape_does_not_erase_receipt() {
        let (mut runtime, id, mut collector, _) = fixture(false, 12., 1.);
        runtime.focus_widget(id);
        runtime.update(SIZE);
        collector.command(UiInputCommand::SelectAll);
        collector.insert_text("17.5");
        collector.key_input(UiInputKey::Enter, true, false);
        collector.key_input(UiInputKey::Escape, true, false);
        let actions = frame(&mut runtime, &mut collector).actions;
        assert_eq!(
            actions
                .iter()
                .filter(|a| a.kind == UiActionKind::EditConfirmed)
                .count(),
            1
        );
        let confirmed = actions
            .iter()
            .position(|a| a.kind == UiActionKind::EditConfirmed)
            .unwrap();
        if let Some(cancelled) = actions
            .iter()
            .position(|a| a.kind == UiActionKind::EditCancelled)
        {
            assert!(confirmed < cancelled);
        }
        assert_eq!(value(&runtime, id), 17.5);
    }
}

#[cfg(test)]
mod precision_acceptance_tests {
    use super::*;
    #[test]
    fn malformed_replacement_never_silently_changes_the_authored_number() {
        let mut input = InputNumber::new();
        input.set_format("roundtrip");
        input.set_value(1.25);
        for text in ["2oops18", "2e--18", "2e18e2", "1.2.3", "１２", "2e", "2e-"] {
            assert_eq!(confirm(&mut input, text), InputNumberEvent::None, "{text}");
            assert_eq!(input.value(), 1.25, "{text}");
            input.update_interaction(EventState::default());
            assert_eq!(input.edit_buffer, "1.25", "{text}");
        }
        assert_eq!(
            confirm(&mut input, "+2E-18"),
            InputNumberEvent::Changed(2e-18)
        );
    }
    #[test]
    fn scientific_drafts_allow_incremental_exponents_and_bound_paste_size() {
        assert_eq!(sanitize_insert("2", 1, "e"), "e");
        assert_eq!(sanitize_insert("2e", 2, "-"), "-");
        assert_eq!(sanitize_insert("2e-", 3, "18"), "18");
        assert_eq!(sanitize_insert("2e-18", 2, "e"), "");
        assert_eq!(sanitize_insert("", 0, &"1".repeat(1024)).len(), 1024);
        assert_eq!(sanitize_insert("", 0, &"1".repeat(1025)), "");
    }
    fn confirm(input: &mut InputNumber, text: &str) -> InputNumberEvent {
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                select_all: true,
                insert: Some(text.into()),
                submit: true,
                ..Default::default()
            }),
            ..Default::default()
        })
    }
    #[test]
    fn tiny_finite_confirmations_and_setters_are_not_lost_to_an_absolute_epsilon() {
        let mut input = InputNumber::new();
        input.set_format("roundtrip");
        for value in [1e-18, -1e-18, 1e-30, 0.] {
            assert_eq!(
                confirm(&mut input, &value.to_string()),
                InputNumberEvent::Changed(value)
            );
            assert_eq!(input.value().to_bits(), value.to_bits());
            input.update_interaction(EventState::default());
            assert_eq!(
                input.edit_buffer.parse::<f64>().unwrap().to_bits(),
                value.to_bits()
            );
        }
        input.set_value(1e-18);
        assert_eq!(input.value(), 1e-18);
        assert_ne!(input.edit_buffer, "0");
        input.set_value(2e-18);
        assert_eq!(input.value(), 2e-18);
        assert_eq!(confirm(&mut input, "2e-18"), InputNumberEvent::None);
    }
    #[test]
    fn nonfinite_actual_text_confirmation_is_rejected_before_a_changed_event_or_model_write() {
        let mut input = InputNumber::new();
        input.set_format("roundtrip");
        input.set_value(1.25);
        for text in ["NaN", "inf", "-inf", "1e999", "-1e999"] {
            assert_eq!(confirm(&mut input, text), InputNumberEvent::None);
            assert_eq!(input.value(), 1.25);
            input.update_interaction(EventState::default());
            assert_eq!(input.edit_buffer, "1.25");
        }
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            input.set_value(value);
            assert_eq!(input.value(), 1.25);
        }
        assert_eq!(
            confirm(&mut input, "1e-18"),
            InputNumberEvent::Changed(1e-18)
        );
    }
    #[test]
    fn optional_roundtrip_display_preserves_finite_bits_after_real_focus_enter_and_blur() {
        let mut input = InputNumber::new();
        input.set_format("roundtrip");
        for value in [1e-18, 1.2345678901234567, -1e100] {
            input.set_value(value);
            assert_eq!(
                input.edit_buffer.parse::<f64>().unwrap().to_bits(),
                value.to_bits()
            );
            input.update_interaction(EventState {
                focus: true,
                ..Default::default()
            });
            assert_eq!(
                input.update_interaction(EventState {
                    focus: true,
                    text_edit: Some(TextEditState {
                        submit: true,
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                InputNumberEvent::None
            );
            input.update_interaction(EventState::default());
            assert_eq!(input.value().to_bits(), value.to_bits());
            assert_eq!(
                input.edit_buffer.parse::<f64>().unwrap().to_bits(),
                value.to_bits()
            );
        }
    }
}

#[cfg(test)]
mod measurement_context_tests {
    use super::*;
    use crate::font::{FontAtlas, FontManager, TextBoundary};
    use crate::widgets::widget::with_font_measurement_context;

    #[test]
    fn stale_numeric_hit_cache_and_ime_caret_are_rejected_before_repaint() {
        let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        let mut input = InputNumber::new();
        input.set_value(12345.);
        input.set_prefix("kg");
        input.layout(Vec2::ZERO, Vec2::new(220., 36.));
        input.update_interaction(EventState {
            focus: true,
            ..Default::default()
        });
        with_font_measurement_context(&atlas, || {
            {
                let mut font = atlas.borrow_mut();
                let mut renderer = Renderer::new(&mut font, None);
                input.render(&mut renderer);
            }
            assert!(input.ime_cursor_rect().is_some());
            {
                let mut cache = input.text_geometry.borrow_mut();
                let cache = cache.as_mut().unwrap();
                let mut poisoned = (*cache.geometry).clone();
                poisoned.lines[0].boundaries = vec![TextBoundary {
                    byte: input.edit_buffer.len(),
                    x: 0.,
                }];
                cache.geometry = Arc::new(poisoned);
            }
            atlas.borrow_mut().set_scale_factor(2.);
            let rasterizations = atlas.borrow().glyph_rasterizations();
            let version = atlas.borrow().texture_version();
            assert_eq!(input.ime_cursor_rect(), None);
            assert_eq!(input.cursor_from_pointer(Vec2::new(-10000., 0.)), 0);
            assert_eq!(atlas.borrow().glyph_rasterizations(), rasterizations);
            assert_eq!(atlas.borrow().texture_version(), version);
        });
    }

    #[test]
    fn transient_numeric_or_prefix_geometry_is_retried_with_the_same_stamp() {
        let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        let mut input = InputNumber::new();
        input.set_value(12345.);
        input.set_prefix("kg");
        input.layout(Vec2::ZERO, Vec2::new(220., 36.));
        with_font_measurement_context(&atlas, || {
            let primary = super::super::widget::editing_text_layout_with_request(
                &input.edit_buffer,
                input.style.font_size,
                None,
                &crate::FontRequest::default(),
            )
            .unwrap();
            let stamp = primary.stamp;
            let origin = input.text_origin();
            let rasterizations = atlas.borrow().glyph_rasterizations();
            let version = atlas.borrow().texture_version();
            let mut degraded = (*primary).clone();
            degraded
                .source_diagnostics
                .push(crate::font::MeasuredSourceDiagnostic {
                    font: crate::font::FontId::default(),
                    source: uuid::Uuid::nil(),
                    error: crate::font::FontLoadError::Invalid(
                        "injected transient source access failure",
                    ),
                });
            let mut poisoned = (*degraded.geometry).clone();
            poisoned.lines[0].boundaries = vec![TextBoundary {
                byte: input.edit_buffer.len(),
                x: 0.,
            }];
            degraded.geometry = Arc::new(poisoned);

            for (candidate, prefix_reusable) in [(&degraded, true), (&*primary, false)] {
                input.cache_geometry(&input.edit_buffer, &primary, origin, true);
                assert!(input.text_geometry.borrow().is_some());
                input.cache_geometry(&input.edit_buffer, candidate, origin, prefix_reusable);
                assert!(input.text_geometry.borrow().is_none());
                assert_eq!(input.cursor_from_pointer(Vec2::new(-10000., 0.)), 0);
                assert_eq!(super::super::widget::font_measurement_stamp(), stamp);
            }
            // 测量恢复正常后，可在相同标记下重新保留结果。
            input.cache_geometry(&input.edit_buffer, &primary, origin, true);
            let cache = input.text_geometry.borrow();
            let recovered = cache.as_ref().unwrap();
            assert_eq!(recovered.stamp, stamp);
            assert!(Arc::ptr_eq(&recovered.geometry, &primary.geometry));
            assert_eq!(atlas.borrow().glyph_rasterizations(), rasterizations);
            assert_eq!(atlas.borrow().texture_version(), version);
        });
    }

    #[test]
    fn painted_numeric_fallback_keeps_its_prefix_origin_until_repaint() {
        let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        let mut input = InputNumber::new();
        input.set_value(12345.);
        input.set_prefix("kg");
        input.layout(Vec2::ZERO, Vec2::new(240., 36.));
        with_font_measurement_context(&atlas, || {
            let primary = super::super::widget::editing_text_layout_with_request(
                &input.edit_buffer,
                input.style.font_size,
                None,
                &crate::FontRequest::default(),
            )
            .unwrap();
            let mut fallback = (*primary).clone();
            fallback
                .source_diagnostics
                .push(crate::font::MeasuredSourceDiagnostic {
                    font: crate::font::FontId::default(),
                    source: uuid::Uuid::nil(),
                    error: crate::font::FontLoadError::Invalid("injected transient source"),
                });
            let mut wide = (*fallback.geometry).clone();
            for boundary in wide.lines.iter_mut().flat_map(|line| &mut line.boundaries) {
                boundary.x *= 3.;
            }
            fallback.geometry = Arc::new(wide);
            let local = (0..1000)
                .map(|x| Vec2::new(x as f32 * 0.25, 1.))
                .find(|p| primary.geometry.hit_test(*p) != fallback.geometry.hit_test(*p))
                .unwrap();
            let displayed_origin = Vec2::new(77., 4.);
            input.cache_geometry(&input.edit_buffer, &fallback, displayed_origin, false);
            assert!(input.text_geometry.borrow().is_none());
            *input.painted_geometry.borrow_mut() =
                Some(input.make_geometry(&input.edit_buffer, &fallback, displayed_origin));
            assert_eq!(
                input.cursor_from_pointer(local + displayed_origin),
                fallback.geometry.hit_test(local)
            );
            assert_eq!(
                super::super::widget::font_measurement_stamp(),
                primary.stamp
            );
            let next_origin = Vec2::new(33., 4.);
            *input.painted_geometry.borrow_mut() =
                Some(input.make_geometry(&input.edit_buffer, &primary, next_origin));
            assert_eq!(
                input.cursor_from_pointer(local + next_origin),
                primary.geometry.hit_test(local)
            );
        });
    }

    #[test]
    fn failed_numeric_prefix_paint_retires_the_previous_cpu_hit_candidate() {
        let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        let mut input = InputNumber::new();
        input.set_value(12345.);
        input.set_prefix("kg");
        input.layout(Vec2::ZERO, Vec2::new(240., 36.));
        with_font_measurement_context(&atlas, || {
            let measured = super::super::widget::editing_text_layout_with_request(
                &input.edit_buffer,
                input.style.font_size,
                None,
                &crate::FontRequest::default(),
            )
            .unwrap();
            *input.painted_geometry.borrow_mut() =
                Some(input.make_geometry(&input.edit_buffer, &measured, Vec2::ZERO));
            assert!(input.painted_geometry.borrow().is_some());
            atlas
                .borrow_mut()
                .set_limits(crate::font::FontAtlasLimits {
                    max_glyphs: 1,
                    ..Default::default()
                })
                .unwrap();
            {
                let mut font = atlas.borrow_mut();
                let mut renderer = Renderer::new(&mut font, None);
                input.render(&mut renderer);
            }
            assert!(atlas.borrow().last_error().is_some());
            assert!(input.painted_geometry.borrow().is_none());
            assert!(input.ime_cursor_rect().is_none());
        });
    }

    #[test]
    fn widget_capture_restores_held_numeric_editing_projections() {
        let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        let mut input = InputNumber::new();
        input.set_value(12345.);
        input.set_prefix("kg");
        input.layout(Vec2::ZERO, Vec2::new(240., 36.));
        with_font_measurement_context(&atlas, || {
            let measured = super::super::widget::editing_text_layout_with_request(
                &input.edit_buffer,
                input.style.font_size,
                None,
                &crate::FontRequest::default(),
            )
            .unwrap();
            let held_origin = Vec2::new(77., 4.);
            let held_caret = Rect::from_min_max(Vec2::new(17., 4.), Vec2::new(18., 24.));
            *input.painted_geometry.borrow_mut() =
                Some(input.make_geometry(&input.edit_buffer, &measured, held_origin));
            input.text_geometry.borrow_mut().take();
            input.text_scroll.set(9.);
            input.caret_rect.set(Some(held_caret));
            input.caret_stamp.set(Some(measured.stamp));
            {
                let mut font = atlas.borrow_mut();
                let mut capture = Renderer::new_with_widget_capture(&mut font, None);
                input.render(&mut capture);
            }
            let snapshot = input.painted_geometry.borrow();
            let snapshot = snapshot.as_ref().unwrap();
            assert!(Arc::ptr_eq(&snapshot.geometry, &measured.geometry));
            assert_eq!(snapshot.origin, held_origin);
            assert!(input.text_geometry.borrow().is_none());
            assert_eq!(input.text_scroll.get(), 9.);
            assert_eq!(input.caret_rect.get(), Some(held_caret));
            assert_eq!(input.caret_stamp.get(), Some(measured.stamp));
        });
    }
}
