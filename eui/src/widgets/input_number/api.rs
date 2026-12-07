use super::*;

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

    pub(super) fn prefix_column_width(&self, measured_width: f32) -> f32 {
        if self.prefix.is_empty() {
            0.0
        } else {
            // 即使使用比例字体，X、Y、Z 仍占相同列宽。
            measured_width.max(self.style.font_size) + 6.0
        }
    }

    pub(super) fn arrange_regions(&mut self, new_bounds: Rect, control_height: f32) {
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

    pub(super) fn is_editing(&self) -> bool {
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

    pub(super) fn spinner_rects(&self) -> (Rect, Rect) {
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

    pub(super) fn error_height(&self) -> f32 {
        if self.has_error() {
            self.style.error_gap + self.style.error_font_size * 1.2
        } else {
            0.0
        }
    }

    pub(super) fn has_error(&self) -> bool {
        self.enabled
            && self
                .error
                .as_deref()
                .is_some_and(|error| !error.trim().is_empty())
    }

    pub(super) fn sync_buffer_with_value(&mut self) {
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

    pub(super) fn format_value(&self) -> String {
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

    pub(super) fn clamp_value(&self, value: f64) -> f64 {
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

    pub(super) fn effective_step(&self) -> f64 {
        self.step
    }
}
