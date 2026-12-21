use super::*;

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
pub(super) enum InputRegion {
    Field,
    Increment,
    Decrement,
}

/// 缓存数字文本的测量依据、布局几何和测量标记，供光标与命中复用。
#[derive(Clone, Debug)]
pub(super) struct NumberGeometry {
    pub(super) text: String,
    pub(super) field: Rect,
    pub(super) font_size: f32,
    pub(super) padding: Vec2,
    pub(super) prefix: String,
    pub(super) geometry: Arc<crate::font::TextGeometry>,
    pub(super) stamp: crate::font::MeasurementStamp,
    pub(super) origin: Vec2,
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

impl Default for InputNumberStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 数字控件的业务数据、约束、修饰文本与脏标记。
#[derive(Clone, Debug)]
pub(super) struct InputNumberModel {
    pub(super) value: f64,
    pub(super) min: Option<f64>,
    pub(super) max: Option<f64>,
    pub(super) step: f64,
    pub(super) format: Option<String>,
    pub(super) prefix: String,
    pub(super) prefix_color: Option<Color32>,
    pub(super) suffix: String,
    pub(super) drag_to_adjust: bool,
    pub(super) mixed: bool,
    pub(super) enabled: bool,
    pub(super) read_only: bool,
    pub(super) error: Option<String>,
    pub(super) theme: Theme,
    pub(super) theme_style: Option<fn(&crate::Theme, &mut InputNumberStyle)>,
    pub(super) theme_managed: bool,
    pub(super) declarative_managed: bool,
    pub(super) dirty: bool,
    pub(super) layout_dirty: bool,
}

/// 数字控件的布局区域、光标及文本测量缓存。
#[derive(Clone, Debug)]
pub(super) struct InputNumberGeometry {
    pub(super) bounds: Rect,
    pub(super) control_bounds: Rect,
    pub(super) field_bounds: Rect,
    pub(super) increment_bounds: Rect,
    pub(super) decrement_bounds: Rect,
    pub(super) caret_rect: Cell<Option<Rect>>,
    pub(super) caret_stamp: Cell<Option<crate::font::MeasurementStamp>>,
    pub(super) text_geometry: RefCell<Option<NumberGeometry>>,
    pub(super) painted_geometry: RefCell<Option<NumberGeometry>>,
    pub(super) text_scroll: Cell<f32>,
}

impl Default for InputNumberGeometry {
    fn default() -> Self {
        let zero = Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
        Self {
            bounds: zero,
            control_bounds: zero,
            field_bounds: zero,
            increment_bounds: zero,
            decrement_bounds: zero,
            caret_rect: Cell::new(None),
            caret_stamp: Cell::new(None),
            text_geometry: RefCell::new(None),
            painted_geometry: RefCell::new(None),
            text_scroll: Cell::new(0.0),
        }
    }
}

/// 文本编辑草稿、焦点与编辑会话租约状态。
#[derive(Clone, Debug, Default)]
pub(super) struct InputNumberEditState {
    pub(super) focused: bool,
    pub(super) focus_visible: bool,
    pub(super) edit_buffer: String,
    pub(super) buffer_modified: bool,
    pub(super) composition_pending: bool,
    pub(super) edit_revision: u64,
    pub(super) edit_session: bool,
    pub(super) edit_session_value: f64,
    pub(super) submitted_value: Option<f64>,
    pub(super) cursor: usize,
    pub(super) selection_anchor: Option<usize>,
    pub(super) field_text_mode: bool,
}

/// 数字框及上下步进按钮的交互动效状态。
#[derive(Clone, Debug, Default)]
pub(super) struct InputNumberMotionState {
    pub(super) field: InteractionMotion,
    pub(super) spinner: InteractionMotion,
    pub(super) upper: InteractionMotion,
    pub(super) lower: InteractionMotion,
}

impl InputNumberMotionState {
    pub(super) fn is_active(&self) -> bool {
        self.field.is_active()
            || self.spinner.is_active()
            || self.upper.is_active()
            || self.lower.is_active()
    }
}

/// 互斥的指针手势状态机，取代平铺布尔标志。
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(super) enum GestureState {
    #[default]
    Idle,
    PressedField {
        origin: Vec2,
    },
    SelectingText,
    ScrubbingField {
        origin_x: f32,
        start_value: f64,
        scrub_value: f64,
    },
    ScrubbingSpinner {
        region: InputRegion,
        origin: Vec2,
        start_value: f64,
        moved: bool,
    },
}

impl GestureState {
    pub(super) fn is_dragging(&self) -> bool {
        matches!(
            self,
            Self::ScrubbingField { .. } | Self::ScrubbingSpinner { .. }
        )
    }

    pub(super) fn is_field_scrubbing(&self) -> bool {
        matches!(self, Self::ScrubbingField { .. })
    }

    pub(super) fn is_selecting_text(&self) -> bool {
        matches!(self, Self::SelectingText)
    }

    pub(super) fn active_region(&self) -> Option<InputRegion> {
        match self {
            Self::Idle => None,
            Self::PressedField { .. } | Self::SelectingText | Self::ScrubbingField { .. } => {
                Some(InputRegion::Field)
            }
            Self::ScrubbingSpinner { region, .. } => Some(*region),
        }
    }

    pub(super) fn drag_moved(&self) -> bool {
        matches!(self, Self::ScrubbingSpinner { moved: true, .. })
    }

    pub(super) fn drag_start_value(&self) -> Option<f64> {
        match self {
            Self::ScrubbingField { start_value, .. }
            | Self::ScrubbingSpinner { start_value, .. } => Some(*start_value),
            _ => None,
        }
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

    pub(super) fn themed(style: InputNumberStyle, theme_managed: bool) -> Self {
        let mut input = Self {
            id: Uuid::new_v4(),
            field_label: None,
            model: InputNumberModel {
                value: 0.0,
                min: None,
                max: None,
                step: 1.0,
                format: None,
                prefix: String::new(),
                prefix_color: None,
                suffix: String::new(),
                drag_to_adjust: false,
                mixed: false,
                enabled: true,
                read_only: false,
                error: None,
                theme: Theme::default(),
                theme_managed,
                theme_style: None,
                declarative_managed: false,
                dirty: true,
                layout_dirty: true,
            },
            geometry: InputNumberGeometry::default(),
            style,
            edit: InputNumberEditState::default(),
            motion: InputNumberMotionState::default(),
            hovered: None,
            gesture: GestureState::Idle,
            scrub_fine: false,
            context_menu: crate::widgets::edit_context_menu::EditContextMenu::default(),
        };
        input.sync_buffer_with_value();
        input
    }

    pub(super) fn apply_resolved_style(&mut self, style: InputNumberStyle) {
        if self.style == style {
            return;
        }
        self.model.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.model.dirty = true;
    }

    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: InputNumberStyle) {
        self.model.theme_managed = false;
        self.model.declarative_managed = true;
        self.apply_resolved_style(style);
    }

    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.model.declarative_managed
    }

    /// 返回当前数字运行值，不解析未确认文本缓冲区。
    pub fn value(&self) -> f64 {
        self.model.value
    }

    /// 按与 set_value 相同的约束归一化宿主值，不修改控件状态。
    pub fn normalize_value(&self, value: f64) -> f64 {
        if value.is_finite() {
            self.clamp_value(value)
        } else {
            self.model.value
        }
    }

    /// 按有限值与上下限静默设置运行值；相同回显保留草稿，实际变化替换文本缓冲区。
    pub fn set_value(&mut self, value: f64) {
        let clamped = self.normalize_value(value);
        if self.model.value != clamped {
            self.model.value = clamped;
            // 权威值变化会替换当前草稿，聚焦期间也如此。
            // 重复设置相同值保留进行中的草稿。
            self.sync_buffer_with_value();
            self.model.dirty = true;
        }
    }

    /// 保存可选上下限，再按同一约束重新接纳当前运行值，不产生用户动作。
    pub fn set_bounds(&mut self, min: Option<f64>, max: Option<f64>) {
        self.model.min = min;
        self.model.max = max;
        self.set_value(self.model.value);
    }

    /// 仅接受有限正步长；有效更新结束当前拖动，必要时约束运行值。
    pub fn set_step(&mut self, step: f64) {
        if step.is_finite() && step > 0.0 {
            self.model.step = step;
            if self.gesture.is_dragging() {
                self.gesture = GestureState::Idle;
            }
            let clamped = self.clamp_value(self.model.value);
            if self.model.value != clamped {
                self.model.value = clamped;
                if !self.edit.focused {
                    self.sync_buffer_with_value();
                }
                self.model.dirty = true;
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
        if self.model.format != next {
            self.model.format = next;
            self.sync_buffer_with_value();
        }
    }

    /// 返回当前显示格式配置。
    pub fn format(&self) -> Option<&str> {
        self.model.format.as_deref()
    }

    /// 设置固定的前置标签列，独立于数字编辑缓冲区。
    /// 空前缀会移除此列；点击该列将文本光标置于开头。
    pub fn set_prefix(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.model.prefix != text {
            self.model.prefix = text;
            self.geometry.caret_rect.set(None);
            self.model.dirty = true;
        }
    }

    /// 返回独立于数字缓冲区的前置标签。
    pub fn prefix(&self) -> &str {
        &self.model.prefix
    }

    /// 覆盖前置标签颜色；禁用字段使用主题的禁用文字色。
    pub fn set_prefix_color(&mut self, color: Color32) {
        if self.model.prefix_color != Some(color) {
            self.model.prefix_color = Some(color);
            self.model.dirty = true;
        }
    }

    /// 非编辑状态下，在格式化数字后追加仅供显示的单位。
    /// 单位不参与解析、文本选择或剪贴板内容。
    pub fn set_suffix(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.model.suffix != text {
            self.model.suffix = text;
            self.model.dirty = true;
        }
    }

    /// 返回仅用于显示的后置单位。
    pub fn suffix(&self) -> &str {
        &self.model.suffix
    }

    /// 设置数字文本区是否支持横向拖动调值，默认关闭。
    pub fn set_drag_to_adjust(&mut self, enabled: bool) {
        self.model.drag_to_adjust = enabled;
        self.edit.field_text_mode = false;
    }

    /// 返回文本区横向拖动调值的配置。
    pub fn drag_to_adjust(&self) -> bool {
        self.model.drag_to_adjust
    }

    /// 返回当前是否处于多选混合值视觉态（非编辑时显示 `—`）。
    pub fn is_mixed(&self) -> bool {
        self.model.mixed
    }

    /// 静默切换多选混合值视觉态；仅影响非编辑态绘制，不改变运行值或布局。
    pub fn set_mixed(&mut self, mixed: bool) {
        if self.model.mixed != mixed {
            self.model.mixed = mixed;
            self.model.dirty = true;
        }
    }

    pub(super) fn is_editing(&self) -> bool {
        self.edit.focused
            && self.model.enabled
            && !self.model.read_only
            && (!self.model.drag_to_adjust || self.edit.field_text_mode || self.edit.focus_visible)
    }

    /// 返回控件当前可用状态。
    pub fn is_enabled(&self) -> bool {
        self.model.enabled
    }

    /// 切换可用性并提高编辑代际；禁用时退役编辑、拖动、文本选择和焦点，恢复运行值文本。
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.model.enabled == enabled {
            return;
        }
        self.edit.edit_revision = self.edit.edit_revision.wrapping_add(1);
        self.model.enabled = enabled;
        if !enabled {
            self.hovered = None;
            self.gesture = GestureState::Idle;
            self.edit.edit_session = false;
            self.edit.focused = false;
            self.edit.focus_visible = false;
            self.context_menu.close();
            self.sync_buffer_with_value();
            self.motion.field.snap_to(false, false, false);
        }
        self.model.dirty = true;
    }

    /// 取消所有者或依据已过期的手势，不改变可用性，也不抢占焦点。
    /// 此操作不提交数值，也不发出 ValueChanged 动作。
    pub fn cancel_edit(&mut self) {
        self.edit.edit_session = false;
        self.edit.field_text_mode = false;
        self.gesture = GestureState::Idle;
        self.context_menu.close();
        self.sync_buffer_with_value();
    }

    /// 返回数字字段当前只读状态。
    pub fn is_read_only(&self) -> bool {
        self.model.read_only
    }

    /// 切换只读状态并提高编辑代际；清除编辑与指针暂态，恢复运行值文本但不抢占焦点。
    pub fn set_read_only(&mut self, read_only: bool) {
        if self.model.read_only != read_only {
            self.edit.edit_revision = self.edit.edit_revision.wrapping_add(1);
            self.model.read_only = read_only;
            self.gesture = GestureState::Idle;
            self.edit.edit_session = false;
            self.sync_buffer_with_value();
            self.model.dirty = true;
        }
    }

    /// 返回当前逻辑焦点状态。
    pub fn is_focused(&self) -> bool {
        self.edit.focused
    }

    /// 仅在存在实际数字草稿或未确认 IME 组合文本时返回 true。
    /// 单纯聚焦、导航、选择或显示舍入不算编辑。
    pub fn has_unconfirmed_edit(&self) -> bool {
        // 横向拖动也有待确认值，但不进入显示文本光标的编辑模式。
        self.edit.focused
            && self.model.enabled
            && !self.model.read_only
            && (self.edit.composition_pending
                || self.edit.buffer_modified
                || (self.gesture.is_dragging()
                    && self
                        .gesture
                        .drag_start_value()
                        .is_some_and(|start| self.model.value.to_bits() != start.to_bits())))
    }

    /// 返回当前是否需要绘制键盘焦点环。
    pub fn is_focus_visible(&self) -> bool {
        self.edit.focus_visible
    }

    /// 返回当前错误说明。
    pub fn error(&self) -> Option<&str> {
        self.model.error.as_deref()
    }

    /// 裁剪错误说明首尾空白；空文本等价于清除错误，实际变化请求布局与绘制。
    pub fn set_error(&mut self, message: impl Into<String>) {
        let message = message.into();
        let message = message.trim();
        if message.is_empty() {
            self.clear_error();
            return;
        }
        if self.model.error.as_deref() != Some(message) {
            self.model.error = Some(message.to_string());
            self.model.dirty = true;
            self.model.layout_dirty = true;
        }
    }

    /// 清除错误说明，仅在原有错误存在时请求布局与绘制。
    pub fn clear_error(&mut self) {
        if self.model.error.take().is_some() {
            self.model.dirty = true;
            self.model.layout_dirty = true;
        }
    }

    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &InputNumberStyle {
        &self.style
    }

    theme_style_setter!(InputNumberStyle, model);

    /// 取得完整可变样式并退出主题与声明式样式管理；访问即请求布局与绘制，即使调用方不改值。
    pub fn style_mut(&mut self) -> &mut InputNumberStyle {
        self.model.theme_managed = false;
        self.model.declarative_managed = false;
        self.model.dirty = true;
        self.model.layout_dirty = true;
        &mut self.style
    }

    pub(crate) fn advance_motion(&mut self, delta_seconds: f32, theme: MotionTheme) {
        if self.motion.field.update(
            self.model.enabled
                && matches!(
                    self.hovered,
                    Some(InputRegion::Field | InputRegion::Increment | InputRegion::Decrement)
                ),
            self.model.enabled && self.gesture.is_dragging(),
            self.model.enabled && self.edit.focus_visible,
            delta_seconds,
            theme,
        ) {
            self.model.dirty = true;
        }
        let visible = self.model.enabled
            && !self.model.read_only
            && (self.hovered.is_some() || self.gesture.is_dragging());
        self.model.dirty |= self
            .motion
            .spinner
            .update(visible, false, false, delta_seconds, theme);
        self.model.dirty |= self.motion.upper.update(
            visible && self.hovered == Some(InputRegion::Increment),
            false,
            false,
            delta_seconds,
            theme,
        );
        self.model.dirty |= self.motion.lower.update(
            visible && self.hovered == Some(InputRegion::Decrement),
            false,
            false,
            delta_seconds,
            theme,
        );
    }

    pub(super) fn has_error(&self) -> bool {
        self.model.enabled
            && self
                .model
                .error
                .as_deref()
                .is_some_and(|error| !error.trim().is_empty())
    }

    pub(super) fn sync_buffer_with_value(&mut self) {
        self.edit.composition_pending = false;
        self.edit.edit_revision = self.edit.edit_revision.wrapping_add(1);
        // 显示精度变化不算编辑；用户实际修改数字缓冲区之前，
        // Enter／失焦必须精确保留已接受值的可回读精度。
        self.edit.buffer_modified = false;
        self.edit.edit_buffer = self.format_value();
        self.edit.cursor = self.edit.edit_buffer.len();
        self.edit.selection_anchor = None;
        self.model.dirty = true;
    }

    pub(super) fn format_value(&self) -> String {
        if self.model.format.as_deref() == Some("roundtrip") {
            return if self.model.value != 0.
                && (self.model.value.abs() < 1e-6 || self.model.value.abs() >= 1e12)
            {
                format!("{:e}", self.model.value)
            } else {
                self.model.value.to_string()
            };
        }
        if self.model.format.is_none()
            && self.model.value != 0.0
            && (self.model.value.abs() < 1e-6 || self.model.value.abs() >= 1e12)
        {
            let scientific = format!("{:.6e}", self.model.value);
            if let Some((mantissa, exponent)) = scientific.split_once('e') {
                return format!(
                    "{}e{exponent}",
                    mantissa.trim_end_matches('0').trim_end_matches('.')
                );
            }
            return scientific;
        }
        let decimals = self
            .model
            .format
            .as_deref()
            .and_then(decimal_places)
            .unwrap_or_else(|| {
                decimal_parts(self.model.step)
                    .map(|(_, e)| (-e).max(6) as usize)
                    .unwrap_or(6)
                    .min(15)
            })
            .min(100);
        let mut text = format!(
            "{value:.decimals$}",
            value = self.model.value,
            decimals = decimals
        );
        if let Some((_, fraction)) = self
            .model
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
        if self.model.format.is_none() && text.contains('.') {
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

    pub(super) fn clamp_value(&self, value: f64) -> f64 {
        let mut clamped = value;
        if let Some(min) = self.model.min
            && clamped < min
        {
            clamped = min;
        }
        if let Some(max) = self.model.max
            && clamped > max
        {
            clamped = max;
        }
        clamped
    }

    pub(super) fn effective_step(&self) -> f64 {
        self.model.step
    }
}
