//! Ant Design 风格的保留式颜色编辑器；候选颜色仍是宿主持有的草稿。
mod editing;
mod fields;
mod layout;
mod routing;
mod value;
use super::{Select, SelectOption, TextInput};
use fields::ColorField;
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;
pub use value::{ColorPickerValue, ColorStop};

use super::{
    UiAction, UiActionKind, UiActionValue, UiColorSource,
    widget::{
        EventState, SemanticsRole, Widget, WidgetId, WidgetInvalidation, WidgetSemantics,
        WidgetUpdate, estimate_text_size,
    },
};
use crate::{
    frame::Shadow,
    motion::MotionTheme,
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 限制颜色编辑器支持纯色、渐变或两者切换。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorPickerMode {
    #[default]
    Single,
    Gradient,
    Both,
}
/// 选择颜色触发器的尺寸等级。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorPickerSize {
    Small,
    #[default]
    Middle,
    Large,
}
/// 选择以点击或悬停打开颜色弹层。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorPickerTrigger {
    #[default]
    Click,
    Hover,
}
/// 指定颜色弹层相对触发器的首选对齐位置。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorPickerPlacement {
    #[default]
    BottomLeft,
    BottomRight,
    TopLeft,
    TopRight,
}
/// 保存具名预设色组及其初始展开状态。
#[derive(Clone, Debug, PartialEq)]
pub struct ColorPresetGroup {
    pub label: String,
    pub colors: Vec<Color32>,
    pub default_open: bool,
}
impl ColorPresetGroup {
    /// 创建具名预设色组，默认展开。
    pub fn new(label: impl Into<String>, colors: Vec<Color32>) -> Self {
        Self {
            label: label.into(),
            colors,
            default_open: true,
        }
    }
}
/// 选择颜色字段使用 HEX、RGB 或 HSB 表示。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ColorFormat {
    #[default]
    Hex,
    Rgb,
    Hsb,
}

impl ColorFormat {
    #[cfg(test)]
    fn next(self) -> Self {
        match self {
            Self::Hex => Self::Rgb,
            Self::Rgb => Self::Hsb,
            Self::Hsb => Self::Hex,
        }
    }
}

/// 标识本次交互命中的颜色编辑区域、渐变色标或预设色组。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorPickerPart {
    Palette,
    Hue,
    Alpha,
    Format,
    Preset(usize),
    Clear,
    Mode,
    Gradient,
    Stop(usize),
    RemoveStop,
    PresetGroup(usize),
}

/// 报告颜色候选、编辑段结束、取消及弹层状态，作品确认仍由宿主负责。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ColorPickerEvent {
    #[default]
    None,
    Opened,
    Closed,
    Changed {
        color: Color32,
        part: ColorPickerPart,
    },
    Completed(Color32),
    Cleared,
    Cancelled,
}

/// 保留色板交互和字段草稿，组合标准输入控件并向宿主报告颜色候选。
#[derive(Clone, Debug)]
pub struct ColorPicker {
    id: WidgetId,
    field_label: Option<crate::semantics::FieldLabel>,
    picker_value: Option<ColorPickerValue>,
    baseline: Option<ColorPickerValue>,
    baseline_hsva: [f32; 4],
    mode: ColorPickerMode,
    size: ColorPickerSize,
    trigger: ColorPickerTrigger,
    placement: ColorPickerPlacement,
    arrow: bool,
    disabled_format: bool,
    groups: Vec<ColorPresetGroup>,
    group_open: Vec<bool>,
    group_bounds: Vec<Rect>,
    active_stop: usize,
    mode_bounds: Rect,
    gradient_bounds: Rect,
    remove_stop_bounds: Rect,
    preview_bounds: Rect,
    fields: Vec<ColorField>,
    hex_field: ColorField,
    format_select: Select,
    editing_field: Option<usize>,
    active_part: ColorPickerPart,
    hover_delay: f32,
    baseline_stop: usize,
    cached_single: Option<Color32>,
    cached_gradient: Option<ColorPickerValue>,
    trigger_bounds: Rect,
    trigger_clear_bounds: Rect,
    popup_bounds: Rect,
    palette_bounds: Rect,
    hue_bounds: Rect,
    alpha_bounds: Option<Rect>,
    format_bounds: Rect,
    alpha_label_bounds: Option<Rect>,
    clear_bounds: Rect,
    preset_bounds: Vec<Rect>,
    available_bounds: Option<Rect>,
    style: ColorPickerStyle,
    value: Option<Color32>,
    hue: f32,
    saturation: f32,
    brightness: f32,
    alpha: f32,
    presets: Vec<Color32>,
    format: ColorFormat,
    show_alpha: bool,
    show_text: bool,
    allow_clear: bool,
    enabled: bool,
    open: bool,
    inline_palette: bool,
    dragging: Option<ColorPickerPart>,
    hovered: Option<ColorPickerPart>,
    trigger_hovered: bool,
    pointer_down: bool,
    focused: bool,
    focus_visible: bool,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Default for ColorPicker {
    fn default() -> Self {
        Self::new()
    }
}

impl ColorPicker {
    /// 按默认主题创建纯色编辑器，弹层初始关闭。
    pub fn new() -> Self {
        Self::themed(ColorPickerStyle::default(), true)
    }

    /// 以显式触发器和色板样式创建编辑器，不自动跟随主题。
    pub fn with_style(style: ColorPickerStyle) -> Self {
        Self::themed(style, false)
    }

    fn themed(style: ColorPickerStyle, theme_managed: bool) -> Self {
        let initial = Color32::from_rgb(0x16, 0x77, 0xff);
        let (hue, saturation, brightness, alpha) = color32_to_hsva(initial);
        let zero = Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
        let mut picker = Self {
            id: Uuid::new_v4(),
            field_label: None,
            picker_value: Some(ColorPickerValue::Single(initial)),
            baseline: None,
            baseline_hsva: [hue, saturation, brightness, alpha],
            mode: ColorPickerMode::Single,
            size: ColorPickerSize::Middle,
            trigger: ColorPickerTrigger::Click,
            placement: ColorPickerPlacement::BottomLeft,
            arrow: true,
            disabled_format: false,
            groups: Vec::new(),
            group_open: Vec::new(),
            group_bounds: Vec::new(),
            active_stop: 0,
            mode_bounds: zero,
            gradient_bounds: zero,
            remove_stop_bounds: zero,
            preview_bounds: zero,
            fields: (0..6).map(ColorField::number).collect(),
            hex_field: ColorField::text_input(),
            format_select: {
                let mut select = Select::from_options(vec![
                    SelectOption::new("hex", "HEX"),
                    SelectOption::new("rgb", "RGB"),
                    SelectOption::new("hsb", "HSB"),
                ]);
                select.set_selected(Some(0));
                let style = select.style_mut();
                style.padding = Vec2::new(3., 2.);
                style.font_size = 12.;
                style.action_width = 12.;
                style.border_width = 0.;
                style.popup_width = 72.;
                style.option_height = 26.;
                select
            },
            editing_field: None,
            active_part: ColorPickerPart::Palette,
            hover_delay: 0.,
            baseline_stop: 0,
            cached_single: Some(initial),
            cached_gradient: None,

            trigger_bounds: zero,
            trigger_clear_bounds: zero,
            popup_bounds: zero,
            palette_bounds: zero,
            hue_bounds: zero,
            alpha_bounds: None,
            format_bounds: zero,
            alpha_label_bounds: None,
            clear_bounds: zero,
            preset_bounds: Vec::new(),
            available_bounds: None,
            style,
            value: Some(initial),
            hue,
            saturation,
            brightness,
            alpha,
            presets: Vec::new(),
            format: ColorFormat::Hex,
            show_alpha: true,
            show_text: true,
            allow_clear: false,
            enabled: true,
            open: false,
            inline_palette: false,
            dragging: None,
            hovered: None,
            trigger_hovered: false,
            pointer_down: false,
            focused: false,
            focus_visible: false,
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        };
        picker.sync_fields(None);
        picker
    }

    pub fn value(&self) -> Option<Color32> {
        self.value
    }

    /// 保留原有便捷读取；清空状态返回透明色。
    pub fn color(&self) -> Color32 {
        self.value.unwrap_or_else(Color32::transparent)
    }

    /// 静默接收兼容颜色值；相同回显保留高精度草稿，渐变状态下仅更新活动色标颜色。
    pub fn set_value(&mut self, value: Option<Color32>) {
        // 绑定回显不能量化或清除高精度 HSVA 草稿，
        // 也不能用旧接口的活动色标颜色替换渐变。
        if self.value == value {
            return;
        }
        if self.is_gradient()
            && let Some(color) = value
        {
            let (h, s, b, a) = color32_to_hsva(color);
            self.hue = h;
            self.saturation = s;
            self.brightness = b;
            self.alpha = if self.show_alpha { a } else { 1. };
            self.sync_value_from_hsva();
            return;
        }
        self.set_picker_value(value.map(ColorPickerValue::Single));
    }

    /// 通过兼容值入口静默设置非空颜色。
    pub fn set_color(&mut self, color: Color32) {
        self.set_value(Some(color));
    }

    pub fn presets(&self) -> &[Color32] {
        &self.presets
    }

    /// 截断至最多 128 个预设并清除分组预设，重新计算弹层与预设布局。
    pub fn set_presets(&mut self, mut presets: Vec<Color32>) {
        presets.truncate(128);
        let had_groups = !self.groups.is_empty();
        self.groups.clear();
        self.group_open.clear();
        self.group_bounds.clear();
        if self.presets != presets || had_groups {
            self.presets = presets;
            self.preset_bounds.resize(
                self.presets.len(),
                Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            );
            self.update_popup_bounds();
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn selected_preset(&self) -> Option<usize> {
        let color = self.value?;
        self.presets.iter().position(|preset| *preset == color)
    }

    /// 返回当前格式配置。
    pub fn format(&self) -> ColorFormat {
        self.format
    }

    /// 静默切换字段表示格式并同步子输入框，不改变颜色值。
    pub fn set_format(&mut self, format: ColorFormat) {
        if self.format != format {
            self.hex_field.retire_text_edit_session(true);
            for field in &mut self.fields {
                field.retire_text_edit_session(true);
            }
            self.editing_field = None;
            self.format = format;
            self.format_select.set_selected(Some(match format {
                ColorFormat::Hex => 0,
                ColorFormat::Rgb => 1,
                ColorFormat::Hsb => 2,
            }));
            self.sync_fields(None);
            self.update_popup_bounds();
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    /// 切换 Alpha 编辑能力；关闭时将当前与缓存颜色归一为不透明，并同步字段及布局。
    pub fn set_show_alpha(&mut self, show_alpha: bool) {
        if self.show_alpha != show_alpha {
            self.show_alpha = show_alpha;
            if !show_alpha {
                let value = self
                    .normalize_picker_value(self.picker_value.clone())
                    .expect("existing valid color");
                self.picker_value = value;
                if let Some(ColorPickerValue::Gradient { stops, .. }) = &mut self.cached_gradient {
                    for stop in stops {
                        let [r, g, b, _] = stop.color.to_rgba();
                        stop.color = Color32::from_rgb(r, g, b);
                    }
                }
                self.cached_single = self.cached_single.map(|c| {
                    let [r, g, b, _] = c.to_rgba();
                    Color32::from_rgb(r, g, b)
                });
                self.load_active_color();
                self.alpha = 1.;
            }
            self.sync_fields(None);
            self.update_popup_bounds();
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn show_alpha(&self) -> bool {
        self.show_alpha
    }

    /// 设置触发器是否显示颜色文本，仅在变化时请求绘制。
    pub fn set_show_text(&mut self, show_text: bool) {
        if self.show_text != show_text {
            self.show_text = show_text;
            self.dirty = true;
        }
    }

    pub fn show_text(&self) -> bool {
        self.show_text
    }

    /// 设置清空入口可见性，变化时更新弹层边界并请求绘制。
    pub fn set_allow_clear(&mut self, allow_clear: bool) {
        if self.allow_clear != allow_clear {
            self.allow_clear = allow_clear;
            self.update_popup_bounds();
            self.dirty = true;
        }
    }

    pub fn allow_clear(&self) -> bool {
        self.allow_clear
    }

    /// 同步所有标准字段与格式选择器的可用性，禁用时关闭弹层。
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            for field in &mut self.fields {
                field.set_enabled(enabled);
            }
            self.hex_field.set_enabled(enabled);
            self.format_select.set_enabled(enabled);
            if !enabled {
                self.set_open(false);
            }
            self.dirty = true;
        }
    }

    /// 返回控件当前可用状态。
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn is_popup_visible(&self) -> bool {
        !self.inline_palette && self.open
    }

    /// 在控件自身布局内显示色板，替代弹层显示。
    /// Changed/Completed 仍是候选事件，作品确认由宿主负责。
    pub fn set_inline_palette(&mut self, inline: bool) {
        if self.inline_palette != inline {
            self.inline_palette = inline;
            self.open = false;
            self.dragging = None;
            self.hovered = None;
            self.pointer_down = false;
            self.update_popup_bounds();
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn inline_palette(&self) -> bool {
        self.inline_palette
    }

    fn palette_visible(&self) -> bool {
        self.inline_palette || self.open
    }

    /// 静默切换弹层；仅可用且非内联模式可打开，变化时退役字段租约并清理拖动和悬停。
    pub fn set_open(&mut self, open: bool) {
        let open = open && self.enabled && !self.inline_palette;
        if self.open != open {
            self.open = open;
            self.pointer_down = false;
            self.hover_delay = 0.;
            for field in &mut self.fields {
                field.retire_text_edit_session(true);
            }
            self.hex_field.retire_text_edit_session(true);
            self.format_select.set_open(false);
            self.editing_field = None;
            self.sync_fields(None);
            self.layout_dirty = true;
            self.dragging = None;
            self.hovered = None;
            self.update_popup_bounds();
            self.dirty = true;
        }
    }

    pub fn popup_bounds(&self) -> Option<Rect> {
        self.is_popup_visible().then_some(self.popup_bounds)
    }

    /// 更新弹层可用区域，变化时重新计算浮层位置。
    pub fn set_available_bounds(&mut self, bounds: Rect) {
        if self.available_bounds != Some(bounds) {
            self.available_bounds = Some(bounds);
            self.update_popup_bounds();
        }
    }

    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &ColorPickerStyle {
        &self.style
    }

    /// 取得完整可变样式并退出主题与声明式样式管理；访问即请求布局与绘制，即使调用方不改值。
    pub fn style_mut(&mut self) -> &mut ColorPickerStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn popup_height(&self) -> f32 {
        self.popup_height_for_width(self.style.popup_width)
    }

    fn popup_height_for_width(&self, width: f32) -> f32 {
        let mut height = self.style.popup_padding.y * 2.
            + self.style.palette_height
            + self.style.section_gap * 2.
            + self
                .value_layout((width - self.style.popup_padding.x * 2.).max(0.))
                .height;
        height += if self.show_alpha {
            self.style.bar_height * 2. + self.style.bar_gap
        } else {
            self.style.bar_height
        };
        if self.mode == ColorPickerMode::Both || self.allow_clear {
            height += 28. + self.style.section_gap;
        }
        if self.is_gradient() {
            height += 24. + self.style.section_gap + 28. + self.style.section_gap;
        }
        if self.groups.is_empty() {
            if !self.presets.is_empty() {
                let rows = self
                    .presets
                    .len()
                    .div_ceil(self.style.preset_columns.max(1));
                height += self.style.section_gap
                    + rows as f32 * (self.style.preset_size + self.style.preset_gap)
                    - self.style.preset_gap;
            }
        } else {
            for (g, open) in self.groups.iter().zip(&self.group_open) {
                height += 28.;
                if *open && !g.colors.is_empty() {
                    let rows = g.colors.len().div_ceil(self.style.preset_columns.max(1));
                    height += rows as f32 * (self.style.preset_size + self.style.preset_gap);
                }
            }
        }
        height
    }

    fn update_popup_bounds(&mut self) {
        if self.inline_palette {
            self.popup_bounds = self.trigger_bounds;
            self.update_sub_bounds();
            return;
        }
        if !self.open {
            self.popup_bounds =
                Rect::from_min_max(self.trigger_bounds.max, self.trigger_bounds.max);
            return;
        }
        let width = self
            .available_bounds
            .map_or(self.style.popup_width, |viewport| {
                self.style.popup_width.min(viewport.width().max(0.))
            });
        let size = Vec2::new(width, self.popup_height_for_width(width));
        let right = matches!(
            self.placement,
            ColorPickerPlacement::BottomRight | ColorPickerPlacement::TopRight
        );
        let top = matches!(
            self.placement,
            ColorPickerPlacement::TopLeft | ColorPickerPlacement::TopRight
        );
        let mut min = Vec2::new(
            if right {
                self.trigger_bounds.max.x - size.x
            } else {
                self.trigger_bounds.min.x
            },
            if top {
                self.trigger_bounds.min.y - self.style.popup_gap - size.y
            } else {
                self.trigger_bounds.max.y + self.style.popup_gap
            },
        );
        if let Some(viewport) = self.available_bounds {
            if min.y + size.y > viewport.max.y
                && self.trigger_bounds.min.y - self.style.popup_gap - size.y >= viewport.min.y
            {
                min.y = self.trigger_bounds.min.y - self.style.popup_gap - size.y;
            }
            if min.y < viewport.min.y {
                min.y = self.trigger_bounds.max.y + self.style.popup_gap;
            }
            min.y = min.y.clamp(
                viewport.min.y,
                (viewport.max.y - size.y).max(viewport.min.y),
            );
            min.x = min.x.clamp(
                viewport.min.x,
                (viewport.max.x - size.x).max(viewport.min.x),
            );
        }
        self.popup_bounds = Rect::from_min_max(min, min + size);
        self.update_sub_bounds();
    }

    fn update_sub_bounds(&mut self) {
        if !self.palette_visible() {
            return;
        }
        let panel_bounds = if self.inline_palette {
            let width = self.popup_bounds.width();
            Rect::from_min_max(
                self.popup_bounds.min,
                self.popup_bounds.min + Vec2::new(width, self.popup_height_for_width(width)),
            )
        } else {
            self.popup_bounds
        };
        let content_min = panel_bounds.min + self.style.popup_padding;
        let max_x = panel_bounds.max.x - self.style.popup_padding.x;
        let mut y = content_min.y;
        let rect = |x: f32, y: f32, w: f32, h: f32| {
            Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + w, y + h))
        };
        let width = (max_x - content_min.x).max(0.);
        self.mode_bounds = rect(
            content_min.x,
            y,
            if self.mode == ColorPickerMode::Both {
                156.
            } else {
                0.
            },
            28.,
        );
        self.clear_bounds = rect(max_x - 28., y, 28., 28.);
        if self.mode == ColorPickerMode::Both || self.allow_clear {
            y += 28. + self.style.section_gap;
        }
        self.gradient_bounds = rect(content_min.x, y, width, 16.);
        if self.is_gradient() {
            y += 24. + self.style.section_gap;
            let half = (width - 8.) / 2.;
            self.fields[4].arrange_in_slot(rect(content_min.x, y, half, 28.));
            self.fields[5].arrange_in_slot(rect(content_min.x + half + 8., y, half - 24., 28.));
            self.remove_stop_bounds = rect(max_x - 24., y, 24., 28.);
            y += 28. + self.style.section_gap;
        }
        self.palette_bounds = rect(content_min.x, y, width, self.style.palette_height);
        y += self.style.palette_height + self.style.section_gap;
        let preview = if self.show_alpha {
            28.
        } else {
            self.style.bar_height
        };
        let track_width = (width - 40.).max(0.);
        self.hue_bounds = rect(content_min.x, y, track_width, self.style.bar_height);
        self.alpha_bounds = self.show_alpha.then(|| {
            rect(
                content_min.x,
                y + self.style.bar_height + self.style.bar_gap,
                track_width,
                self.style.bar_height,
            )
        });
        self.preview_bounds = rect(max_x - 28., y, 28., preview);
        y += if self.show_alpha {
            self.style.bar_height * 2. + self.style.bar_gap
        } else {
            self.style.bar_height
        };
        y += self.style.section_gap;
        let values = self.value_layout(width);
        let translate = |bounds: Rect| {
            Rect::from_min_max(
                bounds.min + Vec2::new(content_min.x, y),
                bounds.max + Vec2::new(content_min.x, y),
            )
        };
        self.format_bounds = translate(values.format);
        self.format_select.arrange_in_slot(self.format_bounds);
        self.alpha_label_bounds = values.alpha_label.map(translate);
        for (index, bounds) in values.fields {
            self.field_mut(index).arrange_in_slot(translate(bounds));
        }
        y += values.height + self.style.section_gap;
        let columns = self.style.preset_columns.max(1);
        let cell = self.style.preset_size + self.style.preset_gap;
        if self.groups.is_empty() {
            for (i, bounds) in self.preset_bounds.iter_mut().enumerate() {
                *bounds = rect(
                    content_min.x + (i % columns) as f32 * cell,
                    y + (i / columns) as f32 * cell,
                    self.style.preset_size,
                    self.style.preset_size,
                );
            }
        } else {
            let mut offset = 0;
            for (i, g) in self.groups.iter().enumerate() {
                self.group_bounds[i] = rect(content_min.x, y, width, 28.);
                y += 28.;
                for j in 0..g.colors.len() {
                    self.preset_bounds[offset + j] = if self.group_open[i] {
                        rect(
                            content_min.x + (j % columns) as f32 * cell,
                            y + (j / columns) as f32 * cell,
                            self.style.preset_size,
                            self.style.preset_size,
                        )
                    } else {
                        rect(-10000., -10000., 0., 0.)
                    };
                }
                if self.group_open[i] {
                    y += g.colors.len().div_ceil(columns) as f32 * cell;
                }
                offset += g.colors.len();
            }
        }
        if self.inline_palette {
            let scale = Vec2::new(
                (self.popup_bounds.width() / panel_bounds.width().max(1.)).min(1.),
                (self.popup_bounds.height() / panel_bounds.height().max(1.)).min(1.),
            );
            let transform = |bounds: &mut Rect| {
                let min = bounds.min - panel_bounds.min;
                let max = bounds.max - panel_bounds.min;
                *bounds = Rect::from_min_max(
                    panel_bounds.min + Vec2::new(min.x * scale.x, min.y * scale.y),
                    panel_bounds.min + Vec2::new(max.x * scale.x, max.y * scale.y),
                );
            };
            for bounds in [
                &mut self.palette_bounds,
                &mut self.hue_bounds,
                &mut self.format_bounds,
                &mut self.clear_bounds,
                &mut self.preview_bounds,
                &mut self.gradient_bounds,
                &mut self.mode_bounds,
                &mut self.remove_stop_bounds,
            ] {
                transform(bounds);
            }
            if let Some(bounds) = &mut self.alpha_bounds {
                transform(bounds);
            }
            if let Some(bounds) = &mut self.alpha_label_bounds {
                transform(bounds);
            }
            for bounds in &mut self.preset_bounds {
                if bounds.width() > 0. {
                    transform(bounds);
                }
            }
            for bounds in &mut self.group_bounds {
                transform(bounds);
            }
            self.format_select.arrange_in_slot(self.format_bounds);
            for index in self.active_field_indices() {
                let mut bounds = self.field(index).bounds();
                transform(&mut bounds);
                self.field_mut(index).arrange_in_slot(bounds);
            }
        }
    }

    fn hit_part(&self, position: Vec2) -> Option<ColorPickerPart> {
        if !self.palette_visible() {
            return None;
        }
        if self.mode == ColorPickerMode::Both && rect_contains(self.mode_bounds, position) {
            return Some(ColorPickerPart::Mode);
        }
        if self.is_gradient() {
            if rect_contains(self.remove_stop_bounds, position) {
                return Some(ColorPickerPart::RemoveStop);
            }
            if rect_contains(
                Rect::from_min_max(
                    self.gradient_bounds.min - Vec2::new(0., 5.),
                    self.gradient_bounds.max + Vec2::new(0., 8.),
                ),
                position,
            ) {
                if let Some(ColorPickerValue::Gradient { stops, .. }) = &self.picker_value {
                    if let Some((i, _)) = stops
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| {
                            ((self.gradient_bounds.min.x
                                + s.position * self.gradient_bounds.width())
                                - position.x)
                                .abs()
                                <= 8.
                        })
                        .min_by(|(_, a), (_, b)| {
                            ((self.gradient_bounds.min.x
                                + a.position * self.gradient_bounds.width())
                                - position.x)
                                .abs()
                                .total_cmp(
                                    &((self.gradient_bounds.min.x
                                        + b.position * self.gradient_bounds.width())
                                        - position.x)
                                        .abs(),
                                )
                        })
                    {
                        return Some(ColorPickerPart::Stop(i));
                    }
                }
                return Some(ColorPickerPart::Gradient);
            }
        }
        for (i, bounds) in self.group_bounds.iter().enumerate() {
            if rect_contains(*bounds, position) {
                return Some(ColorPickerPart::PresetGroup(i));
            }
        }
        if rect_contains(self.palette_bounds, position) {
            return Some(ColorPickerPart::Palette);
        }
        if rect_contains(self.hue_bounds, position) {
            return Some(ColorPickerPart::Hue);
        }
        if self
            .alpha_bounds
            .is_some_and(|bounds| rect_contains(bounds, position))
        {
            return Some(ColorPickerPart::Alpha);
        }
        if !self.disabled_format && rect_contains(self.format_bounds, position) {
            return Some(ColorPickerPart::Format);
        }
        if self.allow_clear && rect_contains(self.clear_bounds, position) {
            return Some(ColorPickerPart::Clear);
        }
        self.preset_bounds
            .iter()
            .enumerate()
            .find_map(|(index, bounds)| {
                rect_contains(*bounds, position).then_some(ColorPickerPart::Preset(index))
            })
    }

    fn sync_value_from_hsva(&mut self) -> Color32 {
        let color = hsva_to_color32(
            self.hue,
            self.saturation,
            self.brightness,
            if self.show_alpha { self.alpha } else { 1.0 },
        );
        let changed = self.value != Some(color);
        self.value = Some(color);
        self.store_active_color();
        if changed {
            self.dirty = true;
        }
        self.sync_fields(self.editing_field);
        color
    }

    fn apply_pointer(&mut self, part: ColorPickerPart, position: Vec2) -> Option<Color32> {
        match part {
            ColorPickerPart::Palette => {
                self.saturation = normalized_x(self.palette_bounds, position.x);
                self.brightness = 1.0 - normalized_y(self.palette_bounds, position.y);
            }
            ColorPickerPart::Hue => {
                self.hue = normalized_x(self.hue_bounds, position.x);
            }
            ColorPickerPart::Alpha => {
                let bounds = self.alpha_bounds?;
                self.alpha = normalized_x(bounds, position.x);
            }
            ColorPickerPart::Stop(_) => {
                self.move_stop(normalized_x(self.gradient_bounds, position.x));
                return Some(self.color());
            }
            _ => return None,
        }
        Some(self.sync_value_from_hsva())
    }

    /// 推进触发器、色板和预设的输入状态，返回候选颜色及编辑段事件。
    pub fn update_interaction(&mut self, interaction: EventState) -> ColorPickerEvent {
        if self.focused != interaction.focus || self.focus_visible != interaction.focus_visible {
            self.focused = interaction.focus;
            self.focus_visible = interaction.focus_visible;
            self.dirty = true;
        }
        if !self.enabled {
            self.pointer_down = interaction.pointer.is_some_and(|pointer| pointer.pressed);
            return ColorPickerEvent::None;
        }
        if interaction.activate && self.focused && !self.inline_palette {
            let open = !self.open;
            self.set_open(open);
            return if open {
                ColorPickerEvent::Opened
            } else {
                ColorPickerEvent::Closed
            };
        }
        let Some(pointer) = interaction.pointer else {
            return ColorPickerEvent::None;
        };
        let just_pressed = pointer.pressed && !self.pointer_down;
        let just_released = pointer.released;
        self.pointer_down = pointer.pressed;
        let in_trigger =
            !self.inline_palette && rect_contains(self.trigger_bounds, pointer.position);
        let in_popup = self.palette_visible() && rect_contains(self.popup_bounds, pointer.position);
        let part = self.hit_part(pointer.position);
        if self.hovered != part {
            self.hovered = part;
            self.dirty = true;
        }

        if just_pressed {
            if self.allow_clear
                && !self.inline_palette
                && self.value.is_some()
                && rect_contains(self.trigger_clear_bounds, pointer.position)
            {
                self.begin_edit();
                self.value = None;
                self.picker_value = None;
                self.dirty = true;
                return ColorPickerEvent::Cleared;
            }
            if in_trigger {
                let open = !self.open;
                self.set_open(open);
                return if open {
                    ColorPickerEvent::Opened
                } else {
                    ColorPickerEvent::Closed
                };
            }
            if self.palette_visible() {
                match part {
                    Some(
                        ColorPickerPart::Palette | ColorPickerPart::Hue | ColorPickerPart::Alpha,
                    ) => {
                        let part = part.expect("matched interactive color part");
                        self.begin_edit();
                        self.active_part = part;
                        self.dragging = Some(part);
                        if let Some(color) = self.apply_pointer(part, pointer.position) {
                            return ColorPickerEvent::Changed { color, part };
                        }
                    }
                    Some(ColorPickerPart::Mode) => {
                        self.begin_edit();
                        self.select_gradient(
                            pointer.position.x
                                > self.mode_bounds.min.x + self.mode_bounds.width() * 0.5,
                        );
                        return ColorPickerEvent::Changed {
                            color: self.color(),
                            part: ColorPickerPart::Mode,
                        };
                    }
                    Some(ColorPickerPart::Gradient) => {
                        self.begin_edit();
                        if self.add_stop(normalized_x(self.gradient_bounds, pointer.position.x)) {
                            let part = ColorPickerPart::Stop(self.active_stop);
                            self.dragging = Some(part);
                            self.active_part = part;
                            return ColorPickerEvent::Changed {
                                color: self.color(),
                                part,
                            };
                        }
                    }
                    Some(ColorPickerPart::Stop(index)) => {
                        self.begin_edit();
                        self.set_active_stop(index);
                        let part = ColorPickerPart::Stop(index);
                        self.dragging = Some(part);
                        self.active_part = part;
                        return ColorPickerEvent::Changed {
                            color: self.color(),
                            part,
                        };
                    }
                    Some(ColorPickerPart::RemoveStop) => {
                        self.begin_edit();
                        if self.remove_active_stop() {
                            return ColorPickerEvent::Changed {
                                color: self.color(),
                                part: ColorPickerPart::RemoveStop,
                            };
                        }
                    }
                    Some(ColorPickerPart::PresetGroup(index)) => {
                        self.group_open[index] = !self.group_open[index];
                        self.update_popup_bounds();
                        self.layout_dirty |= self.inline_palette;
                        self.dirty = true;
                    }
                    Some(ColorPickerPart::Format) => {}
                    Some(ColorPickerPart::Preset(index)) => {
                        if let Some(color) = self.presets.get(index).copied() {
                            self.begin_edit();
                            let (h, s, v, a) = color32_to_hsva(color);
                            self.hue = h;
                            self.saturation = s;
                            self.brightness = v;
                            self.alpha = if self.show_alpha { a } else { 1. };
                            self.sync_value_from_hsva();
                            return ColorPickerEvent::Changed {
                                color,
                                part: ColorPickerPart::Preset(index),
                            };
                        }
                    }
                    Some(ColorPickerPart::Clear) => {
                        self.begin_edit();
                        self.value = None;
                        self.picker_value = None;
                        self.dirty = true;
                        return ColorPickerEvent::Cleared;
                    }
                    None if !in_popup && !self.inline_palette => {
                        self.set_open(false);
                        return ColorPickerEvent::Closed;
                    }
                    _ => {}
                }
            }
        }
        let before_drag = self.picker_value.clone();
        if pointer.pressed
            && let Some(part) = self.dragging
            && let Some(color) = self.apply_pointer(part, pointer.position)
        {
            if before_drag != self.picker_value {
                return ColorPickerEvent::Changed { color, part };
            }
        }
        if just_released && self.dragging.take().is_some() {
            self.dirty = true;
            return ColorPickerEvent::Completed(self.color());
        }
        ColorPickerEvent::None
    }

    fn formatted_value(&self) -> String {
        if let Some(ColorPickerValue::Gradient { stops, .. }) = &self.picker_value {
            return format!("渐变 · {} 色标", stops.len());
        }
        let Some(color) = self.value else {
            return "未选择".to_string();
        };
        match self.format {
            ColorFormat::Hex => color_to_hex(color, self.show_alpha),
            ColorFormat::Rgb => {
                let [r, g, b, a] = color.to_rgba();
                if self.show_alpha && a < 255 {
                    format!("rgba({r}, {g}, {b}, {:.2})", a as f32 / 255.0)
                } else {
                    format!("rgb({r}, {g}, {b})")
                }
            }
            ColorFormat::Hsb => format!(
                "hsb({:.0}, {:.0}%, {:.0}%)",
                self.hue * 360.0,
                self.saturation * 100.0,
                self.brightness * 100.0
            ),
        }
    }

    fn trigger_label(&self, width: f32) -> String {
        let text = self.formatted_value();
        if estimate_text_size(&text, self.style.font_size).x <= width {
            return text;
        }
        if estimate_text_size("…", self.style.font_size).x > width {
            return String::new();
        }
        let boundaries: Vec<_> = text
            .char_indices()
            .map(|(index, _)| index)
            .chain([text.len()])
            .collect();
        let (mut low, mut high) = (0, boundaries.len() - 1);
        while low < high {
            let middle = (low + high).div_ceil(2);
            let candidate = format!("{}…", &text[..boundaries[middle]]);
            if estimate_text_size(&candidate, self.style.font_size).x <= width {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        format!("{}…", &text[..boundaries[low]])
    }
}

impl Widget for ColorPicker {
    fn set_field_label(&mut self, label: crate::semantics::FieldLabel) -> bool {
        self.field_label = Some(label);
        true
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut crate::EventContext<'_>, event: &crate::UiEvent) {
        self.route_event(ctx, event);
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if self.palette_visible() {
            if !self.disabled_format {
                visitor(&self.format_select);
            }
            for i in self.active_field_indices() {
                visitor(self.field(i));
            }
        }
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if self.palette_visible() {
            if !self.disabled_format {
                visitor(&mut self.format_select);
            }
            for i in self.active_field_indices() {
                visitor(self.field_mut(i));
            }
        }
    }
    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.format_select);
        visitor(&self.hex_field);
        for child in &self.fields {
            visitor(child);
        }
    }
    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.format_select);
        visitor(&mut self.hex_field);
        for child in &mut self.fields {
            visitor(child);
        }
    }
    fn retire_text_edit_session(&mut self, suppress_blur_once: bool) {
        self.hex_field.retire_text_edit_session(suppress_blur_once);
        for field in &mut self.fields {
            field.retire_text_edit_session(suppress_blur_once);
        }
    }
    fn descendant_clipboard_edited(&mut self, source: WidgetId) -> WidgetUpdate {
        self.child_edited(source)
    }
    fn descendant_semantics_edited(&mut self, source: WidgetId) -> WidgetUpdate {
        if source == self.format_select.id() {
            self.sync_format_selection()
        } else {
            self.child_edited(source)
        }
    }
    fn widget_state(&self) -> crate::WidgetState {
        let mut bounds = self.trigger_bounds;
        if self.is_popup_visible() {
            bounds = Rect::from_min_max(
                Vec2::new(
                    bounds.min.x.min(self.popup_bounds.min.x),
                    bounds.min.y.min(self.popup_bounds.min.y),
                ),
                Vec2::new(
                    bounds.max.x.max(self.popup_bounds.max.x),
                    bounds.max.y.max(self.popup_bounds.max.y),
                ),
            );
        }
        crate::WidgetState {
            id: self.id,
            bounds,
            visibility: self.visibility(),
            layout_participation: self.layout_participation(),
            enabled: self.enabled,
            hit_test_visible: true,
            invalidation: self.invalidation(),
            focus_policy: self.focus_policy(),
            activation_focus_policy: self.activation_focus_policy(),
            tab_index: 0,
            semantics: self.semantics(),
        }
    }
    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if target != self.id || !self.enabled || self.dragging.is_some() {
            return None;
        }
        match action {
            crate::SemanticsAction::SetValue(text) => {
                let before = self.css_value();
                let old = self.picker_value.clone();
                self.set_css_value(text).ok()?;
                let mut update = WidgetUpdate::default();
                if before != self.css_value() {
                    self.baseline = old;
                    update.actions.push(
                        UiAction::new(self.id, UiActionKind::EditStarted)
                            .with_value(self.baseline_action()),
                    );
                    update.actions.push(
                        UiAction::new(self.id, UiActionKind::ValueChanged)
                            .with_value(self.action_value(None)),
                    );
                    update.actions.extend(self.complete_update().actions);
                }
                Some(update)
            }
            _ => None,
        }
    }
    fn apply_event_state(
        &mut self,
        interaction: EventState,
        _delta_seconds: f32,
        _motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let previous_drag = self.dragging;
        let before = self.picker_value.clone();
        let event = ColorPicker::update_interaction(self, interaction);
        let started = previous_drag.is_none() && self.dragging.is_some();
        let completed = matches!(event, ColorPickerEvent::Completed(_));
        let changed = before != self.picker_value;
        let immediate = self.dragging.is_none() && previous_drag.is_none() && changed;
        let mut update = WidgetUpdate::default();
        if started || immediate {
            update.actions.push(
                UiAction::new(self.id, UiActionKind::EditStarted)
                    .with_value(self.baseline_action()),
            );
        }
        match event {
            ColorPickerEvent::Opened => update
                .actions
                .push(UiAction::new(self.id, UiActionKind::Opened)),
            ColorPickerEvent::Closed => update
                .actions
                .push(UiAction::new(self.id, UiActionKind::Closed)),
            ColorPickerEvent::Cleared => update.actions.push(
                UiAction::new(self.id, UiActionKind::Cleared)
                    .with_value(self.action_value(Some(UiColorSource::Clear))),
            ),
            ColorPickerEvent::Changed { part, .. } if changed => update.actions.push(
                UiAction::new(self.id, UiActionKind::ValueChanged)
                    .with_value(self.action_value(Some(color_action_source(part)))),
            ),
            ColorPickerEvent::Cancelled => update.actions.push(
                UiAction::new(self.id, UiActionKind::EditCancelled)
                    .with_value(self.action_value(None)),
            ),
            _ => {}
        }
        if completed || immediate {
            update.actions.extend(self.complete_update().actions);
        }
        update
    }

    fn needs_frame(&self) -> bool {
        self.hover_delay > 0.
    }
    fn update_frame(&mut self, dt: f32, _motion: MotionTheme) -> WidgetUpdate {
        if self.hover_delay <= 0. {
            return WidgetUpdate::default();
        }
        if self.dragging.is_some() || self.editing_field.is_some() {
            self.hover_delay = 0.;
            return WidgetUpdate::default();
        }
        self.hover_delay = (self.hover_delay - dt.max(0.)).max(0.);
        if self.hover_delay == 0. && self.open {
            self.set_open(false);
            return WidgetUpdate::default()
                .with_action(UiAction::new(self.id, UiActionKind::Closed));
        }
        WidgetUpdate::default()
    }

    fn is_focusable(&self) -> bool {
        self.enabled
    }

    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::ComboBox,
            label: self.field_label.as_ref().and_then(|label| {
                label
                    .name(&mut crate::SemanticsBudget::unlimited())
                    .expect("unlimited built-in semantics")
            }),
            actions: if self.enabled {
                vec![
                    crate::SemanticsActionKind::Activate,
                    crate::SemanticsActionKind::SetValue,
                ]
            } else {
                vec![]
            },
            value: self.picker_value.as_ref().map(ColorPickerValue::to_css),
            expanded: (!self.inline_palette).then_some(self.open),
            ..WidgetSemantics::default()
        }
    }

    fn preferred_size(&self) -> Vec2 {
        if self.inline_palette {
            Vec2::new(self.style.popup_width, self.popup_height())
        } else {
            if self.show_text {
                self.style.trigger_size
            } else {
                Vec2::new(self.style.trigger_size.y, self.style.trigger_size.y)
            }
        }
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let preferred = self.preferred_size();
        let size = Vec2::new(
            preferred.x.min(max_size.x.max(0.0)),
            preferred.y.min(max_size.y.max(0.0)),
        );
        let bounds = Rect::from_min_max(origin, origin + size);
        if self.trigger_bounds != bounds {
            self.trigger_bounds = bounds;
            self.layout_dirty = true;
            self.dirty = true;
        }
        self.trigger_clear_bounds = Rect::from_min_max(
            Vec2::new(
                self.trigger_bounds.max.x - self.style.action_width,
                self.trigger_bounds.min.y,
            ),
            self.trigger_bounds.max,
        );
        self.update_popup_bounds();
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.trigger_bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.inline_palette {
            render_color_picker_popup(self, renderer);
            return;
        }
        let background = if self.enabled {
            self.style.trigger_background
        } else {
            self.style.disabled_background
        };
        let border = if self.enabled && (self.focus_visible || self.open || self.trigger_hovered) {
            self.style.focus_border
        } else {
            self.style.border
        };
        renderer.draw_rounded_rect(
            self.trigger_bounds,
            self.style.trigger_corner_radii,
            Some(background),
            Some(StrokeStyle::new(border, self.style.border_width)),
        );
        let swatch = Rect::from_min_max(
            self.trigger_bounds.min + self.style.trigger_padding,
            Vec2::new(
                self.trigger_bounds.min.x + self.style.trigger_padding.x + self.style.swatch_size,
                self.trigger_bounds.max.y - self.style.trigger_padding.y,
            ),
        );
        draw_checkerboard(
            renderer,
            swatch,
            self.style.checker_size,
            self.style.checker_light,
            self.style.checker_dark,
        );
        if let Some(ColorPickerValue::Gradient { angle, stops }) = &self.picker_value {
            let stops: Vec<_> = stops.iter().map(|s| (s.position, s.color)).collect();
            renderer.draw_color_picker_gradient_rounded(swatch, &stops, *angle, 4.);
        } else {
            renderer.draw_rounded_rect(
                swatch,
                self.style.swatch_corner_radii,
                self.value,
                Some(StrokeStyle::new(self.style.border, self.style.border_width)),
            );
        }
        if self.picker_value.is_none() {
            renderer.draw_polyline(
                &[swatch.min, swatch.max],
                StrokeStyle::new(self.style.disabled_text_color, 1.),
                false,
            );
        }
        if self.show_text {
            let origin = Vec2::new(
                swatch.max.x + self.style.trigger_gap,
                self.trigger_bounds.min.y
                    + (self.trigger_bounds.height() - self.style.font_size) * 0.5,
            );
            let width = (self.trigger_bounds.max.x
                - origin.x
                - if self.allow_clear {
                    self.style.action_width
                } else {
                    self.style.trigger_padding.x
                })
            .max(0.);
            let text = self.trigger_label(width);
            renderer.push_clip(Rect::from_min_max(
                origin,
                Vec2::new(origin.x + width, self.trigger_bounds.max.y),
            ));
            renderer.draw_text(
                origin,
                &text,
                if self.enabled {
                    self.style.text_color
                } else {
                    self.style.disabled_text_color
                },
                self.style.font_size,
                None,
            );
            renderer.pop_clip();
        }
        if self.allow_clear && self.value.is_some() && self.enabled {
            draw_centered(
                renderer,
                self.trigger_clear_bounds,
                "×",
                self.style.icon_color,
                self.style.font_size + 2.0,
            );
        }
    }

    fn overlay_descriptor(&self) -> Option<super::overlay::OverlayDescriptor> {
        self.popup_bounds().map(|bounds| {
            let mut descriptor = super::overlay::OverlayDescriptor::popup(
                super::overlay::OverlayKind::ColorPicker,
                bounds,
            );
            descriptor.focus_scope = true;
            descriptor
        })
    }

    fn dismiss_overlay(
        &mut self,
        _reason: super::overlay::OverlayDismissReason,
    ) -> Option<WidgetUpdate> {
        if self.inline_palette || !self.open {
            return None;
        }
        let cancel = self.cancel_edit();
        self.set_open(false);
        let mut update =
            WidgetUpdate::default().with_action(UiAction::new(self.id, UiActionKind::Closed));
        update.actions.extend(cancel.actions);
        Some(update)
    }

    fn overlay_escapes_parent_clip(&self) -> bool {
        true
    }

    fn prepare_overlay(&mut self, viewport: Rect) {
        self.set_available_bounds(viewport);
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        if !self.inline_palette {
            render_color_picker_popup(self, renderer);
        }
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

    fn apply_theme(&mut self, theme: &Theme) {
        let mut style = super::select::SelectStyle::from_theme(theme);
        style.padding = Vec2::new(3., 2.);
        style.font_size = 12.;
        style.action_width = 12.;
        style.border_width = 0.;
        style.popup_width = 72.;
        style.option_height = 26.;
        *self.format_select.style_mut() = style;
        if self.theme_managed {
            let height = match self.size {
                ColorPickerSize::Small => 24.,
                ColorPickerSize::Middle => 32.,
                ColorPickerSize::Large => 40.,
            };
            self.style = ColorPickerStyle::from_theme(theme);
            self.style.trigger_size.y = height;
            self.style.swatch_size = height - 8.;
            self.style.trigger_corner_radii = CornerRadii::same(match self.size {
                ColorPickerSize::Small => 4.,
                ColorPickerSize::Middle => 6.,
                ColorPickerSize::Large => 8.,
            });
            self.style.font_size = if self.size == ColorPickerSize::Large {
                16.
            } else {
                14.
            };
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

fn color_action_source(part: ColorPickerPart) -> UiColorSource {
    match part {
        ColorPickerPart::Palette => UiColorSource::Palette,
        ColorPickerPart::Hue => UiColorSource::Hue,
        ColorPickerPart::Alpha => UiColorSource::Alpha,
        ColorPickerPart::Format => UiColorSource::Format,
        ColorPickerPart::Preset(index) => UiColorSource::Preset(index),
        ColorPickerPart::Clear => UiColorSource::Clear,
        _ => UiColorSource::Palette,
    }
}

/// 由 Scene 在普通内容之后绘制，避免颜色面板被父容器裁剪。
pub(crate) fn render_color_picker_popup(picker: &ColorPicker, renderer: &mut Renderer<'_>) {
    if !picker.palette_visible() {
        return;
    }
    renderer.draw_rounded_rect_with_shadow(
        picker.popup_bounds,
        picker.style.popup_corner_radii,
        Some(picker.style.popup_background),
        Some(StrokeStyle::new(
            picker.style.popup_border,
            picker.style.border_width,
        )),
        (!picker.inline_palette).then_some(picker.style.popup_shadow),
    );
    if picker.arrow && !picker.inline_palette {
        let above = picker.popup_bounds.max.y <= picker.trigger_bounds.min.y;
        let y = if above {
            picker.popup_bounds.max.y
        } else {
            picker.popup_bounds.min.y
        };
        let x = (picker.trigger_bounds.min.x + picker.trigger_bounds.width() * 0.5).clamp(
            picker.popup_bounds.min.x + 12.,
            picker.popup_bounds.max.x - 12.,
        );
        let sign = if above { 1. } else { -1. };
        renderer.draw_polygon(
            &[
                Vec2::new(x - 6., y),
                Vec2::new(x, y + sign * 6.),
                Vec2::new(x + 6., y),
            ],
            Some(picker.style.popup_background),
            None,
        );
    }
    renderer.draw_color_picker_palette_rounded(picker.palette_bounds, picker.hue, 1., 4.);
    let palette_position = Vec2::new(
        picker.palette_bounds.min.x + picker.palette_bounds.width() * picker.saturation,
        picker.palette_bounds.min.y + picker.palette_bounds.height() * (1.0 - picker.brightness),
    );
    draw_selector(renderer, palette_position, picker);

    renderer.draw_color_picker_hue_bar_rounded(picker.hue_bounds, 1., 4.);
    draw_bar_handle(
        renderer,
        Vec2::new(
            picker.hue_bounds.min.x + picker.hue_bounds.width() * picker.hue,
            picker.hue_bounds.min.y + picker.hue_bounds.height() * 0.5,
        ),
        picker,
    );
    if let Some(alpha_bounds) = picker.alpha_bounds {
        draw_checkerboard(
            renderer,
            alpha_bounds,
            picker.style.checker_size,
            picker.style.checker_light,
            picker.style.checker_dark,
        );
        renderer.draw_color_picker_alpha_bar_rounded(
            alpha_bounds,
            picker.hue,
            picker.saturation,
            picker.brightness,
            4.,
        );
        draw_bar_handle(
            renderer,
            Vec2::new(
                alpha_bounds.min.x + alpha_bounds.width() * picker.alpha,
                alpha_bounds.min.y + alpha_bounds.height() * 0.5,
            ),
            picker,
        );
    }

    if !picker.disabled_format {
        picker.format_select.render(renderer);
    }
    for index in picker.active_field_indices() {
        picker.field(index).render(renderer);
    }
    if let Some(bounds) = picker.alpha_label_bounds {
        draw_centered(renderer, bounds, "透明度", picker.style.text_color, 12.);
    }
    draw_checkerboard(
        renderer,
        picker.preview_bounds,
        picker.style.checker_size,
        picker.style.checker_light,
        picker.style.checker_dark,
    );
    renderer.draw_rounded_rect(
        picker.preview_bounds,
        CornerRadii::same(4.),
        picker.value,
        Some(StrokeStyle::new(picker.style.border, 1.)),
    );
    if picker.mode == ColorPickerMode::Both {
        for (i, label) in ["单色", "渐变"].iter().enumerate() {
            let half = picker.mode_bounds.width() * 0.5;
            let rect = Rect::from_min_max(
                picker.mode_bounds.min + Vec2::new(i as f32 * half, 0.),
                picker.mode_bounds.min + Vec2::new((i + 1) as f32 * half, 28.),
            );
            if picker.is_gradient() == (i == 1) {
                renderer.draw_rounded_rect(
                    rect,
                    CornerRadii::same(4.),
                    Some(picker.style.value_background),
                    Some(StrokeStyle::new(picker.style.accent_color, 1.)),
                );
            }
            draw_centered(renderer, rect, label, picker.style.text_color, 14.);
        }
    }
    if picker.allow_clear {
        draw_centered(
            renderer,
            picker.clear_bounds,
            "⊘",
            picker.style.icon_color,
            18.,
        );
    }
    if let Some(ColorPickerValue::Gradient { stops, .. }) = &picker.picker_value {
        let stops_render: Vec<_> = stops.iter().map(|s| (s.position, s.color)).collect();
        draw_checkerboard(
            renderer,
            picker.gradient_bounds,
            picker.style.checker_size,
            picker.style.checker_light,
            picker.style.checker_dark,
        );
        renderer.draw_color_picker_gradient_rounded(picker.gradient_bounds, &stops_render, 90., 4.);
        for (i, stop) in stops.iter().enumerate() {
            let center = Vec2::new(
                picker.gradient_bounds.min.x + picker.gradient_bounds.width() * stop.position,
                picker.gradient_bounds.max.y,
            );
            renderer.draw_circle(
                center,
                6.,
                Some(stop.color),
                Some(StrokeStyle::new(
                    if i == picker.active_stop {
                        picker.style.accent_color
                    } else {
                        picker.style.handle_fill
                    },
                    2.,
                )),
            );
        }
        draw_centered(
            renderer,
            picker.remove_stop_bounds,
            "×",
            if stops.len() > 2 {
                picker.style.icon_color
            } else {
                picker.style.disabled_text_color
            },
            18.,
        );
    }
    for (index, group) in picker.groups.iter().enumerate() {
        let bounds = picker.group_bounds[index];
        draw_centered(
            renderer,
            Rect::from_min_max(bounds.min, bounds.min + Vec2::new(16., bounds.height())),
            if picker.group_open[index] {
                "⌄"
            } else {
                "›"
            },
            picker.style.icon_color,
            14.,
        );
        renderer.draw_text(
            bounds.min + Vec2::new(20., 6.),
            &group.label,
            picker.style.text_color,
            14.,
            Some((bounds.width() - 20.).max(0.)),
        );
    }
    for (index, bounds) in picker.preset_bounds.iter().enumerate() {
        if bounds.width() <= 0. || bounds.min.x < picker.popup_bounds.min.x {
            continue;
        }
        let Some(color) = picker.presets.get(index).copied() else {
            continue;
        };
        let selected = picker.value == Some(color);
        let hovered = picker.hovered == Some(ColorPickerPart::Preset(index));
        renderer.draw_rounded_rect(
            *bounds,
            picker.style.preset_corner_radii,
            Some(color),
            Some(StrokeStyle::new(
                if selected || hovered {
                    picker.style.accent_color
                } else {
                    picker.style.border
                },
                if selected {
                    2.0
                } else {
                    picker.style.border_width
                },
            )),
        );
    }
}

/// 配置颜色触发器、色板、渐变色标、字段及弹层的布局和视觉参数。
#[derive(Clone, Debug, PartialEq)]
pub struct ColorPickerStyle {
    pub trigger_size: Vec2,
    pub trigger_padding: Vec2,
    pub trigger_gap: f32,
    pub action_width: f32,
    pub swatch_size: f32,
    pub swatch_corner_radii: CornerRadii,
    pub trigger_corner_radii: CornerRadii,
    pub trigger_background: Color32,
    pub disabled_background: Color32,
    pub border: Color32,
    pub focus_border: Color32,
    pub border_width: f32,
    pub text_color: Color32,
    pub disabled_text_color: Color32,
    pub icon_color: Color32,
    pub accent_color: Color32,
    pub font_size: f32,
    pub popup_width: f32,
    pub popup_gap: f32,
    pub popup_padding: Vec2,
    pub popup_background: Color32,
    pub popup_border: Color32,
    pub popup_corner_radii: CornerRadii,
    pub popup_shadow: Shadow,
    pub palette_height: f32,
    pub section_gap: f32,
    pub bar_gap: f32,
    pub bar_height: f32,
    pub value_row_height: f32,
    pub value_background: Color32,
    pub value_padding: Vec2,
    pub value_corner_radii: CornerRadii,
    pub format_width: f32,
    pub clear_width: f32,
    pub preset_columns: usize,
    pub preset_size: f32,
    pub preset_gap: f32,
    pub preset_corner_radii: CornerRadii,
    pub selector_radius: f32,
    pub handle_radius: f32,
    pub handle_fill: Color32,
    pub checker_size: f32,
    pub checker_light: Color32,
    pub checker_dark: Color32,
}

impl ColorPickerStyle {
    /// 从主题解析颜色编辑器的默认视觉参数，不修改控件状态。
    pub fn from_theme(theme: &Theme) -> Self {
        let [mr, mg, mb, _] = theme.palette.muted.to_rgba();
        Self {
            trigger_size: Vec2::new(188.0, 32.0),
            trigger_padding: Vec2::new(4.0, 4.0),
            trigger_gap: 8.0,
            action_width: 28.0,
            swatch_size: 24.0,
            swatch_corner_radii: CornerRadii::same(4.0),
            trigger_corner_radii: CornerRadii::same(6.0),
            trigger_background: theme.palette.field,
            disabled_background: theme.palette.surface,
            border: theme.palette.border,
            focus_border: theme.palette.accent,
            border_width: 1.0,
            text_color: theme.palette.text,
            disabled_text_color: Color32::from_rgba_unmultiplied(mr, mg, mb, 120),
            icon_color: theme.palette.muted,
            accent_color: theme.palette.accent,
            font_size: 14.0,
            popup_width: 258.0,
            popup_gap: 6.0,
            popup_padding: Vec2::new(12.0, 12.0),
            popup_background: theme.palette.elevated,
            popup_border: theme.palette.border,
            popup_corner_radii: CornerRadii::same(8.0),
            popup_shadow: theme.frame().visuals.window.shadow,
            palette_height: 160.0,
            section_gap: 12.0,
            bar_gap: 12.0,
            bar_height: 8.0,
            value_row_height: 24.0,
            value_background: theme.palette.field,
            value_padding: Vec2::new(8.0, 7.0),
            value_corner_radii: CornerRadii::same(5.0),
            format_width: 52.0,
            clear_width: 48.0,
            preset_columns: 8,
            preset_size: 18.0,
            preset_gap: 12.0,
            preset_corner_radii: CornerRadii::same(5.0),
            selector_radius: 6.5,
            handle_radius: 6.0,
            handle_fill: Color32::from_rgb(255, 255, 255),
            checker_size: 5.0,
            checker_light: Color32::from_rgb(235, 235, 235),
            checker_dark: Color32::from_rgb(190, 190, 190),
        }
    }
}

impl Default for ColorPickerStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

fn draw_selector(renderer: &mut Renderer<'_>, center: Vec2, picker: &ColorPicker) {
    renderer.draw_circle(
        center,
        picker.style.selector_radius + 1.5,
        Some(picker.color()),
        Some(StrokeStyle::new(Color32::from_rgb(255, 255, 255), 2.0)),
    );
}

fn draw_bar_handle(renderer: &mut Renderer<'_>, center: Vec2, picker: &ColorPicker) {
    renderer.draw_circle(
        center,
        picker.style.handle_radius,
        Some(picker.style.handle_fill),
        Some(StrokeStyle::new(picker.style.border, 1.0)),
    );
}

fn draw_checkerboard(
    renderer: &mut Renderer<'_>,
    rect: Rect,
    size: f32,
    light: Color32,
    dark: Color32,
) {
    renderer.draw_color_picker_checkerboard_rounded(rect, size, light, dark, 4.);
}

fn draw_centered(
    renderer: &mut Renderer<'_>,
    rect: Rect,
    text: &str,
    color: Color32,
    font_size: f32,
) {
    let measured = estimate_text_size(text, font_size);
    renderer.draw_text(
        Vec2::new(
            rect.min.x + (rect.width() - measured.x) * 0.5,
            rect.min.y + (rect.height() - measured.y) * 0.5,
        ),
        text,
        color,
        font_size,
        None,
    );
}

fn normalized_x(rect: Rect, x: f32) -> f32 {
    ((x - rect.min.x) / rect.width().max(f32::EPSILON)).clamp(0.0, 1.0)
}

fn normalized_y(rect: Rect, y: f32) -> f32 {
    ((y - rect.min.y) / rect.height().max(f32::EPSILON)).clamp(0.0, 1.0)
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

fn color_to_hex(color: Color32, include_alpha: bool) -> String {
    let [r, g, b, a] = color.to_rgba();
    if include_alpha && a < 255 {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}")
    }
}

fn hsva_to_color32(h: f32, s: f32, v: f32, a: f32) -> Color32 {
    let h = h.rem_euclid(1.0) * 6.0;
    let sector = h.floor() as i32;
    let fraction = h - sector as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * fraction);
    let t = v * (1.0 - s * (1.0 - fraction));
    let (r, g, b) = match sector {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    Color32::from_rgba_unmultiplied(
        (r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (b.clamp(0.0, 1.0) * 255.0).round() as u8,
        (a.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

fn color32_to_hsva(color: Color32) -> (f32, f32, f32, f32) {
    let [r, g, b, a] = color.to_rgba();
    let r = r as f32 / 255.0;
    let g = g as f32 / 255.0;
    let b = b as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let hue = if delta <= f32::EPSILON {
        0.0
    } else if (max - r).abs() <= f32::EPSILON {
        ((g - b) / delta).rem_euclid(6.0) / 6.0
    } else if (max - g).abs() <= f32::EPSILON {
        (((b - r) / delta) + 2.0) / 6.0
    } else {
        (((r - g) / delta) + 4.0) / 6.0
    };
    let saturation = if max <= f32::EPSILON {
        0.0
    } else {
        delta / max
    };
    (hue, saturation, max, a as f32 / 255.0)
}

impl ColorPicker {
    fn apply_resolved_style(&mut self, style: ColorPickerStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: ColorPickerStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl ColorPickerStyle {
    /// 只比较影响测量与排列的样式字段，供纯视觉更新保留布局。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.trigger_size == other.trigger_size
            && self.trigger_padding == other.trigger_padding
            && self.trigger_gap == other.trigger_gap
            && self.action_width == other.action_width
            && self.swatch_size == other.swatch_size
            && self.swatch_corner_radii == other.swatch_corner_radii
            && self.trigger_corner_radii == other.trigger_corner_radii
            && self.border_width == other.border_width
            && self.font_size == other.font_size
            && self.popup_width == other.popup_width
            && self.popup_gap == other.popup_gap
            && self.popup_padding == other.popup_padding
            && self.popup_corner_radii == other.popup_corner_radii
            && self.palette_height == other.palette_height
            && self.section_gap == other.section_gap
            && self.bar_gap == other.bar_gap
            && self.bar_height == other.bar_height
            && self.value_row_height == other.value_row_height
            && self.value_padding == other.value_padding
            && self.value_corner_radii == other.value_corner_radii
            && self.format_width == other.format_width
            && self.clear_width == other.clear_width
            && self.preset_columns == other.preset_columns
            && self.preset_size == other.preset_size
            && self.preset_gap == other.preset_gap
            && self.preset_corner_radii == other.preset_corner_radii
            && self.selector_radius == other.selector_radius
            && self.handle_radius == other.handle_radius
            && self.checker_size == other.checker_size
    }
}

impl ColorPicker {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsva_round_trip_preserves_rgba() {
        let original = Color32::from_rgba_unmultiplied(120, 210, 64, 180);
        let (h, s, v, a) = color32_to_hsva(original);
        let reconstructed = hsva_to_color32(h, s, v, a);
        let lhs = original.to_rgba();
        let rhs = reconstructed.to_rgba();
        for (left, right) in lhs.into_iter().zip(rhs) {
            assert!((left as i16 - right as i16).abs() <= 1);
        }
    }

    #[test]
    fn disabling_alpha_makes_value_opaque() {
        let mut picker = ColorPicker::new();
        picker.set_color(Color32::from_rgba_unmultiplied(20, 100, 220, 80));
        picker.set_show_alpha(false);
        assert_eq!(picker.color().to_rgba()[3], 255);
    }

    #[test]
    fn clear_preserves_hsva_for_next_interaction() {
        let mut picker = ColorPicker::new();
        let color = Color32::from_rgb(20, 100, 220);
        picker.set_color(color);
        picker.set_value(None);
        assert_eq!(picker.value(), None);
        assert_eq!(picker.sync_value_from_hsva(), color);
    }

    #[test]
    fn format_cycle_is_small_and_closed() {
        assert_eq!(ColorFormat::Hex.next(), ColorFormat::Rgb);
        assert_eq!(ColorFormat::Rgb.next(), ColorFormat::Hsb);
        assert_eq!(ColorFormat::Hsb.next(), ColorFormat::Hex);
    }

    fn pointer(position: Vec2, pressed: bool, released: bool) -> EventState {
        EventState {
            pointer: Some(super::super::widget::PointerState {
                position,
                pressed,
                released,
            }),
            ..Default::default()
        }
    }

    #[test]
    fn inline_palette_occupies_layout_and_never_registers_overlay() {
        let mut picker = ColorPicker::new();
        picker.set_presets(vec![Color32::from_rgb(10, 20, 30); 8]);
        picker.set_inline_palette(true);
        let origin = Vec2::new(40.0, 50.0);
        picker.layout(origin, Vec2::new(240.0, 260.0));
        assert_eq!(picker.bounds().min, origin);
        assert_eq!(picker.bounds().size(), Vec2::new(240.0, 260.0));
        assert!(picker.inline_palette());
        assert!(!picker.is_popup_visible());
        assert!(picker.popup_bounds().is_none());
        assert!(picker.overlay_descriptor().is_none());
        for bounds in std::iter::once(picker.palette_bounds)
            .chain(std::iter::once(picker.hue_bounds))
            .chain(picker.alpha_bounds)
            .chain(std::iter::once(picker.format_bounds))
            .chain(picker.preset_bounds.iter().copied())
        {
            assert!(bounds.min.x >= picker.bounds().min.x);
            assert!(bounds.min.y >= picker.bounds().min.y);
            assert!(bounds.max.x <= picker.bounds().max.x);
            assert!(bounds.max.y <= picker.bounds().max.y);
        }
        picker.set_open(true);
        assert!(!picker.is_popup_visible());
        assert!(
            picker
                .dismiss_overlay(super::super::overlay::OverlayDismissReason::Escape)
                .is_none()
        );
    }

    #[test]
    fn inline_alpha_reports_draft_changes_and_drag_completion_without_closing() {
        let mut picker = ColorPicker::new();
        picker.set_inline_palette(true);
        picker.layout(Vec2::ZERO, Vec2::new(300.0, 300.0));
        let bounds = picker.alpha_bounds.unwrap();
        let point = (bounds.min + bounds.max) * 0.5;
        assert!(matches!(
            picker.update_interaction(pointer(point, true, false)),
            ColorPickerEvent::Changed { part: ColorPickerPart::Alpha, color }
                if color.to_rgba()[3] == 128
        ));
        assert!(matches!(
            picker.update_interaction(pointer(point, false, true)),
            ColorPickerEvent::Completed(color) if color.to_rgba()[3] == 128
        ));
        assert_eq!(
            picker.update_interaction(pointer(Vec2::new(400.0, 400.0), true, false)),
            ColorPickerEvent::None
        );
        assert!(picker.palette_visible());
        assert!(picker.overlay_descriptor().is_none());
    }

    #[test]
    fn inline_presets_use_the_same_candidate_event_and_disabled_palette_is_inert() {
        let mut picker = ColorPicker::new();
        let preset = Color32::from_rgba_unmultiplied(20, 100, 220, 128);
        picker.set_presets(vec![preset]);
        picker.set_inline_palette(true);
        picker.layout(Vec2::ZERO, picker.preferred_size());
        let point = (picker.preset_bounds[0].min + picker.preset_bounds[0].max) * 0.5;
        assert_eq!(
            picker.update_interaction(pointer(point, true, false)),
            ColorPickerEvent::Changed {
                color: preset,
                part: ColorPickerPart::Preset(0)
            }
        );
        picker.update_interaction(pointer(point, false, true));
        picker.set_enabled(false);
        let alpha = picker.alpha_bounds.unwrap().min;
        assert_eq!(
            picker.update_interaction(pointer(alpha, true, false)),
            ColorPickerEvent::None
        );
        assert_eq!(picker.color(), preset);
    }

    #[test]
    fn inline_theme_change_preserves_color_and_switching_back_restores_trigger() {
        let mut picker = ColorPicker::new();
        let value = Color32::from_rgba_unmultiplied(17, 24, 39, 128);
        picker.set_color(value);
        picker.set_inline_palette(true);
        let theme = Theme::default();
        picker.apply_theme(&theme);
        assert_eq!(picker.style(), &ColorPickerStyle::from_theme(&theme));
        assert_eq!(picker.color(), value);
        assert_eq!(picker.preferred_size().x, picker.style().popup_width);
        picker.set_inline_palette(false);
        assert_eq!(picker.preferred_size(), picker.style.trigger_size);
        picker.layout(Vec2::ZERO, picker.preferred_size());
        picker.set_open(true);
        assert!(picker.is_popup_visible());
        assert!(picker.overlay_descriptor().is_some());
        assert_eq!(picker.color(), value);
    }
    #[test]
    fn retained_color_drag_emits_one_ordered_edit_lifecycle() {
        let mut picker = ColorPicker::new();
        picker.set_inline_palette(true);
        let id = picker.id();
        let mut runtime = crate::UiRuntime::new(crate::UiScene::new(picker));
        let size = Vec2::new(300., 300.);
        runtime.update(size);
        let bounds = runtime
            .scene()
            .with_widget(id, |w| {
                w.as_any()
                    .downcast_ref::<ColorPicker>()
                    .unwrap()
                    .palette_bounds
            })
            .unwrap();
        let mut input = input::UiInputCollector::default();
        input.pointer_moved(bounds.min + Vec2::new(10., 10.));
        input.primary_pressed();
        for i in 20..40 {
            input.pointer_moved(bounds.min + Vec2::new(i as f32, 20.));
        }
        input.primary_released();
        let actions = runtime
            .update_with_input(size, &input.next_frame_with_delta(None, 0.))
            .actions;
        assert_eq!(actions.first().unwrap().kind, UiActionKind::EditStarted);
        assert_eq!(actions.last().unwrap().kind, UiActionKind::EditConfirmed);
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
        assert!(actions.iter().any(|a| a.kind == UiActionKind::ValueChanged));
        assert!(actions.iter().any(|a| a.kind == UiActionKind::Completed));
        assert!(actions.iter().all(|a| a.source == id));
    }
}
