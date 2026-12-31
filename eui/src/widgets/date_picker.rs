//! 日期选择框：输入框与单月日历浮层。

use crate::geometry::{place_popup_below_or_flip_above, rect_contains};
use crate::widgets::widget::WidgetExt;
mod events;
mod interaction;
mod paint;
#[cfg(test)]
#[path = "date_picker/tests.rs"]
mod regression_tests;
use interaction::parse_date;
use paint::render_date_picker_popup;

use chrono::{Datelike, Local};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    TextInput, TextInputStyle, UiAction, UiActionKind, UiActionValue,
    widget::{
        EventState, SemanticsRole, Widget, WidgetId, WidgetSemantics, WidgetUpdate,
        estimate_text_size,
    },
};
use crate::{
    motion::MotionTheme,
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 不带时区的公历日期。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DateValue {
    year: u16,
    month: u8,
    day: u8,
}

impl DateValue {
    /// 仅在年份与公历月日均有效时构造无时区日期，否则返回 None。
    pub fn from_ymd(year: u16, month: u8, day: u8) -> Option<Self> {
        (year > 0 && month > 0 && month <= 12 && day > 0 && day <= days_in_month(year, month))
            .then_some(Self { year, month, day })
    }

    /// 返回日期的公历年份。
    pub const fn year(self) -> u16 {
        self.year
    }

    /// 返回 1..12 的公历月份。
    pub const fn month(self) -> u8 {
        self.month
    }

    /// 返回该月内从 1 开始的日期。
    pub const fn day(self) -> u8 {
        self.day
    }

    /// 严格解析年在前的数字日期；不忽略符号、尾随文本或重复分隔符。
    pub fn parse(value: &str) -> Option<Self> {
        ["YYYY-M-D", "YYYY/M/D", "YYYY.M.D"]
            .iter()
            .find_map(|format| parse_date(value.trim(), format))
    }

    fn today() -> Self {
        let today = Local::now().date_naive();
        let year = today.year().clamp(0, u16::MAX as i32) as u16;
        Self::from_ymd(year, today.month() as u8, today.day() as u8)
            .expect("chrono returned a valid local calendar date")
    }
}

/// 报告用户确认的日期变化、清空、浏览年月与弹层打开状态变化。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DatePickerEvent {
    #[default]
    None,
    Opened,
    Closed,
    Changed(DateValue),
    Cleared,
    PanelChanged {
        year: u16,
        month: u8,
    },
}

/// 当前浏览面板；切换面板不修改已确认日期。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DatePanelMode {
    #[default]
    Date,
    Month,
    Year,
}

/// 组合文本输入与日历面板，分别保留已确认日期、导航位置和待确认草稿。
#[derive(Clone)]
pub struct DatePicker {
    id: WidgetId,
    field_bounds: Rect,
    popup_bounds: Rect,
    available_bounds: Option<Rect>,
    clear_bounds: Rect,
    previous_year_bounds: Rect,
    previous_month_bounds: Rect,
    next_month_bounds: Rect,
    next_year_bounds: Rect,
    today_bounds: Rect,
    confirm_bounds: Rect,
    month_title_bounds: Rect,
    year_title_bounds: Rect,
    panel_mode: DatePanelMode,
    cursor: DateValue,
    draft: Option<DateValue>,
    need_confirm: bool,
    pressed_cell: Option<usize>,
    input: TextInput,
    input_dirty: bool,
    input_pointer_capture: bool,
    input_read_only: bool,
    focused: bool,
    focus_visible: bool,
    style: DatePickerStyle,
    value: Option<DateValue>,
    panel_year: u16,
    panel_month: u8,
    min_date: Option<DateValue>,
    max_date: Option<DateValue>,
    format: String,
    placeholder: String,
    allow_clear: bool,
    show_today: bool,
    enabled: bool,
    open: bool,
    hovered: Option<DateValue>,
    pointer_down: bool,
    theme: Theme,
    context_menu: super::edit_context_menu::EditContextMenu,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Default for DatePicker {
    fn default() -> Self {
        Self::new()
    }
}

impl DatePicker {
    /// 按默认主题创建空日期输入与关闭的日历弹层。
    pub fn new() -> Self {
        Self::themed(DatePickerStyle::from_theme(&Theme::default()), true)
    }

    /// 以显式日期输入与日历样式创建控件，不自动跟随主题。
    pub fn with_style(style: DatePickerStyle) -> Self {
        Self::themed(style, false)
    }

    fn themed(style: DatePickerStyle, theme_managed: bool) -> Self {
        let today = DateValue::today();
        let zero = Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
        Self {
            id: Uuid::new_v4(),
            field_bounds: zero,
            popup_bounds: zero,
            available_bounds: None,
            clear_bounds: zero,
            previous_year_bounds: zero,
            previous_month_bounds: zero,
            next_month_bounds: zero,
            next_year_bounds: zero,
            today_bounds: zero,
            confirm_bounds: zero,
            month_title_bounds: zero,
            year_title_bounds: zero,
            panel_mode: DatePanelMode::Date,
            cursor: today,
            draft: None,
            need_confirm: false,
            pressed_cell: None,
            input: TextInput::with_style(TextInputStyle::from_theme(&Theme::default())),
            input_dirty: false,
            input_pointer_capture: false,
            input_read_only: false,
            focused: false,
            focus_visible: false,
            style,
            value: None,
            panel_year: today.year,
            panel_month: today.month,
            min_date: None,
            max_date: None,
            format: "YYYY-MM-DD".to_string(),
            placeholder: crate::locale::current_text(crate::UiTextKey::DatePlaceholder),
            allow_clear: true,
            show_today: true,
            enabled: true,
            open: false,
            hovered: None,
            pointer_down: false,
            theme: Theme::default(),
            context_menu: super::edit_context_menu::EditContextMenu::default(),
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    /// 返回内置右键编辑菜单（打开后按需创建）。
    pub fn context_menu(&self) -> Option<&crate::ContextMenu> {
        self.context_menu.as_context_menu()
    }

    /// 返回当前已确认日期，不包含待确认草稿。
    pub fn value(&self) -> Option<DateValue> {
        self.value
    }

    /// 静默替换已确认值并同步输入与草稿；非空日期同时更新浏览年月。
    pub fn set_value(&mut self, value: Option<DateValue>) {
        if self.value != value {
            self.value = value;
            if let Some(value) = value {
                self.panel_year = value.year;
                self.panel_month = value.month;
            }
            self.sync_input();
            self.draft = value;
            self.dirty = true;
        }
    }

    /// 接受非空格式并刷新已确认日期文本；不改变日期值。
    pub fn set_format(&mut self, format: impl Into<String>) {
        let format = format.into();
        if !format.trim().is_empty() && self.format != format {
            self.format = format;
            self.sync_input();
            self.dirty = true;
        }
    }

    /// 返回当前显示格式配置。
    pub fn format(&self) -> &str {
        &self.format
    }

    /// 静默同步标准输入框的占位文本，不改变日期。
    pub fn set_placeholder(&mut self, placeholder: impl Into<String>) {
        let placeholder = placeholder.into();
        if self.placeholder != placeholder {
            self.placeholder = placeholder;
            self.input.set_placeholder(self.placeholder.clone());
            self.dirty = true;
        }
    }

    pub fn placeholder(&self) -> &str {
        &self.placeholder
    }

    /// 设置清空入口是否可用，变化时请求绘制。
    pub fn set_allow_clear(&mut self, allow_clear: bool) {
        if self.allow_clear != allow_clear {
            self.allow_clear = allow_clear;
            self.dirty = true;
        }
    }

    pub fn allow_clear(&self) -> bool {
        self.allow_clear
    }

    /// 设置今天入口可见性，变化时更新日历弹层边界。
    pub fn set_show_today(&mut self, show_today: bool) {
        if self.show_today != show_today {
            self.show_today = show_today;
            self.update_popup_bounds();
            self.dirty = true;
        }
    }

    pub fn show_today(&self) -> bool {
        self.show_today
    }

    /// 同步输入可用性；禁用时关闭日历，恢复已确认文本并清理指针、选择和悬停暂态。
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.input.set_enabled(enabled);
            if !enabled {
                self.set_open(false);
                self.context_menu.close();
                self.sync_input();
                self.pointer_down = false;
                self.pressed_cell = None;
                self.input_pointer_capture = false;
                self.hovered = None;
            }
            self.update_popup_bounds();
            self.dirty = true;
        }
    }

    /// 返回控件当前可用状态。
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// 设置可选最早日期并约束浏览面板与光标，不主动改写已确认值。
    pub fn set_min_date(&mut self, value: Option<DateValue>) {
        if self.min_date != value {
            self.min_date = value;
            self.clamp_panel();
            self.dirty = true;
        }
    }

    pub fn min_date(&self) -> Option<DateValue> {
        self.min_date
    }

    /// 设置可选最晚日期并约束浏览面板与光标，不主动改写已确认值。
    pub fn set_max_date(&mut self, value: Option<DateValue>) {
        if self.max_date != value {
            self.max_date = value;
            self.clamp_panel();
            self.dirty = true;
        }
    }

    pub fn max_date(&self) -> Option<DateValue> {
        self.max_date
    }

    /// 静默调整日历可见性；禁用时不能打开，关闭时丢弃未确认草稿并恢复已确认文本。
    pub fn set_open(&mut self, open: bool) {
        let open = open && self.enabled;
        if self.open != open {
            self.open = open;
            self.pressed_cell = None;
            self.pointer_down = false;
            self.hovered = None;
            self.panel_mode = DatePanelMode::Date;
            if open {
                self.draft = self.value;
                self.cursor = self.value.unwrap_or_else(DateValue::today);
                self.cursor = self.clamp_date(self.cursor);
                self.panel_year = self.cursor.year;
                self.panel_month = self.cursor.month;
            } else {
                self.draft = self.value;
                self.sync_input();
            }
            self.update_popup_bounds();
            self.dirty = true;
        }
    }

    /// 返回当前目标打开状态。
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// 返回当前浏览面板的年份与月份。
    pub fn panel_date(&self) -> (u16, u8) {
        (self.panel_year, self.panel_month)
    }

    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &DatePickerStyle {
        &self.style
    }

    /// 取得完整可变样式并退出主题与声明式样式管理；访问即请求布局与绘制，即使调用方不改值。
    pub fn style_mut(&mut self) -> &mut DatePickerStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    /// 仅在日历打开时返回当前弹层矩形。
    pub fn popup_bounds(&self) -> Option<Rect> {
        self.open.then_some(self.popup_bounds)
    }

    /// 注入弹层可用视口，变化时重新计算日历位置。
    pub fn set_available_bounds(&mut self, bounds: Rect) {
        if self.available_bounds != Some(bounds) {
            self.available_bounds = Some(bounds);
            self.update_popup_bounds();
        }
    }

    fn date_is_enabled(&self, value: DateValue) -> bool {
        self.min_date.is_none_or(|min| value >= min) && self.max_date.is_none_or(|max| value <= max)
    }

    fn update_popup_bounds(&mut self) {
        if !self.open {
            self.popup_bounds = Rect::from_min_max(self.field_bounds.max, self.field_bounds.max);
            return;
        }
        let width = self.style.popup_width.max(self.field_bounds.width());
        let height = self.style.popup_padding.y * 2.0
            + self.style.header_height
            + self.style.weekday_height
            + self.style.cell_height * 6.0
            + if self.show_today || self.need_confirm {
                self.style.footer_height
            } else {
                0.0
            };
        let mut min = Vec2::new(
            self.field_bounds.min.x,
            self.field_bounds.max.y + self.style.popup_gap,
        );
        if let Some(viewport) = self.available_bounds {
            min = place_popup_below_or_flip_above(
                self.field_bounds,
                min,
                Vec2::new(width, height),
                self.style.popup_gap,
                viewport,
            );
        }
        self.popup_bounds = Rect::from_min_max(min, min + Vec2::new(width, height));
        let header = self.header_bounds();
        let center = (header.min.x + header.max.x) * 0.5;
        self.year_title_bounds = Rect::from_min_max(
            Vec2::new(center - 58., header.min.y),
            Vec2::new(center + 8., header.max.y),
        );
        self.month_title_bounds = Rect::from_min_max(
            Vec2::new(center + 8., header.min.y),
            Vec2::new(center + 58., header.max.y),
        );
        let button_width = 28.0;
        self.previous_year_bounds = Rect::from_min_max(
            header.min,
            Vec2::new(header.min.x + button_width, header.max.y),
        );
        self.previous_month_bounds = Rect::from_min_max(
            Vec2::new(header.min.x + button_width, header.min.y),
            Vec2::new(header.min.x + button_width * 2.0, header.max.y),
        );
        self.next_year_bounds = Rect::from_min_max(
            Vec2::new(header.max.x - button_width, header.min.y),
            header.max,
        );
        self.next_month_bounds = Rect::from_min_max(
            Vec2::new(header.max.x - button_width * 2.0, header.min.y),
            Vec2::new(header.max.x - button_width, header.max.y),
        );
        let footer_min = Vec2::new(
            self.popup_bounds.min.x + self.style.popup_padding.x,
            self.popup_bounds.max.y - self.style.footer_height,
        );
        self.today_bounds = Rect::from_min_max(
            footer_min,
            Vec2::new(
                if self.need_confirm {
                    (self.popup_bounds.min.x + self.popup_bounds.max.x) * 0.5
                } else {
                    self.popup_bounds.max.x - self.style.popup_padding.x
                },
                self.popup_bounds.max.y,
            ),
        );
        self.confirm_bounds = Rect::from_min_max(
            Vec2::new(
                (self.popup_bounds.min.x + self.popup_bounds.max.x) * 0.5,
                footer_min.y,
            ),
            self.popup_bounds.max - Vec2::new(self.style.popup_padding.x, 0.),
        );
    }

    fn header_bounds(&self) -> Rect {
        Rect::from_min_max(
            self.popup_bounds.min + self.style.popup_padding,
            Vec2::new(
                self.popup_bounds.max.x - self.style.popup_padding.x,
                self.popup_bounds.min.y + self.style.popup_padding.y + self.style.header_height,
            ),
        )
    }

    fn grid_bounds(&self) -> Rect {
        let min = Vec2::new(
            self.popup_bounds.min.x + self.style.popup_padding.x,
            self.popup_bounds.min.y
                + self.style.popup_padding.y
                + self.style.header_height
                + self.style.weekday_height,
        );
        Rect::from_min_max(
            min,
            Vec2::new(
                self.popup_bounds.max.x - self.style.popup_padding.x,
                min.y + self.style.cell_height * 6.0,
            ),
        )
    }

    fn cell_width(&self) -> f32 {
        self.grid_bounds().width() / 7.0
    }

    fn date_for_cell(&self, index: usize) -> Option<DateValue> {
        let first = DateValue::from_ymd(self.panel_year, self.panel_month, 1)?;
        let offset = weekday_monday_zero(first) as i32;
        add_days(first, index as i32 - offset)
    }

    fn hit_test_date(&self, position: Vec2) -> Option<DateValue> {
        let grid = self.grid_bounds();
        if !rect_contains(grid, position) {
            return None;
        }
        let column = ((position.x - grid.min.x) / self.cell_width()).floor() as usize;
        let row = ((position.y - grid.min.y) / self.style.cell_height).floor() as usize;
        let date = self.date_for_cell(row * 7 + column.min(6))?;
        self.date_is_enabled(date).then_some(date)
    }

    fn navigate_months(&mut self, delta: i32) {
        let total = ((self.panel_year as i32 - 1) * 12 + self.panel_month as i32 - 1 + delta)
            .clamp(0, u16::MAX as i32 * 12 - 1);
        self.panel_year = (total.div_euclid(12) + 1) as u16;
        self.panel_month = (total.rem_euclid(12) + 1) as u8;
        self.clamp_panel();
        self.hovered = None;
        self.dirty = true;
    }

    fn format_value(&self, value: DateValue) -> String {
        format_date(value, &self.format)
    }

    pub(crate) fn format_value_for_binding(&self, value: DateValue) -> String {
        self.format_value(value)
    }

    /// 推进日期字段与日历输入，返回值确认、清空、导航和打开状态回执。
    pub fn update_interaction(&mut self, interaction: EventState) -> DatePickerEvent {
        if !self.enabled {
            return DatePickerEvent::None;
        }
        if interaction.activate && interaction.focus && !self.open {
            self.set_open(true);
            return DatePickerEvent::Opened;
        }
        let Some(pointer) = interaction.pointer else {
            return DatePickerEvent::None;
        };
        let just_pressed = pointer.pressed && !self.pointer_down;
        self.pointer_down = pointer.pressed;
        let mut event = DatePickerEvent::None;
        if just_pressed {
            self.pressed_cell = None;
            if rect_contains(self.field_bounds, pointer.position) {
                if self.allow_clear
                    && self.value.is_some()
                    && rect_contains(self.clear_bounds, pointer.position)
                {
                    self.set_value(None);
                    self.set_open(false);
                    return DatePickerEvent::Cleared;
                }
                // 文本区定位光标时保持弹层打开。
                if !self.open || pointer.position.x >= self.field_bounds.max.x - 26. {
                    self.set_open(!self.open);
                    return if self.open {
                        DatePickerEvent::Opened
                    } else {
                        DatePickerEvent::Closed
                    };
                }
            } else if self.open {
                if rect_contains(self.year_title_bounds, pointer.position) {
                    self.panel_mode = DatePanelMode::Year;
                    self.dirty = true;
                    return self.panel_event();
                }
                if self.panel_mode != DatePanelMode::Year
                    && rect_contains(self.month_title_bounds, pointer.position)
                {
                    self.panel_mode = DatePanelMode::Month;
                    self.dirty = true;
                    return self.panel_event();
                }
                let delta = if rect_contains(self.previous_year_bounds, pointer.position) {
                    Some(-12)
                } else if rect_contains(self.previous_month_bounds, pointer.position) {
                    Some(-1)
                } else if rect_contains(self.next_month_bounds, pointer.position) {
                    Some(1)
                } else if rect_contains(self.next_year_bounds, pointer.position) {
                    Some(12)
                } else {
                    None
                };
                if let Some(delta) = delta {
                    self.navigate_panel(delta);
                    return self.panel_event();
                }
                if self.need_confirm && rect_contains(self.confirm_bounds, pointer.position) {
                    return self.confirm();
                }
                if self.show_today && rect_contains(self.today_bounds, pointer.position) {
                    let today = DateValue::today();
                    if self.date_is_enabled(today) {
                        return self.choose_date(today);
                    }
                }
                if !rect_contains(self.popup_bounds, pointer.position) {
                    self.set_open(false);
                    return DatePickerEvent::Closed;
                }
                self.pressed_cell = self.cell_at(pointer.position);
            }
        }
        if self.open {
            let hovered = if self.panel_mode == DatePanelMode::Date {
                self.hit_test_date(pointer.position)
            } else {
                None
            };
            if hovered != self.hovered {
                self.hovered = hovered;
                self.dirty = true;
            }
            if pointer.released {
                if let Some(index) = self
                    .pressed_cell
                    .take()
                    .filter(|index| Some(*index) == self.cell_at(pointer.position))
                {
                    event = self.choose_cell(index);
                }
                self.pointer_down = false;
            }
        }
        event
    }
}

impl Widget for DatePicker {
    fn handle_event(&mut self, ctx: &mut crate::EventContext<'_>, event: &crate::UiEvent) {
        if let crate::UiEventKind::Frame { delta_seconds } = &event.kind {
            if ctx.phase() == crate::UiEventPhase::Target {
                let update = self.input.update_frame(*delta_seconds, ctx.motion_theme());
                ctx.apply_widget_update(update);
            }
            return;
        }
        self.routed_event(ctx, event);
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.context_menu.visit_visible(visitor);
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.context_menu.visit_visible_mut(visitor);
    }
    fn preferred_size(&self) -> Vec2 {
        self.style.size
    }

    /// 安排日期字段、日历锚点和内嵌输入，集中执行真实几何更新。
    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::new(
            self.style.size.x.min(max_size.x),
            self.style.size.y.min(max_size.y),
        );
        self.field_bounds = Rect::from_min_max(origin, origin + size);
        self.clear_bounds = Rect::from_min_max(
            Vec2::new(self.field_bounds.max.x - 52.0, self.field_bounds.min.y),
            Vec2::new(self.field_bounds.max.x - 26.0, self.field_bounds.max.y),
        );
        self.update_popup_bounds();
        self.update_input_style();
        self.input
            .layout(self.field_bounds.min, self.field_bounds.size());
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.field_bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rounded_rect(
            self.field_bounds,
            self.style.corner_radii,
            Some(if self.enabled {
                self.style.background
            } else {
                self.style.disabled_background
            }),
            Some(StrokeStyle::new(
                if self.open || self.focus_visible {
                    self.style.focus_border_color
                } else {
                    self.style.border_color
                },
                self.style.border_width,
            )),
        );
        self.input.render(renderer);
        if self.allow_clear && self.value.is_some() {
            draw_centered(
                renderer,
                self.clear_bounds,
                "×",
                self.style.clear_color,
                self.style.font_size,
            );
        }
        let icon_bounds = Rect::from_min_max(
            Vec2::new(self.field_bounds.max.x - 26.0, self.field_bounds.min.y),
            self.field_bounds.max,
        );
        let icon_size = Vec2::new(14.0, 14.0);
        let icon_min = Vec2::new(
            icon_bounds.min.x + (icon_bounds.width() - icon_size.x) * 0.5,
            icon_bounds.min.y + (icon_bounds.height() - icon_size.y) * 0.5,
        );
        let icon = Rect::from_min_max(icon_min, icon_min + icon_size);
        renderer.draw_rounded_rect(
            icon,
            CornerRadii::same(2.0),
            None,
            Some(StrokeStyle::new(self.style.icon_color, 1.0)),
        );
        renderer.draw_rect(
            Rect::from_min_max(
                Vec2::new(icon.min.x + 1.0, icon.min.y + 4.0),
                Vec2::new(icon.max.x - 1.0, icon.min.y + 5.0),
            ),
            Some(self.style.icon_color),
            None,
        );
        for x in [icon.min.x + 4.0, icon.max.x - 4.0] {
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(x - 0.5, icon.min.y - 1.0),
                    Vec2::new(x + 0.5, icon.min.y + 3.0),
                ),
                Some(self.style.icon_color),
                None,
            );
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    /// 合并内部编辑器的失效，防止字体或尺寸变化被降为纯绘制更新。
    fn invalidation(&self) -> super::widget::WidgetInvalidation {
        let input = self.input.invalidation();
        if self.layout_dirty || input.needs_layout() {
            crate::WidgetInvalidation::Layout
        } else if self.dirty || input.needs_paint() {
            super::widget::WidgetInvalidation::Paint
        } else {
            super::widget::WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        self.input.mark_clean();
    }
    fn apply_theme(&mut self, theme: &Theme) {
        self.theme = *theme;
        if self.theme_managed {
            self.apply_resolved_style(DatePickerStyle::from_theme(theme));
        }
        self.context_menu.apply_theme(theme);
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            focus_policy: if self.enabled {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
            needs_frame: self.input.needs_frame(),
            enabled: self.enabled,
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_clipboard(&self) -> Option<&dyn crate::widgets::widget::ClipboardWidget> {
        Some(self)
    }
    fn as_clipboard_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::ClipboardWidget> {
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

impl crate::widgets::widget::OverlayWidget for DatePicker {
    fn overlay_descriptor(&self) -> Option<super::overlay::OverlayDescriptor> {
        self.popup_bounds().map(|bounds| {
            super::overlay::OverlayDescriptor::popup(
                super::overlay::OverlayKind::DatePicker,
                bounds,
            )
        })
    }

    fn dismiss_overlay(
        &mut self,
        _reason: super::overlay::OverlayDismissReason,
    ) -> Option<WidgetUpdate> {
        if !self.open {
            return None;
        }
        self.set_open(false);
        Some(WidgetUpdate::default().with_action(UiAction::new(self.id, UiActionKind::Closed)))
    }

    fn prepare_overlay(&mut self, viewport: Rect) {
        self.set_available_bounds(viewport);
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        render_date_picker_popup(self, renderer);
    }
}

impl crate::widgets::widget::ClipboardWidget for DatePicker {
    fn clipboard_snapshot(&self) -> Option<crate::ClipboardSnapshot> {
        self.input.clipboard_snapshot()
    }
    fn retire_text_edit_session(&mut self, suppress: bool) {
        self.context_menu.close();
        self.input.retire_text_edit_session(suppress);
        self.sync_input();
    }
    fn apply_clipboard_edit(&mut self, edit: &crate::ClipboardEdit) -> Option<WidgetUpdate> {
        if edit.target.widget != self.id || !self.enabled || self.input_read_only {
            return None;
        }
        let mut edit = edit.clone();
        edit.target.widget = self.input.id();
        let mut update = self.input.apply_clipboard_edit(&edit)?;
        self.input_dirty |= !update.actions.is_empty();
        update.actions.clear();
        self.dirty = true;
        Some(update)
    }
    fn ime_cursor_rect(&self) -> Option<Rect> {
        self.input.ime_cursor_rect()
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for DatePicker {
    fn semantics(&self) -> WidgetSemantics {
        self.bounded_semantics(&mut crate::SemanticsBudget::unlimited())
            .expect("built-in date picker semantics")
    }
    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: SemanticsRole::ComboBox,
            label: Some(budget.copy_text(&self.placeholder)?),
            value: Some(budget.copy_text(self.input.text())?),
            expanded: Some(self.open),
            actions: if self.enabled {
                vec![
                    crate::SemanticsActionKind::Activate,
                    crate::SemanticsActionKind::Expand,
                    crate::SemanticsActionKind::Collapse,
                    crate::SemanticsActionKind::SetValue,
                ]
            } else {
                Vec::new()
            },
            ..WidgetSemantics::default()
        })
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(usize::from(self.context_menu.is_visible()))
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        (index == 0)
            .then(|| self.context_menu.visible_widget())
            .flatten()
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        (index == 0)
            .then(|| self.context_menu.visible_widget_mut())
            .flatten()
    }
    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if target != self.id {
            return None;
        }
        if !self.enabled {
            return Some(WidgetUpdate::default());
        }
        let result = match action {
            crate::SemanticsAction::Activate => {
                self.set_open(!self.open);
                if self.open {
                    DatePickerEvent::Opened
                } else {
                    DatePickerEvent::Closed
                }
            }
            crate::SemanticsAction::Expand if !self.open => {
                self.set_open(true);
                DatePickerEvent::Opened
            }
            crate::SemanticsAction::Collapse if self.open => {
                self.set_open(false);
                DatePickerEvent::Closed
            }
            crate::SemanticsAction::SetValue(text)
                if text.is_empty() && self.allow_clear && self.value.is_some() =>
            {
                self.set_value(None);
                self.set_open(false);
                DatePickerEvent::Cleared
            }
            crate::SemanticsAction::SetValue(text) => {
                let date = self.parse_text(text).filter(|v| self.date_is_enabled(*v))?;
                // 语义设置值与输入 Enter 一样，属于显式确认。
                self.draft = Some(date);
                self.input_dirty = false;
                self.confirm()
            }
            _ => return Some(WidgetUpdate::default()),
        };
        Some(WidgetUpdate {
            actions: self.action(result).into_iter().collect(),
            ..Default::default()
        })
    }
}

impl crate::widgets::widget::WidgetSurface for DatePicker {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.style.size;
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.field_bounds != rect {
            self.field_bounds = rect;
            self.dirty = true;
        }
        self.clear_bounds = Rect::from_min_max(
            Vec2::new(self.field_bounds.max.x - 52.0, self.field_bounds.min.y),
            Vec2::new(self.field_bounds.max.x - 26.0, self.field_bounds.max.y),
        );
        self.update_popup_bounds();
        self.update_input_style();
        self.input.arrange_in_slot(self.field_bounds);
        self.layout_dirty = false;
    }
    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.context_menu.visit_all(visitor);
    }
    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.context_menu.visit_all_mut(visitor);
    }
}

/// 配置日期输入框、日历弹层及其导航和选中态的视觉参数。
#[derive(Clone, Debug, PartialEq)]
pub struct DatePickerStyle {
    pub size: Vec2,
    pub padding: Vec2,
    pub font_size: f32,
    pub header_font_size: f32,
    pub weekday_font_size: f32,
    pub footer_font_size: f32,
    pub text_color: Color32,
    pub placeholder_color: Color32,
    pub muted_text_color: Color32,
    pub disabled_text_color: Color32,
    pub selected_text_color: Color32,
    pub background: Color32,
    pub disabled_background: Color32,
    pub border_color: Color32,
    pub focus_border_color: Color32,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub icon_color: Color32,
    pub clear_color: Color32,
    pub popup_background: Color32,
    pub popup_border_color: Color32,
    pub popup_corner_radii: CornerRadii,
    pub popup_shadow: crate::frame::Shadow,
    pub popup_padding: Vec2,
    pub popup_gap: f32,
    pub popup_width: f32,
    pub header_height: f32,
    pub weekday_height: f32,
    pub cell_height: f32,
    pub footer_height: f32,
    pub hover_background: Color32,
    pub selected_background: Color32,
    pub accent_color: Color32,
}

impl DatePickerStyle {
    /// 从主题解析日期输入与日历弹层的默认视觉参数。
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        let metrics = theme.metrics;
        Self {
            size: Vec2::new(190.0, metrics.control_height),
            padding: Vec2::new(12.0, 0.0),
            font_size: theme.typography.text.font_size,
            header_font_size: theme.typography.text.font_size,
            weekday_font_size: 12.0,
            footer_font_size: 13.0,
            text_color: palette.text,
            placeholder_color: palette.muted,
            muted_text_color: palette.muted,
            disabled_text_color: Color32::from_rgba_unmultiplied(
                palette.muted.r(),
                palette.muted.g(),
                palette.muted.b(),
                128,
            ),
            selected_text_color: palette.surface,
            background: palette.field,
            disabled_background: palette.surface,
            border_color: palette.border,
            focus_border_color: palette.accent,
            border_width: 1.0,
            corner_radii: CornerRadii::same(metrics.corner_radius),
            icon_color: palette.muted,
            clear_color: palette.muted,
            popup_background: palette.surface,
            popup_border_color: palette.border,
            popup_corner_radii: CornerRadii::same(metrics.overlay_corner_radius),
            popup_shadow: theme.shadow(crate::ShadowLevel::Popup),
            popup_padding: Vec2::new(8.0, 8.0),
            popup_gap: 6.0,
            popup_width: 280.0,
            header_height: 38.0,
            weekday_height: 28.0,
            cell_height: 32.0,
            footer_height: 36.0,
            hover_background: palette.surface,
            selected_background: palette.accent,
            accent_color: palette.accent,
        }
    }
}

impl Default for DatePickerStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

fn is_leap_year(year: u16) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

fn days_from_civil(date: DateValue) -> i64 {
    let mut year = date.year as i64;
    let month = date.month as i64;
    year -= i64::from(month <= 2);
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year =
        (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + date.day as i64 - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> Option<DateValue> {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    DateValue::from_ymd(year.try_into().ok()?, month as u8, day as u8)
}

fn add_days(value: DateValue, delta: i32) -> Option<DateValue> {
    civil_from_days(days_from_civil(value) + delta as i64)
}

fn weekday_monday_zero(value: DateValue) -> u8 {
    (days_from_civil(value) + 3).rem_euclid(7) as u8
}

fn format_date(value: DateValue, format: &str) -> String {
    let chars = format.chars().collect::<Vec<_>>();
    let mut output = String::new();
    let mut index = 0;
    while index < chars.len() {
        let remaining = &chars[index..];
        if remaining.starts_with(&['Y', 'Y', 'Y', 'Y']) {
            output.push_str(&format!("{:04}", value.year));
            index += 4;
        } else if remaining.starts_with(&['M', 'M']) {
            output.push_str(&format!("{:02}", value.month));
            index += 2;
        } else if remaining[0] == 'M' {
            output.push_str(&value.month.to_string());
            index += 1;
        } else if remaining.starts_with(&['D', 'D']) {
            output.push_str(&format!("{:02}", value.day));
            index += 2;
        } else if remaining[0] == 'D' {
            output.push_str(&value.day.to_string());
            index += 1;
        } else {
            output.push(remaining[0]);
            index += 1;
        }
    }
    output
}

fn draw_centered(renderer: &mut Renderer, rect: Rect, text: &str, color: Color32, font_size: f32) {
    let size = estimate_text_size(text, font_size);
    renderer.draw_text(
        Vec2::new(
            rect.min.x + (rect.width() - size.x) * 0.5,
            rect.min.y + (rect.height() - size.y) * 0.5,
        ),
        text,
        color,
        font_size,
        None,
    );
}

impl DatePicker {
    pub(super) fn apply_event_state_impl(
        &mut self,
        interaction: EventState,
        _delta_seconds: f32,
        _motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let event = DatePicker::update_interaction(self, interaction);
        let mut update = WidgetUpdate::default();
        if let Some(action) = self.action(event) {
            update.actions.push(action);
        }
        update
    }

    /// 应用日期字段最终样式，并同步内嵌输入；尺寸变化由下一次正式布局处理。
    fn apply_resolved_style(&mut self, style: DatePickerStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.update_input_style();
        self.dirty = true;
    }
    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: DatePickerStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl DatePickerStyle {
    /// 只比较影响测量与排列的样式字段，供纯视觉更新保留布局。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.size == other.size
            && self.padding == other.padding
            && self.font_size == other.font_size
            && self.header_font_size == other.header_font_size
            && self.weekday_font_size == other.weekday_font_size
            && self.footer_font_size == other.footer_font_size
            && self.border_width == other.border_width
            && self.corner_radii == other.corner_radii
            && self.popup_corner_radii == other.popup_corner_radii
            && self.popup_padding == other.popup_padding
            && self.popup_gap == other.popup_gap
            && self.popup_width == other.popup_width
            && self.header_height == other.header_height
            && self.weekday_height == other.weekday_height
            && self.cell_height == other.cell_height
            && self.footer_height == other.footer_height
    }
}

impl DatePicker {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::widget::{EventState, PointerState};
    use crate::widgets::{Panel, UiInput, UiScene};

    #[test]
    fn validates_parses_and_formats_dates() {
        let leap_day = DateValue::from_ymd(2024, 2, 29).unwrap();
        assert_eq!(DateValue::parse("2024/02/29"), Some(leap_day));
        assert_eq!(DateValue::from_ymd(2023, 2, 29), None);
        assert_eq!(format_date(leap_day, "YYYY年M月D日"), "2024年2月29日");
    }

    #[test]
    fn calendar_starts_on_monday_and_crosses_month_boundaries() {
        let mut picker = DatePicker::new();
        picker.panel_year = 2026;
        picker.panel_month = 8;
        assert_eq!(picker.date_for_cell(0), DateValue::from_ymd(2026, 7, 27));
        assert_eq!(picker.date_for_cell(41), DateValue::from_ymd(2026, 9, 6));
    }

    #[test]
    fn selecting_a_day_emits_changed_and_closes() {
        let mut picker = DatePicker::new();
        picker.set_value(Some(DateValue::from_ymd(2026, 8, 15).unwrap()));
        picker.layout(Vec2::ZERO, Vec2::new(220.0, 40.0));
        assert_eq!(
            picker.update_interaction(EventState {
                pointer: Some(PointerState {
                    position: Vec2::new(10.0, 10.0),
                    pressed: true,
                    released: false
                }),
                ..Default::default()
            }),
            DatePickerEvent::Opened
        );
        let grid = picker.grid_bounds();
        let release = EventState {
            pointer: Some(PointerState {
                position: grid.min
                    + Vec2::new(picker.cell_width() * 6.5, picker.style.cell_height * 2.5),
                pressed: false,
                released: true,
            }),
            ..Default::default()
        };
        picker.update_interaction(EventState {
            pointer: None,
            ..Default::default()
        });
        picker.pointer_down = false;
        let mut down = release.clone();
        down.pointer.as_mut().unwrap().pressed = true;
        down.pointer.as_mut().unwrap().released = false;
        picker.update_interaction(down);
        assert!(matches!(
            picker.update_interaction(release),
            DatePickerEvent::Changed(_)
        ));
        assert!(!picker.is_open());
    }

    #[test]
    fn min_and_max_dates_disable_out_of_range_cells() {
        let mut picker = DatePicker::new();
        picker.set_min_date(DateValue::from_ymd(2026, 8, 10));
        picker.set_max_date(DateValue::from_ymd(2026, 8, 20));
        assert!(!picker.date_is_enabled(DateValue::from_ymd(2026, 8, 9).unwrap()));
        assert!(picker.date_is_enabled(DateValue::from_ymd(2026, 8, 15).unwrap()));
        assert!(!picker.date_is_enabled(DateValue::from_ymd(2026, 8, 21).unwrap()));
    }

    #[test]
    fn popup_stays_inside_available_bounds_near_right_edge() {
        let mut picker = DatePicker::new();
        picker.layout(Vec2::new(760.0, 40.0), Vec2::new(190.0, 36.0));
        picker.set_open(true);
        picker.set_available_bounds(Rect::from_min_max(Vec2::ZERO, Vec2::new(900.0, 600.0)));

        let popup = picker.popup_bounds().unwrap();
        assert!(popup.max.x <= 900.0);
        assert!(popup.min.x < picker.field_bounds.min.x);
    }

    #[test]
    fn scene_dispatches_pointer_to_date_picker() {
        let picker = DatePicker::new();
        let picker_id = picker.id();
        let mut root = Panel::new();
        root.push(picker);
        let mut scene = UiScene::new(root);
        let frame = scene.update(
            Vec2::new(400.0, 400.0),
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(20.0, 20.0),
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(
            frame.actions,
            vec![UiAction::new(picker_id, UiActionKind::Opened)]
        );
    }

    #[test]
    fn managed_date_picker_follows_runtime_theme_and_keeps_popup_out_of_flow_bounds() {
        let mut picker = DatePicker::new();
        picker.layout(Vec2::ZERO, Vec2::new(220.0, 40.0));
        picker.set_open(true);
        let field = picker.bounds();
        assert_eq!(field.height(), picker.style().size.y);

        picker.apply_theme(&Theme::light());
        assert_eq!(picker.style().background, Theme::light().palette.field);
        assert_eq!(picker.invalidation(), crate::WidgetInvalidation::Paint);
    }
}
