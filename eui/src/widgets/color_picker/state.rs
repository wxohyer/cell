use crate::widgets::widget::ClipboardWidget;
use super::*;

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
    pub(super) fn next(self) -> Self {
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
            popup_background: theme.palette.surface,
            popup_border: theme.palette.border,
            popup_corner_radii: CornerRadii::same(theme.metrics.overlay_corner_radius),
            popup_shadow: theme.shadow(crate::ShadowLevel::Popup),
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

impl Default for ColorPickerStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 颜色编辑器的模型数据、配置选项、HSVA 草稿与脏标记。
#[derive(Clone, Debug)]
pub(super) struct ColorPickerModel {
    pub(super) picker_value: Option<ColorPickerValue>,
    pub(super) baseline: Option<ColorPickerValue>,
    pub(super) baseline_hsva: [f32; 4],
    pub(super) baseline_stop: usize,
    pub(super) mode: ColorPickerMode,
    pub(super) size: ColorPickerSize,
    pub(super) trigger: ColorPickerTrigger,
    pub(super) placement: ColorPickerPlacement,
    pub(super) arrow: bool,
    pub(super) disabled_format: bool,
    pub(super) groups: Vec<ColorPresetGroup>,
    pub(super) group_open: Vec<bool>,
    pub(super) active_stop: usize,
    pub(super) cached_single: Option<Color32>,
    pub(super) cached_gradient: Option<ColorPickerValue>,
    pub(super) value: Option<Color32>,
    pub(super) hue: f32,
    pub(super) saturation: f32,
    pub(super) brightness: f32,
    pub(super) alpha: f32,
    pub(super) presets: Vec<Color32>,
    pub(super) format: ColorFormat,
    pub(super) show_alpha: bool,
    pub(super) show_text: bool,
    pub(super) allow_clear: bool,
    pub(super) enabled: bool,
    pub(super) open: bool,
    pub(super) inline_palette: bool,
    pub(super) theme_style: Option<fn(&crate::Theme, &mut ColorPickerStyle)>,
    pub(super) theme_managed: bool,
    pub(super) declarative_managed: bool,
    pub(super) dirty: bool,
    pub(super) layout_dirty: bool,
}

/// 颜色编辑器触发器与弹层各子区域的布局几何。
#[derive(Clone, Debug)]
pub(super) struct ColorPickerGeometry {
    pub(super) trigger_bounds: Rect,
    pub(super) trigger_clear_bounds: Rect,
    pub(super) popup_bounds: Rect,
    pub(super) palette_bounds: Rect,
    pub(super) hue_bounds: Rect,
    pub(super) alpha_bounds: Option<Rect>,
    pub(super) format_bounds: Rect,
    pub(super) alpha_label_bounds: Option<Rect>,
    pub(super) clear_bounds: Rect,
    pub(super) preview_bounds: Rect,
    pub(super) mode_bounds: Rect,
    pub(super) gradient_bounds: Rect,
    pub(super) remove_stop_bounds: Rect,
    pub(super) preset_bounds: Vec<Rect>,
    pub(super) group_bounds: Vec<Rect>,
    pub(super) available_bounds: Option<Rect>,
}

impl Default for ColorPickerGeometry {
    fn default() -> Self {
        let zero = Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
        Self {
            trigger_bounds: zero,
            trigger_clear_bounds: zero,
            popup_bounds: zero,
            palette_bounds: zero,
            hue_bounds: zero,
            alpha_bounds: None,
            format_bounds: zero,
            alpha_label_bounds: None,
            clear_bounds: zero,
            preview_bounds: zero,
            mode_bounds: zero,
            gradient_bounds: zero,
            remove_stop_bounds: zero,
            preset_bounds: Vec::new(),
            group_bounds: Vec::new(),
            available_bounds: None,
        }
    }
}

/// 颜色编辑器内嵌的标准子输入控件集合。
#[derive(Clone, Debug)]
pub(super) struct ColorPickerChildren {
    pub(super) fields: Vec<ColorField>,
    pub(super) hex_field: ColorField,
    pub(super) format_select: Select,
}

/// 互斥的指针拖动与子字段编辑状态机。
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(super) enum GestureState {
    #[default]
    Idle,
    PointerDown,
    Dragging(ColorPickerPart, Vec2),
    EditingField(usize),
}

impl GestureState {
    pub(super) fn dragging_part(&self) -> Option<ColorPickerPart> {
        match self {
            Self::Dragging(part, _) => Some(*part),
            _ => None,
        }
    }

    pub(super) fn editing_field(&self) -> Option<usize> {
        match self {
            Self::EditingField(index) => Some(*index),
            _ => None,
        }
    }

    pub(super) fn is_pointer_down(&self) -> bool {
        matches!(self, Self::PointerDown | Self::Dragging(..))
    }

    pub(super) fn is_editing(&self) -> bool {
        matches!(self, Self::Dragging(..) | Self::EditingField(_))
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
        let mut picker = Self {
            id: Uuid::new_v4(),
            field_label: None,
            model: ColorPickerModel {
                picker_value: Some(ColorPickerValue::Single(initial)),
                baseline: None,
                baseline_hsva: [hue, saturation, brightness, alpha],
                baseline_stop: 0,
                mode: ColorPickerMode::Single,
                size: ColorPickerSize::Middle,
                trigger: ColorPickerTrigger::Click,
                placement: ColorPickerPlacement::BottomLeft,
                arrow: true,
                disabled_format: false,
                groups: Vec::new(),
                group_open: Vec::new(),
                active_stop: 0,
                cached_single: Some(initial),
                cached_gradient: None,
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
                theme_managed,
                theme_style: None,
                declarative_managed: false,
                dirty: true,
                layout_dirty: true,
            },
            geometry: ColorPickerGeometry::default(),
            style,
            children: ColorPickerChildren {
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
            },
            gesture: GestureState::Idle,
            hovered: None,
            trigger_hovered: false,
            active_part: ColorPickerPart::Palette,
            hover_delay: 0.,
            focused: false,
            focus_visible: false,
        };
        picker.sync_fields(None);
        picker
    }

    pub fn value(&self) -> Option<Color32> {
        self.model.value
    }

    /// 保留原有便捷读取；清空状态返回透明色。
    pub fn color(&self) -> Color32 {
        self.model.value.unwrap_or_else(Color32::transparent)
    }

    /// 静默接收兼容颜色值；相同回显保留高精度草稿，渐变状态下仅更新活动色标颜色。
    pub fn set_value(&mut self, value: Option<Color32>) {
        // 绑定回显不能量化或清除高精度 HSVA 草稿，
        // 也不能用旧接口的活动色标颜色替换渐变。
        if self.model.value == value {
            return;
        }
        if self.is_gradient()
            && let Some(color) = value
        {
            let (h, s, b, a) = color32_to_hsva(color);
            self.model.hue = h;
            self.model.saturation = s;
            self.model.brightness = b;
            self.model.alpha = if self.model.show_alpha { a } else { 1. };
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
        &self.model.presets
    }

    /// 截断至最多 128 个预设并清除分组预设，重新计算弹层与预设布局。
    pub fn set_presets(&mut self, mut presets: Vec<Color32>) {
        presets.truncate(128);
        let had_groups = !self.model.groups.is_empty();
        self.model.groups.clear();
        self.model.group_open.clear();
        self.geometry.group_bounds.clear();
        if self.model.presets != presets || had_groups {
            self.model.presets = presets;
            self.geometry.preset_bounds.resize(
                self.model.presets.len(),
                Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            );
            self.update_popup_bounds();
            self.model.layout_dirty = true;
            self.model.dirty = true;
        }
    }

    pub fn selected_preset(&self) -> Option<usize> {
        let color = self.model.value?;
        self.model.presets.iter().position(|preset| *preset == color)
    }

    /// 返回当前格式配置。
    pub fn format(&self) -> ColorFormat {
        self.model.format
    }

    /// 静默切换字段表示格式并同步子输入框，不改变颜色值。
    pub fn set_format(&mut self, format: ColorFormat) {
        if self.model.format != format {
            self.children.hex_field.retire_text_edit_session(true);
            for field in &mut self.children.fields {
                field.retire_text_edit_session(true);
            }
            if matches!(self.gesture, GestureState::EditingField(_)) {
                self.gesture = GestureState::Idle;
            }
            self.model.format = format;
            self.children.format_select.set_selected(Some(match format {
                ColorFormat::Hex => 0,
                ColorFormat::Rgb => 1,
                ColorFormat::Hsb => 2,
            }));
            self.sync_fields(None);
            self.update_popup_bounds();
            self.model.layout_dirty = true;
            self.model.dirty = true;
        }
    }

    /// 切换 Alpha 编辑能力；关闭时将当前与缓存颜色归一为不透明，并同步字段及布局。
    pub fn set_show_alpha(&mut self, show_alpha: bool) {
        if self.model.show_alpha != show_alpha {
            self.model.show_alpha = show_alpha;
            if !show_alpha {
                let value = self
                    .normalize_picker_value(self.model.picker_value.clone())
                    .expect("existing valid color");
                self.model.picker_value = value;
                if let Some(ColorPickerValue::Gradient { stops, .. }) =
                    &mut self.model.cached_gradient
                {
                    for stop in stops {
                        let [r, g, b, _] = stop.color.to_rgba();
                        stop.color = Color32::from_rgb(r, g, b);
                    }
                }
                self.model.cached_single = self.model.cached_single.map(|c| {
                    let [r, g, b, _] = c.to_rgba();
                    Color32::from_rgb(r, g, b)
                });
                self.load_active_color();
                self.model.alpha = 1.;
            }
            self.sync_fields(None);
            self.update_popup_bounds();
            self.model.layout_dirty = true;
            self.model.dirty = true;
        }
    }

    pub fn show_alpha(&self) -> bool {
        self.model.show_alpha
    }

    /// 设置触发器是否显示颜色文本，仅在变化时请求绘制。
    pub fn set_show_text(&mut self, show_text: bool) {
        if self.model.show_text != show_text {
            self.model.show_text = show_text;
            self.model.dirty = true;
        }
    }

    pub fn show_text(&self) -> bool {
        self.model.show_text
    }

    /// 设置清空入口可见性，变化时更新弹层边界并请求绘制。
    pub fn set_allow_clear(&mut self, allow_clear: bool) {
        if self.model.allow_clear != allow_clear {
            self.model.allow_clear = allow_clear;
            self.update_popup_bounds();
            self.model.dirty = true;
        }
    }

    pub fn allow_clear(&self) -> bool {
        self.model.allow_clear
    }

    /// 同步所有标准字段与格式选择器的可用性，禁用时关闭弹层。
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.model.enabled != enabled {
            self.model.enabled = enabled;
            for field in &mut self.children.fields {
                field.set_enabled(enabled);
            }
            self.children.hex_field.set_enabled(enabled);
            self.children.format_select.set_enabled(enabled);
            if !enabled {
                self.set_open(false);
            }
            self.model.dirty = true;
        }
    }

    /// 返回控件当前可用状态。
    pub fn is_enabled(&self) -> bool {
        self.model.enabled
    }

    pub fn is_popup_visible(&self) -> bool {
        !self.model.inline_palette && self.model.open
    }

    /// 在控件自身布局内显示色板，替代弹层显示。
    /// Changed/Completed 仍是候选事件，作品确认由宿主负责。
    pub fn set_inline_palette(&mut self, inline: bool) {
        if self.model.inline_palette != inline {
            self.model.inline_palette = inline;
            self.model.open = false;
            self.gesture = GestureState::Idle;
            self.hovered = None;
            self.update_popup_bounds();
            self.model.dirty = true;
            self.model.layout_dirty = true;
        }
    }

    pub fn inline_palette(&self) -> bool {
        self.model.inline_palette
    }

    pub(super) fn palette_visible(&self) -> bool {
        self.model.inline_palette || self.model.open
    }

    /// 静默切换弹层；仅可用且非内联模式可打开，变化时退役字段租约并清理拖动和悬停。
    pub fn set_open(&mut self, open: bool) {
        let open = open && self.model.enabled && !self.model.inline_palette;
        if self.model.open != open {
            self.model.open = open;
            self.gesture = GestureState::Idle;
            self.hover_delay = 0.;
            for field in &mut self.children.fields {
                field.retire_text_edit_session(true);
            }
            self.children.hex_field.retire_text_edit_session(true);
            self.children.format_select.set_open(false);
            self.sync_fields(None);
            self.model.layout_dirty = true;
            self.hovered = None;
            self.update_popup_bounds();
            self.model.dirty = true;
        }
    }

    pub fn popup_bounds(&self) -> Option<Rect> {
        self.is_popup_visible()
            .then_some(self.geometry.popup_bounds)
    }

    /// 更新弹层可用区域，变化时重新计算浮层位置。
    pub fn set_available_bounds(&mut self, bounds: Rect) {
        if self.geometry.available_bounds != Some(bounds) {
            self.geometry.available_bounds = Some(bounds);
            self.update_popup_bounds();
        }
    }

    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &ColorPickerStyle {
        &self.style
    }

    theme_style_setter!(ColorPickerStyle, model);

    /// 取得完整可变样式并退出主题与声明式样式管理；访问即请求布局与绘制，即使调用方不改值。
    pub fn style_mut(&mut self) -> &mut ColorPickerStyle {
        self.model.theme_managed = false;
        self.model.declarative_managed = false;
        self.model.dirty = true;
        self.model.layout_dirty = true;
        &mut self.style
    }

    pub(super) fn apply_resolved_style(&mut self, style: ColorPickerStyle) {
        if self.style == style {
            return;
        }
        self.model.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.model.dirty = true;
    }

    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: ColorPickerStyle) {
        self.model.theme_managed = false;
        self.model.declarative_managed = true;
        self.apply_resolved_style(style);
    }

    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.model.declarative_managed
    }

    pub(super) fn sync_format_selection(&mut self) -> WidgetUpdate {
        let index = self.children.format_select.selected().unwrap_or(0);
        let format = match index {
            1 => ColorFormat::Rgb,
            2 => ColorFormat::Hsb,
            _ => ColorFormat::Hex,
        };
        if format == self.model.format {
            return WidgetUpdate::default();
        }
        self.set_format(format);
        WidgetUpdate::default().with_action(
            UiAction::new(self.id, UiActionKind::SelectionChanged)
                .with_value(UiActionValue::Index(index)),
        )
    }

    pub fn picker_value(&self) -> Option<&ColorPickerValue> {
        self.model.picker_value.as_ref()
    }

    pub fn css_value(&self) -> String {
        self.model
            .picker_value
            .as_ref()
            .map(ColorPickerValue::to_css)
            .unwrap_or_default()
    }

    /// 解析 CSS 纯色／渐变并沿规范值入口静默设置；非法文本或模式不匹配返回错误。
    pub fn set_css_value(&mut self, text: &str) -> Result<(), String> {
        let value = ColorPickerValue::parse_css(text)?;
        if self.set_picker_value(value) {
            Ok(())
        } else {
            Err("color value is invalid or unavailable in this mode".into())
        }
    }

    /// 只校验并归一化候选值，不修改控件；拒绝非法渐变或模式冲突，禁用 Alpha 时去除透明度。
    pub fn normalize_picker_value(
        &self,
        mut value: Option<ColorPickerValue>,
    ) -> Result<Option<ColorPickerValue>, String> {
        if value.as_ref().is_some_and(|v| {
            !v.is_valid()
                || matches!(
                    (self.model.mode, v),
                    (ColorPickerMode::Single, ColorPickerValue::Gradient { .. })
                        | (ColorPickerMode::Gradient, ColorPickerValue::Single(_))
                )
        }) {
            return Err("color value is invalid or unavailable in this mode".into());
        }
        if !self.model.show_alpha
            && let Some(v) = &mut value
        {
            let opaque = |c: &mut Color32| {
                let [r, g, b, _] = c.to_rgba();
                *c = Color32::from_rgb(r, g, b);
            };
            match v {
                ColorPickerValue::Single(c) => opaque(c),
                ColorPickerValue::Gradient { stops, .. } => {
                    for stop in stops {
                        opaque(&mut stop.color);
                    }
                }
            }
        }
        Ok(value)
    }

    /// 静默接收有效规范值；保持等价绑定回显的精度，实际替换时重置活动色标并同步字段。
    pub fn set_picker_value(&mut self, value: Option<ColorPickerValue>) -> bool {
        let Ok(value) = self.normalize_picker_value(value) else {
            return false;
        };
        if self.model.picker_value == value {
            return true;
        }
        // 旧接口与规范绑定的回显均保留低于一个字节精度的色相／Alpha。
        if value
            .as_ref()
            .is_some_and(|v| v.to_css() == self.css_value())
        {
            return true;
        }
        let was_gradient = self.is_gradient();
        self.model.picker_value = value;
        self.model.active_stop = 0;
        self.load_active_color();
        if !self.model.show_alpha {
            self.model.alpha = 1.;
        }
        self.sync_fields(None);
        self.model.dirty = true;
        if was_gradient != self.is_gradient() {
            self.update_popup_bounds();
            self.model.layout_dirty |= self.model.inline_palette;
        }
        true
    }

    /// 返回当前模式配置。
    pub fn mode(&self) -> ColorPickerMode {
        self.model.mode
    }

    /// 静默切换纯色／渐变能力，必要时恢复对应缓存值并更新弹层布局。
    pub fn set_mode(&mut self, mode: ColorPickerMode) {
        if self.model.mode != mode {
            self.model.mode = mode;
            if mode != ColorPickerMode::Both {
                self.select_gradient(mode == ColorPickerMode::Gradient);
            }
            self.update_popup_bounds();
            self.model.layout_dirty |= self.model.inline_palette;
            self.model.dirty = true;
        }
    }

    /// 设置是否允许纯色与渐变切换，通过 set_mode 复用状态转换。
    pub fn set_allow_gradient(&mut self, allow: bool) {
        self.set_mode(if allow {
            ColorPickerMode::Both
        } else {
            ColorPickerMode::Single
        });
    }

    /// 返回当前尺寸等级。
    pub fn size(&self) -> ColorPickerSize {
        self.model.size
    }

    /// 静默应用触发器高度、色块、圆角与字号预设，变化时请求布局。
    pub fn set_size(&mut self, size: ColorPickerSize) {
        if self.model.size != size {
            self.model.size = size;
            self.style.trigger_size.y = match size {
                ColorPickerSize::Small => 24.,
                ColorPickerSize::Middle => 32.,
                ColorPickerSize::Large => 40.,
            };
            self.style.swatch_size = self.style.trigger_size.y - 8.;
            self.style.trigger_corner_radii = CornerRadii::same(match size {
                ColorPickerSize::Small => 4.,
                ColorPickerSize::Middle => 6.,
                ColorPickerSize::Large => 8.,
            });
            self.style.font_size = if size == ColorPickerSize::Large {
                16.
            } else {
                14.
            };
            self.model.dirty = true;
            self.model.layout_dirty = true;
        }
    }

    pub fn trigger(&self) -> ColorPickerTrigger {
        self.model.trigger
    }

    /// 设置弹层以点击或悬停触发，不立即打开。
    pub fn set_trigger(&mut self, trigger: ColorPickerTrigger) {
        self.model.trigger = trigger;
    }

    pub fn placement(&self) -> ColorPickerPlacement {
        self.model.placement
    }

    /// 设置浮层首选位置并在变化时重新定位。
    pub fn set_placement(&mut self, placement: ColorPickerPlacement) {
        if self.model.placement != placement {
            self.model.placement = placement;
            self.update_popup_bounds();
            self.model.dirty = true;
        }
    }

    pub fn arrow(&self) -> bool {
        self.model.arrow
    }

    /// 设置弹层箭头是否显示，仅请求绘制。
    pub fn set_arrow(&mut self, arrow: bool) {
        if self.model.arrow != arrow {
            self.model.arrow = arrow;
            self.model.dirty = true;
        }
    }

    pub fn disabled_format(&self) -> bool {
        self.model.disabled_format
    }

    /// 禁止或恢复格式切换；禁用时关闭格式子弹层，并更新字段布局。
    pub fn set_disabled_format(&mut self, disabled: bool) {
        if self.model.disabled_format != disabled {
            self.model.disabled_format = disabled;
            if disabled {
                self.children.format_select.set_open(false);
            }
            self.update_sub_bounds();
            self.model.layout_dirty = true;
            self.model.dirty = true;
        }
    }

    /// 限额裁剪分组及预设数量，替换平铺预设并同步展开状态与布局。
    pub fn set_preset_groups(&mut self, mut groups: Vec<ColorPresetGroup>) {
        groups.truncate(16);
        let mut remaining = 256;
        for g in &mut groups {
            g.label = g.label.chars().take(128).collect();
            g.colors.truncate(remaining);
            remaining -= g.colors.len();
        }
        self.model.presets = groups
            .iter()
            .flat_map(|g| g.colors.iter().copied())
            .collect();
        self.geometry.preset_bounds.resize(
            self.model.presets.len(),
            Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
        );
        self.model.group_open = groups.iter().map(|g| g.default_open).collect();
        self.geometry.group_bounds = vec![Rect::from_min_max(Vec2::ZERO, Vec2::ZERO); groups.len()];
        self.model.groups = groups;
        self.update_popup_bounds();
        self.model.layout_dirty |= self.model.inline_palette;
        self.model.dirty = true;
    }

    pub fn preset_groups(&self) -> &[ColorPresetGroup] {
        &self.model.groups
    }

    pub fn active_stop(&self) -> usize {
        self.model.active_stop
    }

    /// 仅在有效渐变色标索引内静默切换活动项，并同步 HSVA 与字段。
    pub fn set_active_stop(&mut self, index: usize) -> bool {
        if let Some(ColorPickerValue::Gradient { stops, .. }) = &self.model.picker_value
            && index < stops.len()
        {
            self.model.active_stop = index;
            self.load_active_color();
            self.sync_fields(None);
            self.model.dirty = true;
            return true;
        }
        false
    }

    /// 在 0..1 的有限位置插入插值色标；仅渐变且少于 16 个色标时成功。
    pub fn add_stop(&mut self, position: f32) -> bool {
        if !position.is_finite() || !(0.0..=1.).contains(&position) {
            return false;
        }
        if let Some(ColorPickerValue::Gradient { stops, .. }) = &mut self.model.picker_value {
            if stops.len() >= 16 {
                return false;
            }
            let color = sample_stops(stops, position);
            let index = stops.partition_point(|s| s.position <= position);
            stops.insert(index, ColorStop { position, color });
            self.model.active_stop = index;
            self.load_active_color();
            self.sync_fields(None);
            self.model.dirty = true;
            return true;
        }
        false
    }

    /// 渐变至少保留两个色标；成功移除后修正活动索引并同步字段。
    pub fn remove_active_stop(&mut self) -> bool {
        if let Some(ColorPickerValue::Gradient { stops, .. }) = &mut self.model.picker_value {
            if stops.len() <= 2 {
                return false;
            }
            stops.remove(self.model.active_stop);
            self.model.active_stop = self.model.active_stop.min(stops.len() - 1);
            self.load_active_color();
            self.sync_fields(None);
            self.model.dirty = true;
            return true;
        }
        false
    }

    pub(super) fn is_gradient(&self) -> bool {
        matches!(
            self.model.picker_value,
            Some(ColorPickerValue::Gradient { .. })
        )
    }

    pub(super) fn select_gradient(&mut self, gradient: bool) {
        if self.is_gradient() == gradient {
            return;
        }
        let color = self.color();
        match &self.model.picker_value {
            Some(ColorPickerValue::Single(c)) => self.model.cached_single = Some(*c),
            Some(v @ ColorPickerValue::Gradient { .. }) => {
                self.model.cached_gradient = Some(v.clone())
            }
            None => {}
        }
        self.model.picker_value = Some(if gradient {
            self.model
                .cached_gradient
                .clone()
                .unwrap_or_else(|| ColorPickerValue::Gradient {
                    angle: 90.,
                    stops: vec![
                        ColorStop::new(0., color),
                        ColorStop::new(1., Color32::from_rgb(255, 255, 255)),
                    ],
                })
        } else {
            ColorPickerValue::Single(self.model.cached_single.unwrap_or(color))
        });
        self.model.active_stop = 0;
        self.load_active_color();
        self.sync_fields(None);
        self.update_popup_bounds();
        self.model.dirty = true;
        self.model.layout_dirty |= self.model.inline_palette;
    }

    pub(super) fn load_active_color(&mut self) {
        let color = match &self.model.picker_value {
            None => None,
            Some(ColorPickerValue::Single(c)) => Some(*c),
            Some(ColorPickerValue::Gradient { stops, .. }) => {
                stops.get(self.model.active_stop).map(|s| s.color)
            }
        };
        self.model.value = color;
        if let Some(c) = color {
            let (h, s, v, a) = color32_to_hsva(c);
            if s > 0. && v > 0. {
                self.model.hue = h;
            }
            if v > 0. {
                self.model.saturation = s;
            }
            self.model.brightness = v;
            self.model.alpha = a;
        }
    }

    pub(super) fn store_active_color(&mut self) {
        let Some(color) = self.model.value else {
            return;
        };
        match &mut self.model.picker_value {
            Some(ColorPickerValue::Gradient { stops, .. }) => {
                if let Some(stop) = stops.get_mut(self.model.active_stop) {
                    stop.color = color;
                }
            }
            _ => self.model.picker_value = Some(ColorPickerValue::Single(color)),
        }
    }

    /// 保存规范值、活动色标和高精度 HSVA，作为当前编辑段的取消基线。
    pub(super) fn begin_edit(&mut self) {
        self.model.baseline = self.model.picker_value.clone();
        self.model.baseline_stop = self.model.active_stop;
        self.model.baseline_hsva = [
            self.model.hue,
            self.model.saturation,
            self.model.brightness,
            self.model.alpha,
        ];
    }

    /// 接受宿主权威值替换，不确认或回滚旧草稿。
    /// 绑定回显不得调用此方法。
    pub fn retire_edit_candidate(&mut self) {
        self.gesture = GestureState::Idle;
        self.children.hex_field.retire_text_edit_session(true);
        for field in &mut self.children.fields {
            field.retire_text_edit_session(true);
        }
        self.begin_edit();
        self.sync_fields(None);
    }

    pub fn has_unconfirmed_edit(&self) -> bool {
        self.gesture.is_editing()
    }

    /// 将活动编辑段恢复至基线，退役字段租约并清理错误，返回 EditCancelled 动作；无编辑时无操作。
    pub fn cancel_edit(&mut self) -> WidgetUpdate {
        if !self.gesture.is_editing() {
            self.gesture = GestureState::Idle;
            return WidgetUpdate::default();
        }
        self.gesture = GestureState::Idle;
        self.model.picker_value = self.model.baseline.clone();
        self.model.active_stop = self.model.baseline_stop;
        self.load_active_color();
        [
            self.model.hue,
            self.model.saturation,
            self.model.brightness,
            self.model.alpha,
        ] = self.model.baseline_hsva;
        self.children.hex_field.retire_text_edit_session(true);
        self.children.hex_field.clear_error();
        for field in &mut self.children.fields {
            field.retire_text_edit_session(true);
            field.clear_error();
        }
        self.sync_fields(None);
        self.model.dirty = true;
        WidgetUpdate::default().with_action(
            UiAction::new(self.id, UiActionKind::EditCancelled).with_value(self.action_value(None)),
        )
    }

    pub(super) fn action_value(&self, source: Option<UiColorSource>) -> UiActionValue {
        match &self.model.picker_value {
            Some(ColorPickerValue::Single(c)) => UiActionValue::Color {
                rgba: c.to_rgba(),
                source,
            },
            _ => UiActionValue::Text(self.css_value()),
        }
    }

    pub(super) fn baseline_action(&self) -> UiActionValue {
        match &self.model.baseline {
            Some(ColorPickerValue::Single(c)) => UiActionValue::Color {
                rgba: c.to_rgba(),
                source: None,
            },
            Some(v) => UiActionValue::Text(v.to_css()),
            None => UiActionValue::Text(String::new()),
        }
    }

    /// 生成当前颜色的完成与编辑确认回执，不写入宿主作品。
    pub(super) fn complete_update(&self) -> WidgetUpdate {
        WidgetUpdate::default()
            .with_action(
                UiAction::new(self.id, UiActionKind::Completed).with_value(self.action_value(None)),
            )
            .with_action(
                UiAction::new(self.id, UiActionKind::EditConfirmed)
                    .with_value(self.action_value(None)),
            )
    }

    pub(super) fn field_count(&self) -> usize {
        if self.model.format == ColorFormat::Hex {
            1
        } else {
            3
        }
    }

    pub(super) fn active_field_indices(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.field_count()).collect();
        if self.model.show_alpha {
            v.push(3);
        }
        if self.is_gradient() {
            v.extend([4, 5]);
        }
        v
    }

    pub(super) fn field(&self, index: usize) -> &ColorField {
        if index == 0 && self.model.format == ColorFormat::Hex {
            &self.children.hex_field
        } else {
            &self.children.fields[index]
        }
    }

    pub(super) fn field_mut(&mut self, index: usize) -> &mut ColorField {
        if index == 0 && self.model.format == ColorFormat::Hex {
            &mut self.children.hex_field
        } else {
            &mut self.children.fields[index]
        }
    }

    pub(super) fn sync_fields(&mut self, skip: Option<usize>) {
        let [r, g, b, _] = self.color().to_rgba();
        if self.model.format == ColorFormat::Hex && skip != Some(0) {
            let text = color_to_hex(self.color(), false)
                .trim_start_matches('#')
                .to_owned();
            self.children.hex_field.set_text_silent(&text);
            self.children.hex_field.clear_error();
        }
        let channels = if self.model.format == ColorFormat::Hsb {
            [
                self.model.hue as f64 * 360.,
                self.model.saturation as f64 * 100.,
                self.model.brightness as f64 * 100.,
            ]
        } else {
            [r as f64, g as f64, b as f64]
        };
        let mut values = [
            channels[0],
            channels[1],
            channels[2],
            self.model.alpha as f64 * 100.,
            0.,
            0.,
        ];
        if let Some(ColorPickerValue::Gradient { angle, stops }) = &self.model.picker_value {
            values[4] = *angle as f64;
            values[5] = stops[self.model.active_stop].position as f64 * 100.;
        }
        for (i, value) in values.into_iter().enumerate() {
            self.children.fields[i].set_suffix(match i {
                1 | 2 if self.model.format == ColorFormat::Hsb => "%",
                3 | 5 => "%",
                4 => "°",
                _ => "",
            });
            if skip != Some(i) {
                let max = match i {
                    0 if self.model.format == ColorFormat::Hsb => 360.,
                    0..=2 if self.model.format != ColorFormat::Hsb => 255.,
                    4 => 360.,
                    _ => 100.,
                };
                self.children.fields[i].set_number(value, max);
                self.children.fields[i].clear_error();
            }
        }
    }

    pub(super) fn apply_field(&mut self, index: usize) -> bool {
        let text = self.field(index).text().trim();
        let number = self
            .field(index)
            .numeric_value()
            .map(|v| v as f32)
            .filter(|v| v.is_finite());
        let numeric = || number;
        match index {
            0 if self.model.format == ColorFormat::Hex => {
                let Ok(c) = value::parse_color(&format!("#{}", text.trim_start_matches('#')))
                else {
                    return false;
                };
                let (h, s, v, _) = color32_to_hsva(c);
                if s > 0. && v > 0. {
                    self.model.hue = h;
                }
                self.model.saturation = s;
                self.model.brightness = v;
            }
            0..=2 if self.model.format == ColorFormat::Rgb => {
                let Some(v) = numeric().filter(|v| (0.0..=255.).contains(v)) else {
                    return false;
                };
                let mut c = self.color().to_rgba();
                c[index] = v.round() as u8;
                let (h, s, b, _) =
                    color32_to_hsva(Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]));
                if s > 0. && b > 0. {
                    self.model.hue = h;
                }
                self.model.saturation = s;
                self.model.brightness = b;
            }
            0..=2 => {
                let max = if index == 0 { 360. } else { 100. };
                let Some(v) = numeric().filter(|v| (0.0..=max).contains(v)) else {
                    return false;
                };
                match index {
                    0 => self.model.hue = v / 360.,
                    1 => self.model.saturation = v / 100.,
                    _ => self.model.brightness = v / 100.,
                }
            }
            3 => {
                let Some(v) = numeric().filter(|v| (0.0..=100.).contains(v)) else {
                    return false;
                };
                self.model.alpha = v / 100.;
            }
            4 => {
                let Some(v) = numeric() else { return false };
                if let Some(ColorPickerValue::Gradient { angle, .. }) =
                    &mut self.model.picker_value
                {
                    *angle = v.rem_euclid(360.);
                }
            }
            5 => {
                let Some(v) = numeric().filter(|v| (0.0..=100.).contains(v)) else {
                    return false;
                };
                self.move_stop(v / 100.);
            }
            _ => return false,
        }
        if index < 4 {
            self.sync_value_from_hsva();
        }
        self.model.dirty = true;
        true
    }

    /// 将活动色标位置夹紧到 0..1 后重新排序，保留活动色标身份并同步字段。
    pub(super) fn move_stop(&mut self, position: f32) {
        if let Some(ColorPickerValue::Gradient { stops, .. }) = &mut self.model.picker_value {
            stops[self.model.active_stop].position = position.clamp(0., 1.);
            let active = stops.remove(self.model.active_stop);
            let i = stops.partition_point(|s| s.position <= active.position);
            stops.insert(i, active);
            self.model.active_stop = i;
        }
        self.sync_fields(self.gesture.editing_field());
        self.model.dirty = true;
    }

    /// 验证并应用当前字段；无效输入取消编辑并显示错误，有效输入返回完成回执。
    pub(super) fn finish_field(&mut self) -> WidgetUpdate {
        let Some(index) = self.gesture.editing_field() else {
            return WidgetUpdate::default();
        };
        if !self.apply_field(index) {
            let update = self.cancel_edit();
            self.field_mut(index).set_error("无效颜色数值，已恢复");
            return update;
        }
        self.gesture = GestureState::Idle;
        self.sync_fields(None);
        self.complete_update()
    }

    /// 按来源字段顺序转换标准编辑回执，保留开始、更新、确认和取消的编辑段边界。
    pub(super) fn child_edited(&mut self, source: WidgetId) -> WidgetUpdate {
        let Some(i) = self
            .active_field_indices()
            .into_iter()
            .find(|i| self.field(*i).id() == source)
        else {
            return WidgetUpdate::default();
        };
        let receipts = self.field_mut(i).take_receipts();
        let mut update = WidgetUpdate::default();
        for receipt in receipts {
            match receipt.kind {
                UiActionKind::EditStarted if self.gesture.editing_field().is_none() => {
                    self.begin_edit();
                    self.gesture = GestureState::EditingField(i);
                    update.actions.push(
                        UiAction::new(self.id, UiActionKind::EditStarted)
                            .with_value(self.baseline_action()),
                    );
                }
                UiActionKind::ValueChanged
                | UiActionKind::Incremented
                | UiActionKind::Decremented => {
                    if self.gesture.editing_field().is_none() {
                        self.begin_edit();
                        self.gesture = GestureState::EditingField(i);
                        update.actions.push(
                            UiAction::new(self.id, UiActionKind::EditStarted)
                                .with_value(self.baseline_action()),
                        );
                    }
                    let before = self.css_value();
                    if self.apply_field(i) {
                        self.field_mut(i).clear_error();
                        if before != self.css_value() {
                            update.actions.push(
                                UiAction::new(self.id, UiActionKind::ValueChanged)
                                    .with_value(self.action_value(None)),
                            );
                        }
                    } else {
                        self.field_mut(i).set_error("无效颜色数值");
                    }
                }
                UiActionKind::EditConfirmed => update.actions.extend(self.finish_field().actions),
                UiActionKind::Submitted if self.field(i).numeric_value().is_none() => {
                    update.actions.extend(self.finish_field().actions);
                }
                UiActionKind::EditCancelled => update.actions.extend(self.cancel_edit().actions),
                _ => {}
            }
        }
        update
    }

    pub(super) fn formatted_value(&self) -> String {
        if let Some(ColorPickerValue::Gradient { stops, .. }) = &self.model.picker_value {
            return format!("渐变 · {} 色标", stops.len());
        }
        let Some(color) = self.model.value else {
            return "未选择".to_string();
        };
        match self.model.format {
            ColorFormat::Hex => color_to_hex(color, self.model.show_alpha),
            ColorFormat::Rgb => {
                let [r, g, b, a] = color.to_rgba();
                if self.model.show_alpha && a < 255 {
                    format!("rgba({r}, {g}, {b}, {:.2})", a as f32 / 255.0)
                } else {
                    format!("rgb({r}, {g}, {b})")
                }
            }
            ColorFormat::Hsb => format!(
                "hsb({:.0}, {:.0}%, {:.0}%)",
                self.model.hue * 360.0,
                self.model.saturation * 100.0,
                self.model.brightness * 100.0
            ),
        }
    }

    pub(super) fn trigger_label(&self, width: f32) -> String {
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

fn sample_stops(stops: &[ColorStop], position: f32) -> Color32 {
    let Some(first) = stops.first() else {
        return Color32::transparent();
    };
    if position <= first.position {
        return first.color;
    }
    for pair in stops.windows(2) {
        if position <= pair[1].position {
            let t = ((position - pair[0].position)
                / (pair[1].position - pair[0].position).max(f32::EPSILON))
            .clamp(0., 1.);
            let a = pair[0].color.to_rgba();
            let b = pair[1].color.to_rgba();
            let mut out = [0; 4];
            for i in 0..4 {
                out[i] = (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8;
            }
            return Color32::from_rgba_unmultiplied(out[0], out[1], out[2], out[3]);
        }
    }
    stops.last().map_or(first.color, |stop| stop.color)
}

pub(super) fn color_to_hex(color: Color32, include_alpha: bool) -> String {
    let [r, g, b, a] = color.to_rgba();
    if include_alpha && a < 255 {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}")
    }
}

pub(super) fn hsva_to_color32(h: f32, s: f32, v: f32, a: f32) -> Color32 {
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

pub(super) fn color32_to_hsva(color: Color32) -> (f32, f32, f32, f32) {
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
