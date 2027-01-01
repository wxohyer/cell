//! 精简的单值下拉选择器。
//!
//! 核心负责稳定选项、单选、分组、滚动、搜索、清除和禁用状态；多选、标签与虚拟列表可以在
//! `SelectOption` 和弹层协议之上扩展，不进入当前最小契约。

use crate::geometry::rect_contains;
use std::borrow::Cow;
use std::collections::BTreeMap;

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind, UiActionValue, UiSelectionKey,
    widget::{
        EventState, SemanticsRole, TextEditState, Widget, WidgetId, WidgetInvalidation,
        WidgetSemantics, WidgetUpdate, estimate_text_size,
    },
};
use crate::{
    frame::Shadow,
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

mod methods;
mod popup_render;
mod widget_impl;
use widget_impl::option_semantic_ids;

pub(crate) use popup_render::render_select_popup;
use popup_render::{draw_centered, group_icon_rect};

/// Select 的一条稳定选项。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectOption {
    value: String,
    label: String,
    group: Option<String>,
    marker: Option<super::ThemedMarker>,
    disabled: bool,
}

impl SelectOption {
    /// 分别保存稳定 value 与显示 label；初始启用，翻译标签不影响值身份。
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            group: None,
            marker: None,
            disabled: false,
        }
    }

    /// 兼容构造入口，同一字符串同时作为稳定值与显示标签。
    pub fn from_label(label: impl Into<String>) -> Self {
        let label = label.into();
        Self::new(label.clone(), label)
    }

    /// 在选项和选中值文字前显示辅助色标，不影响值、分组或检索。
    pub fn with_marker(mut self, marker: super::ThemedMarker) -> Self {
        self.marker = Some(marker);
        self
    }

    pub fn marker(&self) -> Option<super::ThemedMarker> {
        self.marker
    }

    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 按稳定分组 key 归类，保持选项原有值与下标。
    pub fn with_group(mut self, key: impl Into<String>) -> Self {
        self.group = Some(key.into());
        self
    }

    /// 取得分组 key，未分组的选项返回 None。
    pub fn group(&self) -> Option<&str> {
        self.group.as_deref()
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    /// 返回原始显示标签。
    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn is_disabled(&self) -> bool {
        self.disabled
    }
}

/// 可折叠分组的稳定 key、显示标签与首次展开状态。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectGroup {
    key: String,
    label: String,
    icon: Option<cell_icons::IconRef>,
    initially_expanded: bool,
}

impl SelectGroup {
    /// 新分组默认折叠，显示标签可独立于 key 翻译。
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            icon: None,
            initially_expanded: false,
        }
    }

    /// 为组头设置与文字并排的设备或类别图标。
    pub fn with_icon_ref(mut self, icon: cell_icons::IconRef) -> Self {
        self.icon = Some(icon);
        self
    }

    /// 设置首次登记时的展开状态。
    pub fn with_initially_expanded(mut self, expanded: bool) -> Self {
        self.initially_expanded = expanded;
        self
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn label(&self) -> &str {
        &self.label
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SelectRow {
    Group(usize),
    Option(usize),
}

#[derive(Clone, Copy, Debug)]
struct SelectGroupState {
    semantic_id: WidgetId,
    expanded: bool,
}

/// 单次选择框交互产生的开关、选值或清空结果，不拥有持久选择。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SelectEvent {
    #[default]
    None,
    Opened,
    Closed,
    Changed(usize),
    Cleared,
}

/// 拥有稳定选项集合、当前选择及弹层交互状态的单选框；选项语义身份独立于翻译标签。
#[derive(Clone, Debug)]
pub struct Select {
    id: WidgetId,
    field_label: Option<crate::semantics::FieldLabel>,
    field_bounds: Rect,
    popup_bounds: Rect,
    clear_bounds: Rect,
    rows: Vec<SelectRow>,
    row_bounds: Vec<(SelectRow, Rect)>,
    available_bounds: Option<Rect>,
    style: SelectStyle,
    placeholder_override: Option<String>,
    options: Vec<SelectOption>,
    option_semantic_ids: Vec<WidgetId>,
    groups: Vec<SelectGroup>,
    group_states: Vec<SelectGroupState>,
    selected: Option<usize>,
    multiple: bool,
    selected_indices: Vec<usize>,
    open: bool,
    enabled: bool,
    allow_clear: bool,
    show_search: bool,
    show_selected_group_icon: bool,
    search_query: String,
    search_preedit: String,
    popup_row_limit: Option<usize>,
    first_visible_row: usize,
    visible_rows: usize,
    popup_scrollbar_dragging: bool,
    highlighted: Option<SelectRow>,
    hovered: Option<SelectRow>,
    pointer_down: bool,
    focused: bool,
    focus_visible: bool,
    theme_style: Option<fn(&crate::Theme, &mut SelectStyle)>,
    theme_managed: bool,
    marker_mode: crate::ThemeMode,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
    /// 选项或分组集合被替换的次数，用于校验弹层内容宽度缓存。
    content_revision: u64,
    popup_width_cache: Option<PopupContentWidthCache>,
}

/// 弹层内容宽度的派生缓存及其全部输入；任一输入变化即重新测量。
#[derive(Clone, Debug)]
struct PopupContentWidthCache {
    content_revision: u64,
    rows: Vec<SelectRow>,
    scrollable: bool,
    multiple: bool,
    font_size: f32,
    option_height: f32,
    popup_padding_x: f32,
    option_padding_x: f32,
    empty_text: String,
    stamp: crate::font::MeasurementStamp,
    width: f32,
}

// 仅当同一 key 在旧列表和新列表中各有唯一所有者时保留 ID。
// 重复 key 无法可靠映射身份；列表变化时这些行分配新 ID，
// 避免旧的排队辅助操作激活另一条同 key 选项。
impl Default for Select {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

/// 选择框字段、弹层和选项的外观与文案配置，不持有选中值。
#[derive(Clone, Debug, PartialEq)]
pub struct SelectStyle {
    pub size: Vec2,
    pub padding: Vec2,
    pub action_width: f32,
    pub font_size: f32,
    pub placeholder: String,
    pub empty_text: String,
    pub background: Color32,
    pub disabled_background: Color32,
    pub border: Color32,
    pub focus_border: Color32,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub text_color: Color32,
    pub placeholder_color: Color32,
    pub disabled_text_color: Color32,
    pub icon_color: Color32,
    pub accent_color: Color32,
    pub popup_width: f32,
    pub popup_gap: f32,
    pub popup_padding: Vec2,
    pub popup_background: Color32,
    pub popup_border: Color32,
    pub popup_corner_radii: CornerRadii,
    pub popup_shadow: Shadow,
    pub option_height: f32,
    pub option_padding: Vec2,
    pub option_corner_radii: CornerRadii,
    pub hover_background: Color32,
    pub selected_background: Color32,
}

impl SelectStyle {
    /// 从当前主题及给定角色生成样式快照；本方法不注册持续主题订阅。
    pub fn from_theme(theme: &Theme) -> Self {
        let [mr, mg, mb, _] = theme.palette.muted.to_rgba();
        let [ar, ag, ab, _] = theme.palette.accent.to_rgba();
        Self {
            size: Vec2::new(220.0, theme.metrics.control_height),
            padding: Vec2::new(11.0, 0.0),
            action_width: 28.0,
            font_size: 13.0,
            placeholder: crate::locale::current_text(crate::UiTextKey::SelectPlaceholder),
            empty_text: crate::locale::current_text(crate::UiTextKey::EmptyData),
            background: theme.palette.field,
            disabled_background: theme.palette.surface,
            border: theme.palette.border,
            focus_border: theme.palette.accent,
            border_width: 1.0,
            corner_radii: CornerRadii::same(theme.metrics.corner_radius),
            text_color: theme.palette.text,
            placeholder_color: theme.palette.muted,
            disabled_text_color: Color32::from_rgba_unmultiplied(mr, mg, mb, 120),
            icon_color: theme.palette.muted,
            accent_color: theme.palette.accent,
            popup_width: 0.0,
            popup_gap: 4.0,
            popup_padding: Vec2::new(4.0, 4.0),
            popup_background: theme.palette.elevated,
            popup_border: theme.palette.border,
            popup_corner_radii: CornerRadii::same(theme.metrics.overlay_corner_radius),
            popup_shadow: theme.shadow(crate::ShadowLevel::Popup),
            option_height: 32.0,
            option_padding: Vec2::new(8.0, 0.0),
            option_corner_radii: CornerRadii::same(5.0),
            hover_background: Color32::from_rgba_unmultiplied(ar, ag, ab, 24),
            selected_background: Color32::from_rgba_unmultiplied(ar, ag, ab, 38),
        }
    }
}

impl Default for SelectStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl SelectStyle {
    /// 比较会影响测量或排列的样式字段，供调用方区分 Layout 与 Paint 失效。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.size == other.size
            && self.padding == other.padding
            && self.action_width == other.action_width
            && self.font_size == other.font_size
            && self.placeholder == other.placeholder
            && self.empty_text == other.empty_text
            && self.border_width == other.border_width
            && self.corner_radii == other.corner_radii
            && self.popup_width == other.popup_width
            && self.popup_gap == other.popup_gap
            && self.popup_padding == other.popup_padding
            && self.popup_corner_radii == other.popup_corner_radii
            && self.option_height == other.option_height
            && self.option_padding == other.option_padding
            && self.option_corner_radii == other.option_corner_radii
    }
}

#[cfg(test)]
#[path = "select_tests.rs"]
mod tests;
