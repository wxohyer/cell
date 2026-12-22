//! 精简的单值下拉选择器。
//!
//! 核心负责稳定选项、单选、分组、滚动、搜索、清除和禁用状态；多选、标签与虚拟列表可以在
//! `SelectOption` 和弹层协议之上扩展，不进入当前最小契约。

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
}

// 仅当同一 key 在旧列表和新列表中各有唯一所有者时保留 ID。
// 重复 key 无法可靠映射身份；列表变化时这些行分配新 ID，
// 避免旧的排队辅助操作激活另一条同 key 选项。
fn option_semantic_ids(
    owner: WidgetId,
    options: &[SelectOption],
    previous: Option<(&[SelectOption], &[WidgetId])>,
) -> Vec<WidgetId> {
    if let Some((old, ids)) = previous
        && old == options
    {
        return ids.to_vec();
    }
    let mut old = BTreeMap::<&str, Vec<WidgetId>>::new();
    if let Some((options, ids)) = previous {
        for (o, id) in options.iter().zip(ids) {
            old.entry(&o.value).or_default().push(*id);
        }
    }
    let mut counts = BTreeMap::<&str, usize>::new();
    for o in options {
        *counts.entry(&o.value).or_default() += 1;
    }
    options
        .iter()
        .map(|o| {
            if counts[o.value.as_str()] == 1
                && let Some(ids) = old.get(o.value.as_str()).filter(|ids| ids.len() == 1)
            {
                return ids[0];
            }
            crate::virtual_semantics_id(owner, &format!("option:{}", Uuid::new_v4()))
        })
        .collect()
}

impl Default for Select {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl Select {
    /// AX 虚拟行与有界 Inspector 观察均从此保留选项派生选择身份和状态，
    /// 不通过翻译后的标签映射。
    fn semantics_option(&self, index: usize) -> (&SelectOption, bool, bool) {
        let option = &self.options[index];
        (
            option,
            self.enabled && !option.disabled,
            self.is_index_selected(index),
        )
    }
    /// 兼容最简字符串列表的构造入口；字符串同时作为 value 与 label。
    pub fn new(options: Vec<String>) -> Self {
        Self::themed(
            options.into_iter().map(SelectOption::from_label).collect(),
            SelectStyle::default(),
            true,
        )
    }

    /// 从显式稳定选项创建主题管理的单选框，初始无选择且弹层关闭。
    pub fn from_options(options: Vec<SelectOption>) -> Self {
        Self::themed(options, SelectStyle::default(), true)
    }

    /// 使用调用方完整拥有的显式样式构造控件，后续默认主题切换不覆盖该样式。
    pub fn with_style(style: SelectStyle) -> Self {
        Self::themed(Vec::new(), style, false)
    }

    fn themed(options: Vec<SelectOption>, style: SelectStyle, theme_managed: bool) -> Self {
        let zero = Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
        let id = Uuid::new_v4();
        let option_semantic_ids = option_semantic_ids(id, &options, None);
        Self {
            id,
            field_label: None,
            field_bounds: zero,
            popup_bounds: zero,
            clear_bounds: zero,
            rows: Vec::new(),
            row_bounds: Vec::new(),
            available_bounds: None,
            style,
            placeholder_override: None,
            options,
            option_semantic_ids,
            groups: Vec::new(),
            group_states: Vec::new(),
            selected: None,
            multiple: false,
            selected_indices: Vec::new(),
            open: false,
            enabled: true,
            allow_clear: false,
            show_search: false,
            show_selected_group_icon: false,
            search_query: String::new(),
            popup_row_limit: None,
            first_visible_row: 0,
            visible_rows: 0,
            popup_scrollbar_dragging: false,
            highlighted: None,
            hovered: None,
            pointer_down: false,
            focused: false,
            focus_visible: false,
            theme_managed,
            marker_mode: crate::ThemeMode::Dark,
            theme_style: None,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    /// 返回保留的完整选项集合，不受当前搜索过滤影响。
    pub fn options(&self) -> &[SelectOption] {
        &self.options
    }

    /// 返回按显示顺序登记的分组配置。
    pub fn option_groups(&self) -> &[SelectGroup] {
        &self.groups
    }

    /// 在选中的文字前显示所属分组的图标。未分组或没有图标时保留原字段布局。
    pub fn set_show_selected_group_icon(&mut self, show: bool) {
        if self.show_selected_group_icon != show {
            self.show_selected_group_icon = show;
            self.dirty = true;
        }
    }

    pub fn selected_group_icon(&self) -> Option<&crate::IconRef> {
        if !self.show_selected_group_icon {
            return None;
        }
        let group = self.options.get(self.selected?)?.group()?;
        self.groups
            .iter()
            .find(|item| item.key() == group)?
            .icon
            .as_ref()
    }

    fn field_icon_rect(&self) -> Option<Rect> {
        let bounds = self.field_bounds;
        let width = bounds.width() - self.style.padding.x * 2.0 - self.field_action_space();
        let size = self.style.font_size.min(bounds.height() - 4.0);
        if size <= 0.0 || width < size + 10.0 {
            return None;
        }
        let min = Vec2::new(
            bounds.min.x + self.style.padding.x,
            bounds.min.y + (bounds.height() - size) * 0.5,
        );
        Some(Rect::from_min_max(min, min + Vec2::splat(size)))
    }

    fn has_selection(&self) -> bool {
        if self.multiple {
            !self.selected_indices.is_empty()
        } else {
            self.selected.is_some()
        }
    }

    fn field_action_space(&self) -> f32 {
        self.style.action_width
            * if self.allow_clear && self.has_selection() {
                2.0
            } else {
                1.0
            }
    }

    /// 静默登记分组；同 key 保留当前展开状态。重复 key 采用首个配置。
    /// 未登记分组的选项在分组之前显示；没有可显示选项的分组省略。
    pub fn set_option_groups(&mut self, mut groups: Vec<SelectGroup>) {
        let mut keys = std::collections::BTreeSet::new();
        groups.retain(|group| keys.insert(group.key.clone()));
        if self.groups == groups {
            return;
        }
        let highlighted_id = self.highlighted.map(|row| self.row_semantic_id(row));
        let previous: BTreeMap<_, _> = self
            .groups
            .iter()
            .zip(self.group_states.iter().copied())
            .map(|(group, state)| (group.key(), state))
            .collect();
        self.group_states = groups
            .iter()
            .map(|group| {
                previous
                    .get(group.key())
                    .copied()
                    .unwrap_or_else(|| SelectGroupState {
                        semantic_id: crate::virtual_semantics_id(
                            self.id,
                            &format!("group:{}", Uuid::new_v4()),
                        ),
                        expanded: group.initially_expanded,
                    })
            })
            .collect();
        self.groups = groups;
        self.refresh_popup_rows(highlighted_id);
        self.dirty = true;
    }

    /// 以字符串同时作为 key 和标签替换选项；静默沿稳定值恢复选择并使 Layout 失效。
    pub fn set_options(&mut self, options: Vec<String>) {
        self.set_option_items(options.into_iter().map(SelectOption::from_label).collect());
    }

    /// 静默替换选项集合并协调语义 ID；仅保留仍存在且未禁用的同值选择，重新计算过滤几何并请求 Layout。
    pub fn set_option_items(&mut self, options: Vec<SelectOption>) {
        let highlighted_id = self.highlighted.map(|row| self.row_semantic_id(row));
        let selected_value = self.value().map(str::to_owned);
        let selected_values: Vec<String> = if self.multiple {
            self.selected_indices
                .iter()
                .filter_map(|&idx| self.options.get(idx).map(|o| o.value.clone()))
                .collect()
        } else {
            Vec::new()
        };
        let ids = option_semantic_ids(
            self.id,
            &options,
            Some((&self.options, &self.option_semantic_ids)),
        );
        self.options = options;
        self.option_semantic_ids = ids;
        if self.multiple {
            self.selected_indices = selected_values
                .iter()
                .filter_map(|value| {
                    self.options
                        .iter()
                        .position(|option| option.value == *value && !option.disabled)
                })
                .collect();
            self.selected_indices.sort_unstable();
            self.selected_indices.dedup();
            self.selected = self.selected_indices.first().copied();
        } else {
            self.selected = selected_value.as_deref().and_then(|value| {
                self.options
                    .iter()
                    .position(|option| option.value == value && !option.disabled)
            });
            self.selected_indices.clear();
            if let Some(index) = self.selected {
                self.selected_indices.push(index);
            }
        }
        self.refresh_popup_rows(highlighted_id);
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn value(&self) -> Option<&str> {
        self.selected
            .and_then(|index| self.options.get(index))
            .map(SelectOption::value)
    }

    /// 返回当前选项；未选择时为 None。
    pub fn selected_option(&self) -> Option<&SelectOption> {
        self.selected.and_then(|index| self.options.get(index))
    }

    /// 切换多选模式；启用时点击选项会勾选/取消并保持弹层展开。
    pub fn set_multiple(&mut self, multiple: bool) {
        if self.multiple != multiple {
            self.multiple = multiple;
            if multiple {
                self.selected_indices.clear();
                if let Some(index) = self.selected {
                    self.selected_indices.push(index);
                }
            } else {
                self.selected = self.selected_indices.first().copied();
                self.selected_indices.clear();
                if let Some(index) = self.selected {
                    self.selected_indices.push(index);
                }
            }
            self.dirty = true;
        }
    }

    pub fn is_multiple(&self) -> bool {
        self.multiple
    }

    pub fn is_index_selected(&self, index: usize) -> bool {
        if self.multiple {
            self.selected_indices.binary_search(&index).is_ok()
        } else {
            self.selected == Some(index)
        }
    }

    pub fn selected_indices(&self) -> &[usize] {
        &self.selected_indices
    }

    pub fn selected_values(&self) -> Vec<&str> {
        self.selected_indices
            .iter()
            .filter_map(|&index| self.options.get(index).map(SelectOption::value))
            .collect()
    }

    /// 按下标列表静默设置多选状态；越界或禁用项自动过滤，按序去重。
    pub fn set_selected_indices(&mut self, indices: Vec<usize>) {
        let mut next: Vec<usize> = indices
            .into_iter()
            .filter(|&index| {
                self.options
                    .get(index)
                    .is_some_and(|option| !option.disabled)
            })
            .collect();
        next.sort_unstable();
        next.dedup();
        if !self.multiple {
            next.truncate(1);
        }
        let primary = next.first().copied();
        if self.selected_indices != next || self.selected != primary {
            self.selected_indices = next;
            self.selected = primary;
            self.dirty = true;
        }
    }

    /// 按稳定选项值列表静默设置多选状态，不产生 Changed。
    pub fn set_values(&mut self, values: &[&str]) {
        let indices = values
            .iter()
            .filter_map(|&value| {
                self.options
                    .iter()
                    .position(|option| option.value == value && !option.disabled)
            })
            .collect();
        self.set_selected_indices(indices);
    }

    /// 按当前下标静默选择；越界或禁用下标视为无选择，变化只请求 Paint。
    pub fn set_selected(&mut self, index: Option<usize>) {
        let index = index.filter(|index| {
            self.options
                .get(*index)
                .is_some_and(|option| !option.disabled)
        });
        let next_vec: Vec<usize> = index.into_iter().collect();
        if self.selected != index || self.selected_indices != next_vec {
            self.selected = index;
            self.selected_indices = next_vec;
            self.dirty = true;
        }
    }

    /// 按稳定选项值静默选择；None、未知值或禁用选项清空选择，不产生 Changed。
    pub fn set_value(&mut self, value: Option<&str>) {
        let selected = value.and_then(|value| {
            self.options
                .iter()
                .position(|option| option.value == value && !option.disabled)
        });
        self.set_selected(selected);
    }

    /// 静默设置门禁；禁用时关闭弹层并清除搜索／高亮暂态，不改变已选值。
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.set_open(false);
            }
            self.dirty = true;
        }
    }

    /// 查询当前启用门禁。
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// 切换清空入口，变化只请求 Paint；不立即清除当前选择。
    pub fn set_allow_clear(&mut self, allow_clear: bool) {
        if self.allow_clear != allow_clear {
            self.allow_clear = allow_clear;
            self.dirty = true;
        }
    }

    /// 查询是否提供清空入口。
    pub fn allow_clear(&self) -> bool {
        self.allow_clear
    }

    /// 切换弹层搜索；关闭时清空查询，并刷新过滤后的候选几何。
    pub fn set_show_search(&mut self, show_search: bool) {
        if self.show_search != show_search {
            self.show_search = show_search;
            if !show_search {
                self.search_query.clear();
            }
            let highlighted_id = self.highlighted.map(|row| self.row_semantic_id(row));
            self.refresh_popup_rows(highlighted_id);
            self.dirty = true;
        }
    }

    /// 查询是否启用弹层搜索。
    pub fn show_search(&self) -> bool {
        self.show_search
    }

    /// Limit the number of rows shown at once and enable scrolling in the popup.
    pub fn set_popup_row_limit(&mut self, limit: Option<usize>) {
        let limit = limit.map(|rows| rows.max(1));
        if self.popup_row_limit != limit {
            self.popup_row_limit = limit;
            self.first_visible_row = 0;
            self.update_popup_bounds();
            self.reveal_highlight();
            self.dirty = true;
        }
    }

    pub fn popup_row_limit(&self) -> Option<usize> {
        self.popup_row_limit
    }

    /// 返回当前弹层搜索文本。
    pub fn search_query(&self) -> &str {
        &self.search_query
    }

    /// 查询当前打开状态。
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// 静默开关弹层，禁用时不能打开；打开时选定可见高亮，关闭时清空搜索与高亮并重算边界。
    pub fn set_open(&mut self, open: bool) {
        let open = open && self.enabled;
        if self.open != open {
            self.open = open;
            self.hovered = None;
            self.first_visible_row = 0;
            if open {
                self.rows = self.popup_rows();
                self.highlighted = self
                    .selected
                    .map(SelectRow::Option)
                    .filter(|&row| self.rows.contains(&row) && self.row_is_enabled(row))
                    .or_else(|| self.first_visible_enabled());
            } else {
                self.search_query.clear();
                self.rows.clear();
                self.highlighted = None;
            }
            // 关闭会清空弹层边界；重新打开时即使外围视口未变，
            // 也必须恢复锚点和范围。
            self.update_popup_bounds();
            self.reveal_highlight();
            self.dirty = true;
        }
    }

    /// 返回当前解析后的样式配置。
    pub fn style(&self) -> &SelectStyle {
        &self.style
    }

    /// 无选项时显示的提示文字，优先采用运行时提供的内容。
    pub fn placeholder(&self) -> &str {
        self.placeholder_override
            .as_deref()
            .unwrap_or(&self.style.placeholder)
    }

    /// 单独更新提示文字，保留主题与声明式样式所有权。传入 None 恢复样式中的提示。
    pub fn set_placeholder_override(&mut self, placeholder: Option<String>) {
        if self.placeholder_override != placeholder {
            self.placeholder_override = placeholder;
            self.dirty = true;
        }
    }

    theme_style_setter!(SelectStyle);

    /// 取得样式的可变引用，转为调用方完整拥有，退出默认主题及声明式管理；立即请求 Layout 和重绘。
    pub fn style_mut(&mut self) -> &mut SelectStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    /// 更新弹层可用定位区域，变化时重算弹层位置和范围。
    pub fn set_available_bounds(&mut self, bounds: Rect) {
        if self.available_bounds != Some(bounds) {
            self.available_bounds = Some(bounds);
            self.update_popup_bounds();
            self.reveal_highlight();
        }
    }

    /// 仅在弹层打开时返回已定位的边界。
    pub fn popup_bounds(&self) -> Option<Rect> {
        self.open.then_some(self.popup_bounds)
    }

    fn filtered_indices(&self) -> Vec<usize> {
        let query = self.search_query.trim().to_lowercase();
        self.options
            .iter()
            .enumerate()
            .filter_map(|(index, option)| {
                (query.is_empty()
                    || option.label.to_lowercase().contains(&query)
                    || option.value.to_lowercase().contains(&query))
                .then_some(index)
            })
            .collect()
    }

    fn popup_rows(&self) -> Vec<SelectRow> {
        let indices = self.filtered_indices();
        if self.groups.is_empty() {
            return indices.into_iter().map(SelectRow::Option).collect();
        }
        let group_indices: BTreeMap<_, _> = self
            .groups
            .iter()
            .enumerate()
            .map(|(index, group)| (group.key(), index))
            .collect();
        let mut members = vec![Vec::new(); self.groups.len()];
        let mut rows = Vec::new();
        for index in indices {
            let row = SelectRow::Option(index);
            if let Some(&group) = self.options[index]
                .group()
                .and_then(|key| group_indices.get(key))
            {
                members[group].push(row);
            } else {
                rows.push(row);
            }
        }
        for (group, members) in members.into_iter().enumerate() {
            if !members.is_empty() {
                rows.push(SelectRow::Group(group));
                if self.group_is_expanded(group) {
                    rows.extend(members);
                }
            }
        }
        rows
    }

    fn refresh_popup_rows(&mut self, highlighted_id: Option<WidgetId>) {
        if !self.open {
            return;
        }
        self.rows = self.popup_rows();
        self.hovered = None;
        self.highlighted = highlighted_id.and_then(|id| {
            self.rows
                .iter()
                .copied()
                .find(|&row| self.row_semantic_id(row) == id && self.row_is_enabled(row))
        });
        self.update_popup_bounds();
        self.reveal_highlight();
    }

    fn is_searching(&self) -> bool {
        !self.search_query.trim().is_empty()
    }

    fn group_is_expanded(&self, index: usize) -> bool {
        self.is_searching() || self.group_states[index].expanded
    }

    fn row_is_enabled(&self, row: SelectRow) -> bool {
        match row {
            SelectRow::Group(_) => !self.is_searching(),
            SelectRow::Option(index) => !self.options[index].disabled,
        }
    }

    fn row_semantic_id(&self, row: SelectRow) -> WidgetId {
        match row {
            SelectRow::Group(index) => self.group_states[index].semantic_id,
            SelectRow::Option(index) => self.option_semantic_ids[index],
        }
    }

    fn first_visible_enabled(&self) -> Option<SelectRow> {
        self.rows
            .iter()
            .copied()
            .find(|&row| self.row_is_enabled(row))
    }

    fn is_popup_scrollable(&self) -> bool {
        self.visible_rows > 0 && self.rows.len() > self.visible_rows
    }

    fn popup_scrollbar_metrics(&self) -> Option<(Rect, Rect)> {
        if !self.open || !self.is_popup_scrollable() {
            return None;
        }
        const TRACK_WIDTH: f32 = 4.0;
        const RIGHT_INSET: f32 = 3.0;
        const VERTICAL_INSET: f32 = 2.0;
        let track_top = self.popup_bounds.min.y + self.style.popup_padding.y + VERTICAL_INSET;
        let track_bottom = self.popup_bounds.max.y - self.style.popup_padding.y - VERTICAL_INSET;
        let track_height = track_bottom - track_top;
        if track_height <= 4.0 {
            return None;
        }
        let track_max_x = self.popup_bounds.max.x - RIGHT_INSET;
        let track_min_x = (track_max_x - TRACK_WIDTH).max(self.popup_bounds.min.x);
        let track = Rect::from_min_max(
            Vec2::new(track_min_x, track_top),
            Vec2::new(track_max_x, track_bottom),
        );
        let total = self.rows.len() as f32;
        let visible = self.visible_rows as f32;
        let thumb_height =
            (track_height * (visible / total)).clamp(18.0_f32.min(track_height), track_height);
        let max_first = (self.rows.len() - self.visible_rows) as f32;
        let ratio = if max_first > 0.0 {
            (self.first_visible_row as f32 / max_first).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let thumb_top = track_top + (track_height - thumb_height) * ratio;
        let thumb = Rect::from_min_max(
            Vec2::new(track_min_x, thumb_top),
            Vec2::new(track_max_x, thumb_top + thumb_height),
        );
        Some((track, thumb))
    }

    fn popup_scrollbar_hit_rect(&self) -> Option<Rect> {
        let (track, _) = self.popup_scrollbar_metrics()?;
        Some(Rect::from_min_max(
            Vec2::new(
                (self.popup_bounds.max.x - 10.0).min(track.min.x),
                self.popup_bounds.min.y,
            ),
            Vec2::new(self.popup_bounds.max.x, self.popup_bounds.max.y),
        ))
    }

    fn scroll_popup_to_pointer_y(&mut self, pointer_y: f32) -> bool {
        let Some((track, thumb)) = self.popup_scrollbar_metrics() else {
            return false;
        };
        let travel = (track.height() - thumb.height()).max(0.0);
        let max_first = self.rows.len().saturating_sub(self.visible_rows);
        if max_first == 0 {
            return false;
        }
        let ratio = if travel > 0.0 {
            ((pointer_y - track.min.y - thumb.height() * 0.5) / travel).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let next = (ratio * max_first as f32).round() as usize;
        if next == self.first_visible_row {
            return false;
        }
        self.first_visible_row = next.min(max_first);
        self.refresh_row_geometry();
        self.dirty = true;
        true
    }

    fn popup_content_width(&self, scrollable: bool) -> f32 {
        let scrollbar_gutter = if scrollable { 10.0 } else { 0.0 };
        let horizontal_chrome =
            self.style.popup_padding.x * 2.0 + self.style.option_padding.x * 2.0 + scrollbar_gutter;
        if self.rows.is_empty() {
            return (horizontal_chrome
                + estimate_text_size(&self.style.empty_text, self.style.font_size).x)
                .ceil();
        }
        let group_inset = self.style.font_size + 4.0;
        let icon_size = (self.style.font_size + 1.0).clamp(12.0, 16.0);
        let checkbox_inset = if self.multiple {
            14.0_f32.min((self.style.option_height - 6.0).max(10.0)) + 7.0
        } else {
            0.0
        };
        let trailing_check = if self.multiple { 0.0 } else { 20.0 };
        let mut max_width: f32 = 0.0;
        for &row in &self.rows {
            let (label, inset, trailing) = match row {
                SelectRow::Group(index) => {
                    let inset = if self.groups[index].icon.is_some() {
                        group_inset + icon_size + 6.0
                    } else {
                        group_inset
                    };
                    (self.groups[index].label(), inset, 0.0)
                }
                SelectRow::Option(index) => {
                    let option = &self.options[index];
                    let grouped = option
                        .group()
                        .is_some_and(|key| self.groups.iter().any(|group| group.key() == key));
                    let mut inset = if grouped { group_inset + 4.0 } else { 0.0 };
                    inset += checkbox_inset;
                    if option.marker().is_some() {
                        inset += 18.0;
                    }
                    (option.label(), inset, trailing_check)
                }
            };
            let text_width = estimate_text_size(label, self.style.font_size).x;
            max_width = max_width.max(horizontal_chrome + inset + text_width + trailing);
        }
        max_width.ceil()
    }

    fn update_popup_bounds(&mut self) {
        if !self.open {
            self.popup_bounds = Rect::from_min_max(self.field_bounds.max, self.field_bounds.max);
            self.row_bounds.clear();
            self.popup_scrollbar_dragging = false;
            return;
        }
        let row_count = self.rows.len().max(1);
        let padding = self.style.popup_padding.y * 2.0;
        let row_height = self.style.option_height;
        let mut rows = row_count.min(self.popup_row_limit.unwrap_or(row_count));
        let mut min = Vec2::new(
            self.field_bounds.min.x,
            self.field_bounds.max.y + self.style.popup_gap,
        );
        let mut opens_up = false;
        let above_edge = self.field_bounds.min.y - self.style.popup_gap;
        if let Some(viewport) = self.available_bounds {
            let above = (above_edge - viewport.min.y).max(0.0);
            let below = (viewport.max.y - min.y).max(0.0);
            let desired = padding + row_height * rows as f32;
            opens_up = desired > below && (desired <= above || above > below);
            let space = if opens_up { above } else { below };
            if desired > space {
                rows = rows.min(((space - padding) / row_height).floor().max(1.0) as usize);
            }
        }
        self.visible_rows = rows;
        let scrollable = self.is_popup_scrollable();
        let mut width = self
            .style
            .popup_width
            .max(self.field_bounds.width())
            .max(self.popup_content_width(scrollable));
        let height = padding + row_height * rows as f32;
        if let Some(viewport) = self.available_bounds {
            if viewport.width() > 0.0 {
                width = width.min(viewport.width());
            }
            if opens_up {
                min.y = (above_edge - height).max(viewport.min.y);
            } else {
                min.y = min.y.min((viewport.max.y - height).max(viewport.min.y));
            }
            min.x = min
                .x
                .clamp(viewport.min.x, (viewport.max.x - width).max(viewport.min.x));
        }
        self.popup_bounds = Rect::from_min_max(min, min + Vec2::new(width, height));
        self.refresh_row_geometry();
    }

    fn refresh_row_geometry(&mut self) {
        self.first_visible_row = self
            .first_visible_row
            .min(self.rows.len().saturating_sub(self.visible_rows));
        self.row_bounds.clear();
        let scrollbar_gutter = if self.is_popup_scrollable() {
            10.0
        } else {
            0.0
        };
        let mut y = self.popup_bounds.min.y + self.style.popup_padding.y;
        for &row in self
            .rows
            .iter()
            .skip(self.first_visible_row)
            .take(self.visible_rows)
        {
            let rect = Rect::from_min_max(
                Vec2::new(self.popup_bounds.min.x + self.style.popup_padding.x, y),
                Vec2::new(
                    (self.popup_bounds.max.x - self.style.popup_padding.x - scrollbar_gutter)
                        .max(self.popup_bounds.min.x + self.style.popup_padding.x),
                    y + self.style.option_height,
                ),
            );
            self.row_bounds.push((row, rect));
            y += self.style.option_height;
        }
    }

    fn reveal_highlight(&mut self) {
        if !self.open || !self.is_popup_scrollable() {
            return;
        }
        if let Some(row) = self
            .highlighted
            .and_then(|highlighted| self.rows.iter().position(|&row| row == highlighted))
        {
            self.first_visible_row = self
                .first_visible_row
                .clamp((row + 1).saturating_sub(self.visible_rows), row);
            self.refresh_row_geometry();
        }
    }

    fn scroll_popup(&mut self, position: Vec2, delta: f32) -> bool {
        if !self.open
            || !self.is_popup_scrollable()
            || !delta.is_finite()
            || delta == 0.0
            || !rect_contains(self.popup_bounds, position)
        {
            return false;
        }
        let step = (delta.abs() / self.style.option_height).ceil() as usize;
        let next = if delta > 0.0 {
            self.first_visible_row.saturating_sub(step)
        } else {
            self.first_visible_row
                .saturating_add(step)
                .min(self.rows.len() - self.visible_rows)
        };
        if next == self.first_visible_row {
            return false;
        }
        self.first_visible_row = next;
        self.refresh_row_geometry();
        self.hovered = self.hit_row(position);
        self.highlighted = self.hovered.filter(|&row| self.row_is_enabled(row));
        self.dirty = true;
        true
    }

    fn hit_row(&self, position: Vec2) -> Option<SelectRow> {
        self.row_bounds
            .iter()
            .find_map(|(row, rect)| rect_contains(*rect, position).then_some(*row))
    }

    fn apply_search_edit(&mut self, edit: &TextEditState) -> bool {
        if !self.show_search || !self.open {
            return false;
        }
        let before = self.search_query.clone();
        for _ in 0..edit.backspace {
            self.search_query.pop();
        }
        if edit.delete > 0 {
            self.search_query.clear();
        }
        if let Some(insert) = &edit.insert {
            self.search_query.push_str(insert);
        }
        if self.search_query == before {
            return false;
        }
        self.first_visible_row = 0;
        self.refresh_popup_rows(None);
        self.highlighted = self.first_visible_enabled();
        self.reveal_highlight();
        self.dirty = true;
        true
    }

    /// 用户清空入口；有选择时清空并返回 Cleared，无变化时返回 None。
    fn clear_selection(&mut self) -> SelectEvent {
        if self.has_selection() {
            self.selected = None;
            self.selected_indices.clear();
            self.dirty = true;
            SelectEvent::Cleared
        } else {
            SelectEvent::None
        }
    }

    fn navigate_options(&mut self, edit: &TextEditState) {
        if !self.focused || !self.open {
            return;
        }
        if edit.move_up == 0 && edit.move_down == 0 && !edit.move_to_start && !edit.move_to_end {
            return;
        }
        let enabled: Vec<_> = self
            .rows
            .iter()
            .copied()
            .filter(|&row| self.row_is_enabled(row))
            .collect();
        let next = if enabled.is_empty() {
            None
        } else {
            let last = enabled.len() - 1;
            let current = self
                .highlighted
                .and_then(|index| enabled.iter().position(|item| *item == index));
            let position = if edit.move_to_start {
                0
            } else if edit.move_to_end {
                last
            } else {
                current.map_or(if edit.move_up > 0 { last } else { 0 }, |current| {
                    current
                        .saturating_sub(edit.move_up)
                        .saturating_add(edit.move_down)
                        .min(last)
                })
            };
            Some(enabled[position])
        };
        if self.highlighted != next {
            self.highlighted = next;
            self.reveal_highlight();
            self.dirty = true;
        }
    }

    /// 提交存在且未禁用的候选：单选关闭弹层，多选切换该项勾选状态并保持弹层展开。
    fn commit(&mut self, index: usize) -> SelectEvent {
        if self.options.get(index).is_none_or(|option| option.disabled) {
            return SelectEvent::None;
        }
        if self.multiple {
            match self.selected_indices.binary_search(&index) {
                Ok(pos) => {
                    self.selected_indices.remove(pos);
                }
                Err(pos) => {
                    self.selected_indices.insert(pos, index);
                }
            }
            self.selected = self.selected_indices.first().copied();
            self.dirty = true;
            return SelectEvent::Changed(index);
        }
        let changed = self.selected != Some(index);
        self.selected = Some(index);
        self.selected_indices.clear();
        self.selected_indices.push(index);
        self.set_open(false);
        if changed {
            SelectEvent::Changed(index)
        } else {
            SelectEvent::Closed
        }
    }

    fn set_group_expanded(&mut self, index: usize, expanded: bool) {
        if !self.is_searching() && self.group_states[index].expanded != expanded {
            self.group_states[index].expanded = expanded;
            let id = self.group_states[index].semantic_id;
            self.refresh_popup_rows(Some(id));
            self.dirty = true;
        }
    }

    fn activate_row(&mut self, row: SelectRow) -> SelectEvent {
        match row {
            SelectRow::Group(index) => {
                self.set_group_expanded(index, !self.group_is_expanded(index));
                SelectEvent::None
            }
            SelectRow::Option(index) => self.commit(index),
        }
    }

    pub fn update_interaction(&mut self, interaction: EventState) -> SelectEvent {
        if self.focused != interaction.focus || self.focus_visible != interaction.focus_visible {
            self.focused = interaction.focus;
            self.focus_visible = interaction.focus_visible;
            self.dirty = true;
        }
        if !self.enabled {
            self.pointer_down = interaction.pointer.is_some_and(|pointer| pointer.pressed);
            return SelectEvent::None;
        }

        if let Some(edit) = interaction.text_edit.as_ref() {
            self.apply_search_edit(edit);
            self.navigate_options(edit);
            if edit.submit
                && self.open
                && let Some(row) = self.highlighted.or_else(|| self.first_visible_enabled())
            {
                return self.activate_row(row);
            }
        }

        if interaction.activate && self.focused {
            if self.open {
                if let Some(row) = self.highlighted.or_else(|| self.first_visible_enabled()) {
                    return self.activate_row(row);
                }
                self.set_open(false);
                return SelectEvent::Closed;
            }
            self.set_open(true);
            return SelectEvent::Opened;
        }

        let Some(pointer) = interaction.pointer else {
            self.pointer_down = false;
            if self.hovered.take().is_some() {
                self.dirty = true;
            }
            return SelectEvent::None;
        };
        let just_pressed = pointer.pressed && !self.pointer_down;
        let just_released = pointer.released;
        self.pointer_down = pointer.pressed;
        let in_field = rect_contains(self.field_bounds, pointer.position);
        let in_popup = self.open && rect_contains(self.popup_bounds, pointer.position);
        if self.popup_scrollbar_dragging {
            if just_released || !pointer.pressed {
                self.popup_scrollbar_dragging = false;
                self.dirty = true;
            } else {
                self.scroll_popup_to_pointer_y(pointer.position.y);
            }
            return SelectEvent::None;
        }
        let hovered = self.hit_row(pointer.position);
        if self.hovered != hovered {
            self.hovered = hovered;
            if hovered.is_some_and(|row| self.row_is_enabled(row)) {
                self.highlighted = hovered;
            }
            self.dirty = true;
        }

        if just_pressed {
            if self.allow_clear
                && self.has_selection()
                && rect_contains(self.clear_bounds, pointer.position)
            {
                return self.clear_selection();
            }
            if in_field {
                let open = !self.open;
                self.set_open(open);
                return if open {
                    SelectEvent::Opened
                } else {
                    SelectEvent::Closed
                };
            }
            if self.open
                && self
                    .popup_scrollbar_hit_rect()
                    .is_some_and(|rect| rect_contains(rect, pointer.position))
            {
                self.popup_scrollbar_dragging = true;
                self.scroll_popup_to_pointer_y(pointer.position.y);
                self.dirty = true;
                return SelectEvent::None;
            }
            if self.open && !in_popup {
                self.set_open(false);
                return SelectEvent::Closed;
            }
        }
        if just_released
            && self.open
            && let Some(row) = hovered
        {
            return self.activate_row(row);
        }
        SelectEvent::None
    }

    fn selected_summary_text(&self) -> Option<Cow<'_, str>> {
        if !self.multiple {
            return self.selected_option().map(|o| Cow::Borrowed(o.label()));
        }
        let labels: Vec<&str> = self
            .selected_indices
            .iter()
            .filter_map(|&idx| self.options.get(idx).map(SelectOption::label))
            .collect();
        match labels.len() {
            0 => None,
            1 => Some(Cow::Borrowed(labels[0])),
            2 => Some(Cow::Owned(format!("{}, {}", labels[0], labels[1]))),
            n => Some(Cow::Owned(format!("已选 {n} 项 · {}", labels.join("、")))),
        }
    }

    fn display_text(&self) -> (Cow<'_, str>, Color32) {
        if self.open && self.show_search && !self.search_query.is_empty() {
            (Cow::Borrowed(&self.search_query), self.style.text_color)
        } else if let Some(summary) = self.selected_summary_text() {
            (summary, self.style.text_color)
        } else {
            (
                Cow::Borrowed(self.placeholder()),
                self.style.placeholder_color,
            )
        }
    }

    /// 将一次选择结果转换为统一 Action；不重新执行选择逻辑。
    fn event_update(&self, event: SelectEvent) -> WidgetUpdate {
        let action = match event {
            SelectEvent::None => return WidgetUpdate::default(),
            SelectEvent::Opened => UiAction::new(self.id, UiActionKind::Opened),
            SelectEvent::Closed => UiAction::new(self.id, UiActionKind::Closed),
            SelectEvent::Changed(index) => {
                let primary = self
                    .options
                    .get(index)
                    .map(|option| UiSelectionKey::Text(option.value.clone()));
                if self.multiple {
                    let keys = self
                        .selected_indices
                        .iter()
                        .filter_map(|&idx| {
                            self.options
                                .get(idx)
                                .map(|option| UiSelectionKey::Text(option.value.clone()))
                        })
                        .collect();
                    UiAction::new(self.id, UiActionKind::SelectionChanged)
                        .with_value(UiActionValue::SelectionSet { keys, primary })
                } else {
                    UiAction::new(self.id, UiActionKind::SelectionChanged).with_value(
                        UiActionValue::Selection {
                            index,
                            key: primary,
                        },
                    )
                }
            }
            SelectEvent::Cleared => UiAction::new(self.id, UiActionKind::Cleared),
        };
        WidgetUpdate::default().with_action(action)
    }
}

impl Widget for Select {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(
        &mut self,
        ctx: &mut super::widget::EventContext<'_>,
        event: &super::widget::UiEvent,
    ) {
        if ctx.phase() == super::widget::UiEventPhase::Target
            && let super::widget::UiEventKind::Wheel(wheel) = &event.kind
            && self.scroll_popup(wheel.position, wheel.delta.y)
        {
            ctx.request_paint();
            ctx.stop_propagation();
            return;
        }
        if ctx.phase() == super::widget::UiEventPhase::Target
            && let Some(interaction) =
                EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let event = Select::update_interaction(self, interaction);
            ctx.apply_widget_update(self.event_update(event));
        }
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::new(
            self.style.size.x.min(max_size.x.max(0.0)),
            self.style.size.y.min(max_size.y.max(0.0)),
        );
        let bounds = Rect::from_min_max(origin, origin + size);
        if self.field_bounds != bounds {
            self.field_bounds = bounds;
            self.layout_dirty = true;
            self.dirty = true;
        }
        self.clear_bounds = Rect::from_min_max(
            Vec2::new(
                self.field_bounds.max.x - self.style.action_width * 2.0,
                self.field_bounds.min.y,
            ),
            Vec2::new(
                self.field_bounds.max.x - self.style.action_width,
                self.field_bounds.max.y,
            ),
        );
        self.update_popup_bounds();
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.field_bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let background = if self.enabled {
            self.style.background
        } else {
            self.style.disabled_background
        };
        let border = if self.focus_visible && self.enabled {
            self.style.focus_border
        } else {
            self.style.border
        };
        crate::widgets::visual::draw_rounded_frame_inset_stroke(
            renderer,
            self.field_bounds,
            self.style.corner_radii,
            Some(background),
            Some(StrokeStyle::new(border, self.style.border_width)),
            None,
        );
        let (text, color) = self.display_text();
        let text_color = if self.enabled {
            color
        } else {
            self.style.disabled_text_color
        };
        let mut content = self.field_bounds;
        let mut origin_x = self.field_bounds.min.x + self.style.padding.x;
        if let (Some(icon), Some(rect)) = (self.selected_group_icon(), self.field_icon_rect()) {
            let color = if self.enabled {
                self.style.icon_color
            } else {
                self.style.disabled_text_color
            };
            renderer.draw_icon(icon, rect, color);
            content.min.x = rect.max.x;
            origin_x = rect.max.x + 5.0;
        }
        if !(self.open && self.show_search && !self.search_query.is_empty())
            && let Some(marker) = self.selected_option().and_then(SelectOption::marker)
        {
            content.max.x -= self.style.padding.x + self.field_action_space();
            origin_x = content.min.x
                + marker.paint(
                    renderer,
                    self.marker_mode,
                    content,
                    origin_x - content.min.x,
                );
        }
        let base = renderer.layout_text(
            text.as_ref(),
            self.style.font_size,
            Vec2::new(origin_x, 0.),
            None,
        );
        let ink = base
            .glyphs
            .iter()
            .fold(None::<(f32, f32)>, |bounds, glyph| {
                Some(match bounds {
                    Some((top, bottom)) => {
                        (top.min(glyph.rect.min.y), bottom.max(glyph.rect.max.y))
                    }
                    None => (glyph.rect.min.y, glyph.rect.max.y),
                })
            });
        let text_center = ink.map_or(
            (base.bounds.min.y + base.bounds.max.y) * 0.5,
            |(top, bottom)| (top + bottom) * 0.5,
        );
        let center_y = (self.field_bounds.min.y + self.field_bounds.max.y) * 0.5;
        let label =
            crate::font::translate_text_layout(&base, Vec2::new(0., center_y - text_center));
        // 选中标签占一行；长选项不能覆盖箭头或超出紧凑工具栏字段。
        // 弹层和辅助功能值仍保留完整选项。
        let text_clip = Rect::from_min_max(
            Vec2::new(origin_x, self.field_bounds.min.y),
            Vec2::new(
                (self.field_bounds.max.x - self.style.padding.x - self.field_action_space())
                    .max(origin_x),
                self.field_bounds.max.y,
            ),
        );
        renderer.push_clip(text_clip);
        // 宿主拒绝字体准备时，兼容绘制应保持可恢复；居中计算不能把失败变成 panic。
        let _ = renderer.draw_text_layout(&label, text_color);
        renderer.pop_clip();
        if self.allow_clear && self.has_selection() && self.enabled {
            draw_centered(
                renderer,
                self.clear_bounds,
                "×",
                self.style.icon_color,
                self.style.font_size + 2.0,
            );
        }
        let arrow = Rect::from_min_max(
            Vec2::new(
                self.field_bounds.max.x - self.style.action_width,
                self.field_bounds.min.y,
            ),
            self.field_bounds.max,
        );
        // 几何折线箭头在展开和关闭时保持同一中心，
        // 不受当前字体上升部或箭头字符边距影响。
        let width = (self.style.font_size * 0.6).min(arrow.width() * 0.55);
        if width > 0. {
            let center = (arrow.min + arrow.max) * 0.5;
            let half_height = width * 0.25;
            let direction = if self.open { -1. } else { 1. };
            renderer.draw_polyline(
                &[
                    Vec2::new(center.x - width * 0.5, center.y - direction * half_height),
                    Vec2::new(center.x, center.y + direction * half_height),
                    Vec2::new(center.x + width * 0.5, center.y - direction * half_height),
                ],
                StrokeStyle::new(
                    if self.enabled {
                        self.style.icon_color
                    } else {
                        self.style.disabled_text_color
                    },
                    1.25,
                ),
                false,
            );
        }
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
        if self.marker_mode != theme.mode {
            self.marker_mode = theme.mode;
            self.dirty = true;
        }
        if self.theme_managed {
            self.style = SelectStyle::from_theme(theme);
            if let Some(customize) = self.theme_style {
                customize(theme, &mut self.style);
            }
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
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            focus_policy: if self.enabled {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
            enabled: self.enabled,
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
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
}

impl crate::widgets::widget::WidgetSurface for Select {
    fn collect_icon_requests(&self, collector: &mut crate::IconRequestCollector) {
        if let (Some(icon), Some(rect)) = (self.selected_group_icon(), self.field_icon_rect()) {
            collector.request(icon, rect);
        }
        for &(row, bounds) in &self.row_bounds {
            if let SelectRow::Group(index) = row
                && let Some(icon) = &self.groups[index].icon
            {
                collector.request(icon, group_icon_rect(&self.style, bounds));
            }
        }
    }
}

impl crate::widgets::widget::OverlayWidget for Select {
    fn overlay_descriptor(&self) -> Option<super::overlay::OverlayDescriptor> {
        self.popup_bounds().map(|bounds| {
            super::overlay::OverlayDescriptor::popup(super::overlay::OverlayKind::Select, bounds)
        })
    }

    fn overlay_trigger_bounds(&self) -> Option<Rect> {
        Some(self.field_bounds)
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

    fn overlay_escapes_parent_clip(&self) -> bool {
        // 即使触发器位于折叠面板、紧凑属性行或滚动容器内，
        // Select 下拉弹层仍作为独立浮层相对场景视口排布。
        true
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        render_select_popup(self, renderer);
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for Select {
    fn set_field_label(&mut self, label: crate::semantics::FieldLabel) -> bool {
        self.field_label = Some(label);
        true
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
            role: SemanticsRole::ComboBox,
            label: budget.field_name(self.field_label.as_ref(), None)?,
            value: self
                .selected_summary_text()
                .map(|text| budget.copy_text(text.as_ref()))
                .transpose()?,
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
        Some(0)
    }

    fn semantics_children(&self) -> Vec<crate::SemanticsNode> {
        if !self.open {
            return Vec::new();
        }
        self.row_bounds
            .iter()
            .map(|&(row, bounds)| {
                use crate::SemanticsActionKind as A;
                let enabled = self.enabled && self.row_is_enabled(row);
                let mut actions = if enabled {
                    vec![A::Focus, A::Activate]
                } else {
                    vec![]
                };
                let semantics = match row {
                    SelectRow::Group(index) => {
                        let expanded = self.group_is_expanded(index);
                        if enabled {
                            actions.push(if expanded { A::Collapse } else { A::Expand });
                        }
                        WidgetSemantics {
                            role: if self.is_searching() {
                                SemanticsRole::Group
                            } else {
                                SemanticsRole::Button
                            },
                            label: Some(self.groups[index].label.clone()),
                            expanded: Some(expanded),
                            actions,
                            ..Default::default()
                        }
                    }
                    SelectRow::Option(index) => {
                        let (option, _, selected) = self.semantics_option(index);
                        WidgetSemantics {
                            role: if self.multiple {
                                SemanticsRole::CheckBox
                            } else {
                                SemanticsRole::RadioButton
                            },
                            label: Some(option.label.clone()),
                            checked: Some(if selected {
                                super::widget::CheckedState::True
                            } else {
                                super::widget::CheckedState::False
                            }),
                            actions,
                            ..Default::default()
                        }
                    }
                };
                crate::SemanticsNode {
                    id: self.row_semantic_id(row),
                    owner: self.id,
                    clips_children: false,
                    bounds,
                    enabled,
                    focused: self.focused && self.highlighted == Some(row),
                    semantics,
                    children: Vec::new(),
                }
            })
            .collect()
    }

    fn bounded_select_options(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<Vec<crate::SemanticsSelectOption>, crate::SemanticsSnapshotError> {
        crate::SemanticsBudget::reserve(
            &mut budget.options,
            self.options.len(),
            budget.limits.options,
        )?;
        let mut options = Vec::new();
        for index in 0..self.options.len() {
            let (option, enabled, selected) = self.semantics_option(index);
            let key = budget.copy_text(&option.value)?;
            let label = budget.copy_text(&option.label)?;
            options.push(crate::SemanticsSelectOption {
                owner: self.id,
                target: self
                    .open
                    .then(|| {
                        self.row_bounds
                            .iter()
                            .find(|(row, _)| *row == SelectRow::Option(index))
                            .map(|_| self.option_semantic_ids[index])
                    })
                    .flatten(),
                key,
                label,
                enabled,
                selected,
            });
        }
        Ok(options)
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        use crate::SemanticsAction as A;
        if !self.enabled {
            return Some(WidgetUpdate::default());
        }
        let event = if target == self.id {
            match action {
                A::Activate => {
                    let open = !self.open;
                    self.set_open(open);
                    if open {
                        SelectEvent::Opened
                    } else {
                        SelectEvent::Closed
                    }
                }
                A::Expand if !self.open => {
                    self.set_open(true);
                    SelectEvent::Opened
                }
                A::Collapse if self.open => {
                    self.set_open(false);
                    SelectEvent::Closed
                }
                // 值使用稳定选项 key，不使用翻译后的显示标签。
                A::SetValue(key) => {
                    let mut matching = self
                        .options
                        .iter()
                        .enumerate()
                        .filter(|(_, o)| o.value == *key);
                    let (index, option) = matching.next()?;
                    if option.disabled || matching.next().is_some() {
                        return None;
                    }
                    self.commit(index)
                }
                _ => return None,
            }
        } else {
            let row = self
                .row_bounds
                .iter()
                .map(|(row, _)| *row)
                .find(|&row| self.row_semantic_id(row) == target)?;
            if !self.open || !self.row_is_enabled(row) {
                return Some(WidgetUpdate::default());
            }
            match (row, action) {
                (_, A::Focus) => {
                    self.highlighted = Some(row);
                    self.dirty = true;
                    SelectEvent::None
                }
                (_, A::Activate) => self.activate_row(row),
                (SelectRow::Group(index), A::Expand | A::Collapse) => {
                    self.set_group_expanded(index, matches!(action, A::Expand));
                    SelectEvent::None
                }
                _ => return None,
            }
        };
        let mut update = self.event_update(event);
        update.focus_requested = true;
        Some(update)
    }
}

/// 由 Scene 在普通内容之后绘制，避免 Popup 被父容器裁剪。
fn group_icon_rect(style: &SelectStyle, row: Rect) -> Rect {
    let size = style.font_size.min((row.height() - 4.0).max(0.0));
    let min = Vec2::new(
        row.min.x + style.option_padding.x + style.font_size + 4.0,
        row.min.y + (row.height() - size) * 0.5,
    );
    Rect::from_min_max(min, min + Vec2::splat(size))
}

pub(crate) fn render_select_popup(select: &Select, renderer: &mut Renderer<'_>) {
    if !select.open {
        return;
    }
    crate::widgets::visual::draw_rounded_frame_inset_stroke(
        renderer,
        select.popup_bounds,
        select.style.popup_corner_radii,
        Some(select.style.popup_background),
        Some(StrokeStyle::new(
            select.style.popup_border,
            select.style.border_width,
        )),
        Some(select.style.popup_shadow),
    );
    if select.row_bounds.is_empty() {
        draw_centered(
            renderer,
            select.popup_bounds,
            &select.style.empty_text,
            select.style.placeholder_color,
            select.style.font_size,
        );
        return;
    }
    for &(row, rect) in &select.row_bounds {
        let selected = matches!(row, SelectRow::Option(index) if select.is_index_selected(index));
        let highlighted = select.highlighted == Some(row) || select.hovered == Some(row);
        let background = if selected {
            select.style.selected_background
        } else if highlighted && select.row_is_enabled(row) {
            select.style.hover_background
        } else {
            select.style.popup_background
        };
        renderer.draw_rounded_rect(
            rect,
            select.style.option_corner_radii,
            Some(background),
            None,
        );
        let group_inset = select.style.font_size + 4.0;
        let (label, color, inset) = match row {
            SelectRow::Group(index) => {
                if !select.is_searching() {
                    let center = Vec2::new(
                        rect.min.x + select.style.option_padding.x + group_inset * 0.3,
                        (rect.min.y + rect.max.y) * 0.5,
                    );
                    draw_group_arrow(
                        renderer,
                        center,
                        select.style.font_size,
                        select.style.icon_color,
                        select.group_is_expanded(index),
                    );
                }
                let label_inset = if let Some(icon) = &select.groups[index].icon {
                    let icon_rect = group_icon_rect(&select.style, rect);
                    renderer.draw_icon(icon, icon_rect, select.style.icon_color);
                    group_inset + icon_rect.width() + 6.0
                } else {
                    group_inset
                };
                (
                    select.groups[index].label(),
                    select.style.icon_color,
                    label_inset,
                )
            }
            SelectRow::Option(index) => {
                let option = &select.options[index];
                let color = if option.disabled {
                    select.style.disabled_text_color
                } else {
                    select.style.text_color
                };
                let grouped = option
                    .group()
                    .is_some_and(|key| select.groups.iter().any(|group| group.key() == key));
                let mut inset = if grouped { group_inset + 4.0 } else { 0.0 };
                if select.multiple {
                    let box_size = 14.0_f32.min((rect.height() - 6.0).max(10.0));
                    let bx = rect.min.x + select.style.option_padding.x + inset;
                    let by = rect.min.y + (rect.height() - box_size) * 0.5;
                    let box_rect = Rect::from_min_max(
                        Vec2::new(bx, by),
                        Vec2::new(bx + box_size, by + box_size),
                    );
                    let (fill, stroke) = if selected {
                        (
                            Some(select.style.accent_color),
                            Some(StrokeStyle::new(select.style.accent_color, 1.0)),
                        )
                    } else {
                        (
                            None,
                            Some(StrokeStyle::new(
                                if option.disabled {
                                    select.style.disabled_text_color
                                } else {
                                    select.style.border
                                },
                                1.2,
                            )),
                        )
                    };
                    renderer.draw_rounded_rect(box_rect, CornerRadii::same(3.0), fill, stroke);
                    if selected {
                        let cx = bx + box_size * 0.5;
                        let cy = by + box_size * 0.5;
                        renderer.draw_polyline_aa(
                            &[
                                Vec2::new(cx - box_size * 0.28, cy + box_size * 0.02),
                                Vec2::new(cx - box_size * 0.05, cy + box_size * 0.24),
                                Vec2::new(cx + box_size * 0.30, cy - box_size * 0.22),
                            ],
                            StrokeStyle::new(select.style.popup_background, 1.6),
                        );
                    }
                    inset += box_size + 7.0;
                }
                if let Some(marker) = option.marker() {
                    let mut content = rect;
                    content.min.x += inset;
                    content.max.x -= select.style.option_padding.x + 20.;
                    let padding = select.style.option_padding.x;
                    inset += marker.paint(renderer, select.marker_mode, content, padding) - padding;
                }
                (option.label(), color, inset)
            }
        };
        let origin = Vec2::new(
            rect.min.x + select.style.option_padding.x + inset,
            rect.min.y + (rect.height() - select.style.font_size) * 0.5,
        );
        renderer.draw_text(
            origin,
            label,
            color,
            select.style.font_size,
            Some((rect.width() - select.style.option_padding.x * 2.0 - 20.0 - inset).max(0.0)),
        );
        if selected && !select.multiple {
            let check = Rect::from_min_max(Vec2::new(rect.max.x - 24.0, rect.min.y), rect.max);
            draw_centered(
                renderer,
                check,
                "✓",
                select.style.accent_color,
                select.style.font_size,
            );
        }
    }
    if let Some((track, thumb)) = select.popup_scrollbar_metrics() {
        let track_color = Color32::from_rgba_unmultiplied(
            select.style.popup_border.r(),
            select.style.popup_border.g(),
            select.style.popup_border.b(),
            90,
        );
        let thumb_base = if select.popup_scrollbar_dragging {
            select.style.accent_color
        } else {
            select.style.icon_color
        };
        let thumb_color = Color32::from_rgba_unmultiplied(
            thumb_base.r(),
            thumb_base.g(),
            thumb_base.b(),
            if select.popup_scrollbar_dragging {
                220
            } else {
                155
            },
        );
        renderer.draw_rounded_rect(track, CornerRadii::same(2.0), Some(track_color), None);
        renderer.draw_rounded_rect(thumb, CornerRadii::same(2.0), Some(thumb_color), None);
    }
}

fn draw_group_arrow(
    renderer: &mut Renderer<'_>,
    center: Vec2,
    font_size: f32,
    color: Color32,
    expanded: bool,
) {
    let tip = (font_size * 0.16).clamp(0.0, 2.5);
    let wing = tip * 1.7;
    let mut points = [
        Vec2::new(-wing, -tip),
        Vec2::new(0.0, tip),
        Vec2::new(wing, -tip),
    ];
    for point in &mut points {
        if !expanded {
            *point = Vec2::new(point.y, -point.x);
        }
        *point += center;
    }
    renderer.draw_polyline(&points, StrokeStyle::new(color, 1.25), false);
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
            placeholder: "请选择".to_string(),
            empty_text: "暂无数据".to_string(),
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
            popup_shadow: theme.frame().visuals.window.shadow,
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

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

impl Select {
    /// 应用已解析样式；相同值保持不动，按布局字段差异区分 Layout 与 Paint 失效。
    fn apply_resolved_style(&mut self, style: SelectStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 应用声明式解析样式并标记声明式所有权；变更始终重绘，仅布局字段变化时请求 Layout。
    pub(crate) fn set_declarative_style(&mut self, style: SelectStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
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

impl Select {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::widget::BoundedSemanticsWidget;
    use crate::widgets::widget::PointerState;

    #[test]
    fn markers_follow_theme_in_selected_value_and_open_popup_without_replacing_options() {
        let marker = crate::ThemedMarker {
            light: Color32::from_rgb(2, 85, 47),
            dark: Color32::from_rgb(126, 235, 64),
        };
        let mut select = Select::from_options(vec![
            SelectOption::new("a", "Marked").with_marker(marker),
            SelectOption::new("b", "Plain"),
        ]);
        select.set_value(Some("a"));
        select.set_open(true);
        let ids = select.option_semantic_ids.clone();
        let mut font = crate::font::FontAtlas::default();
        for theme in [Theme::light(), Theme::default()] {
            select.apply_theme(&theme);
            select.layout(Vec2::ZERO, Vec2::new(180., 28.));
            let mut renderer = Renderer::new(&mut font, None);
            select.render(&mut renderer);
            render_select_popup(&select, &mut renderer);
            let mesh = renderer.into_mesh();
            let marked = |rect: Rect| {
                mesh.vertices
                    .iter()
                    .any(|v| v.color == marker.color(theme.mode) && rect_contains(rect, v.pos))
            };
            assert!(marked(select.field_bounds));
            assert!(marked(select.row_bounds[0].1));
            assert!(!marked(select.row_bounds[1].1));
            assert_eq!(select.option_semantic_ids, ids);
            assert_eq!(select.value(), Some("a"));
        }
    }

    #[test]
    fn runtime_placeholder_keeps_theme_ownership_and_can_be_cleared() {
        let mut select = Select::default();
        select.mark_clean();
        select.set_placeholder_override(Some("多个值".into()));
        assert_eq!(select.invalidation(), WidgetInvalidation::Paint);
        let theme = Theme::light();
        select.apply_theme(&theme);
        assert_eq!(
            select.display_text(),
            (Cow::Borrowed("多个值"), theme.palette.muted)
        );
        assert_eq!(select.style().background, theme.palette.field);
        select.set_placeholder_override(None);
        assert_eq!(select.display_text().0, select.style().placeholder);
    }

    #[test]
    fn select_assistive_actions_use_the_same_selection_event_and_stable_option_keys() {
        let mut select = Select::from_options(vec![
            SelectOption::new("a", "same label"),
            SelectOption::new("b", "same label"),
            SelectOption::new("off", "Disabled").with_disabled(true),
        ]);
        select.layout(Vec2::ZERO, Vec2::new(200., 28.));
        let id = select.id();
        let opened = select
            .perform_semantics_action(id, &crate::SemanticsAction::Expand)
            .unwrap();
        assert_eq!(opened.actions[0].kind, UiActionKind::Opened);
        let children = select.semantics_children();
        let b = children[1].id;
        let disabled = children[2].id;
        assert_eq!(children.len(), 3);
        assert!(!children[2].enabled);
        assert!(
            select
                .perform_semantics_action(disabled, &crate::SemanticsAction::Activate)
                .unwrap()
                .actions
                .is_empty()
        );
        assert_eq!(select.value(), None);
        select.set_option_items(vec![
            SelectOption::new("b", "translated"),
            SelectOption::new("a", "same label"),
        ]);
        assert_eq!(select.semantics_children()[0].id, b);
        let changed = select
            .perform_semantics_action(b, &crate::SemanticsAction::Activate)
            .unwrap();
        assert_eq!(changed.actions.len(), 1);
        assert_eq!(changed.actions[0].kind, UiActionKind::SelectionChanged);
        assert_eq!(
            changed.actions[0].value,
            UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::Text("b".into()))
            }
        );
        assert_eq!(select.value(), Some("b"));
        assert!(select.semantics_children().is_empty());
        assert!(
            select
                .perform_semantics_action(b, &crate::SemanticsAction::Activate)
                .is_none()
        );
        assert!(
            select
                .perform_semantics_action(
                    id,
                    &crate::SemanticsAction::SetValue("translated".into())
                )
                .is_none()
        );
        let update = select
            .perform_semantics_action(id, &crate::SemanticsAction::SetValue("a".into()))
            .unwrap();
        assert_eq!(update.actions[0].kind, UiActionKind::SelectionChanged);
        assert_eq!(select.value(), Some("a"));
    }
    #[test]
    fn duplicate_option_values_do_not_duplicate_virtual_identity() {
        let mut select = Select::new(vec!["same".into(), "same".into()]);
        select.layout(Vec2::ZERO, Vec2::new(200., 28.));
        select.set_open(true);
        let nodes = select.semantics_children();
        assert_ne!(nodes[0].id, nodes[1].id);
        assert!(
            select
                .perform_semantics_action(
                    select.id(),
                    &crate::SemanticsAction::SetValue("same".into())
                )
                .is_none()
        );
        select.set_option_items(vec![SelectOption::new("same", "remaining row")]);
        let remaining = select.semantics_children()[0].id;
        assert!(!nodes.iter().any(|n| n.id == remaining));
        for old in nodes {
            assert!(
                select
                    .perform_semantics_action(old.id, &crate::SemanticsAction::Activate)
                    .is_none()
            );
        }
        assert_eq!(select.value(), None);
    }
    #[test]
    fn select_semantics_operate_through_runtime_without_window_input() {
        let select = Select::from_options(vec![
            SelectOption::new("a", "First"),
            SelectOption::new("b", "Second"),
        ]);
        let id = select.id();
        let mut runtime = crate::UiRuntime::new(crate::UiScene::new(select));
        let size = Vec2::new(240., 200.);
        runtime.update(size);
        runtime.perform_semantics_action(crate::SemanticsActionRequest {
            target: id,
            action: crate::SemanticsAction::Activate,
        });
        let frame = runtime.update(size);
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|a| a.kind == UiActionKind::Opened)
                .count(),
            1
        );
        let tree = runtime.scene().semantics_tree().unwrap();
        let second = tree.find(id).unwrap().children[1].id;
        runtime.perform_semantics_action(crate::SemanticsActionRequest {
            target: second,
            action: crate::SemanticsAction::Activate,
        });
        let frame = runtime.update(size);
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|a| a.kind == UiActionKind::SelectionChanged)
                .count(),
            1
        );
        assert_eq!(
            runtime
                .scene()
                .semantics_tree()
                .unwrap()
                .find(id)
                .unwrap()
                .semantics
                .value
                .as_deref(),
            Some("Second")
        );
    }

    #[test]
    fn long_selected_label_stays_on_one_line_inside_its_text_slot() {
        let label = "A".repeat(60);
        let mut select = Select::from_options(vec![SelectOption::new("model", &label)]);
        select.set_selected(Some(0));
        select.layout(Vec2::new(10., 20.), Vec2::new(190., 28.));
        let mut font = crate::font::FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        select.render(&mut renderer);
        assert_eq!(renderer.clip_rect(), None);
        let mesh = renderer.into_mesh();
        // 只有可见标签四边形进入网格；箭头使用独立于字体的几何，
        // 恢复祖先裁剪后再绘制。
        let (glyphs, chrome): (Vec<&cell_graphics::paint::GlyphQuad>, Vec<_>) =
            mesh.glyphs.iter().partition(|glyph| {
                glyph.clip_min.y == select.field_bounds.min.y
                    && glyph.clip_max.y == select.field_bounds.max.y
            });
        assert!(
            chrome.is_empty(),
            "the chevron must not depend on a font glyph"
        );
        let arrow_points = |mesh: &cell_graphics::UiMesh| {
            mesh.vertices
                .iter()
                .filter(|v| v.color == select.style.icon_color)
                .map(|v| v.pos)
                .collect::<Vec<_>>()
        };
        let down = arrow_points(&mesh);
        assert!(!down.is_empty());
        let center_y = (select.field_bounds.min.y + select.field_bounds.max.y) * 0.5;
        let center_x = select.field_bounds.max.x - select.style.action_width * 0.5;
        let (mut lo, mut hi) = (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY));
        for p in &down {
            lo.x = lo.x.min(p.x);
            lo.y = lo.y.min(p.y);
            hi.x = hi.x.max(p.x);
            hi.y = hi.y.max(p.y);
        }
        assert!(lo.x >= select.field_bounds.max.x - select.style.action_width);
        assert!(hi.x <= select.field_bounds.max.x);
        assert!(((lo.x + hi.x) * 0.5 - center_x).abs() < 0.5);
        assert!(((lo.y + hi.y) * 0.5 - center_y).abs() < 0.5);
        assert!(!glyphs.is_empty());
        assert!(glyphs.len() < label.chars().count());
        let first = &glyphs[0];
        assert!(glyphs.iter().all(|glyph| glyph.min.y == first.min.y));
        assert!(glyphs.iter().all(|glyph| {
            glyph.clip_min.y == select.field_bounds.min.y
                && glyph.clip_max.y == select.field_bounds.max.y
                && glyph.clip_max.x <= select.field_bounds.max.x - select.style.action_width
        }));
        assert!(glyphs.iter().all(|glyph| {
            glyph.max.x >= glyph.clip_min.x
                && glyph.min.x <= glyph.clip_max.x
                && glyph.max.y >= glyph.clip_min.y
                && glyph.min.y <= glyph.clip_max.y
        }));
        assert_eq!(
            select.selected_option().map(SelectOption::label),
            Some(label.as_str())
        );
        assert_eq!(select.value(), Some("model"));
        assert_eq!(select.semantics().value.as_deref(), Some(label.as_str()));
        select.set_open(true);
        let mut renderer = Renderer::new(&mut font, None);
        select.render(&mut renderer);
        let opened = renderer.into_mesh();
        let mut up = opened
            .vertices
            .iter()
            .filter(|v| v.color == select.style.icon_color)
            .map(|v| v.pos)
            .collect::<Vec<_>>();
        let mut reflected = down
            .into_iter()
            .map(|p| Vec2::new(p.x, 2. * center_y - p.y))
            .collect::<Vec<_>>();
        let order = |a: &Vec2, b: &Vec2| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y));
        up.sort_by(order);
        reflected.sort_by(order);
        assert_eq!(up.len(), reflected.len());
        assert!(
            up.iter()
                .zip(reflected)
                .all(|(a, b)| (a.x - b.x).abs() < 0.001 && (a.y - b.y).abs() < 0.001),
            "open and closed chevrons must be vertical mirrors around the same field center"
        );
    }

    fn keyboard(select: &mut Select, edit: TextEditState) -> SelectEvent {
        select.update_interaction(EventState {
            focus: true,
            text_edit: Some(edit),
            ..Default::default()
        })
    }

    #[test]
    fn keyboard_navigation_skips_disabled_and_commits_only_on_enter() {
        let mut select = Select::from_options(vec![
            SelectOption::new("first", "First"),
            SelectOption::new("disabled", "Disabled").with_disabled(true),
            SelectOption::new("last", "Last"),
        ]);
        select.set_selected(Some(0));
        select.set_open(true);
        assert_eq!(
            keyboard(
                &mut select,
                TextEditState {
                    move_down: usize::MAX,
                    ..Default::default()
                }
            ),
            SelectEvent::None
        );
        assert_eq!(select.highlighted, Some(SelectRow::Option(2)));
        assert_eq!(select.value(), Some("first"));
        keyboard(
            &mut select,
            TextEditState {
                move_to_start: true,
                ..Default::default()
            },
        );
        assert_eq!(select.highlighted, Some(SelectRow::Option(0)));
        keyboard(
            &mut select,
            TextEditState {
                move_to_end: true,
                ..Default::default()
            },
        );
        keyboard(
            &mut select,
            TextEditState {
                move_up: 1,
                ..Default::default()
            },
        );
        assert_eq!(select.highlighted, Some(SelectRow::Option(0)));
        keyboard(
            &mut select,
            TextEditState {
                move_down: 1,
                ..Default::default()
            },
        );
        assert_eq!(
            keyboard(
                &mut select,
                TextEditState {
                    submit: true,
                    ..Default::default()
                }
            ),
            SelectEvent::Changed(2)
        );
        assert_eq!(select.value(), Some("last"));
        assert!(!select.is_open());
    }

    #[test]
    fn keyboard_navigation_respects_filtered_empty_and_disabled_lists() {
        let mut select = Select::from_options(vec![
            SelectOption::new("one", "Visible one"),
            SelectOption::new("hidden", "Hidden"),
            SelectOption::new("two", "Visible two"),
            SelectOption::new("disabled", "Disabled").with_disabled(true),
        ]);
        select.set_show_search(true);
        select.set_open(true);
        keyboard(
            &mut select,
            TextEditState {
                insert: Some("Visible".into()),
                move_down: 1,
                ..Default::default()
            },
        );
        assert_eq!(select.highlighted, Some(SelectRow::Option(2)));
        keyboard(
            &mut select,
            TextEditState {
                delete: 1,
                insert: Some("Missing".into()),
                move_down: usize::MAX,
                ..Default::default()
            },
        );
        assert_eq!(select.highlighted, None);
        assert_eq!(select.selected(), None);
        keyboard(
            &mut select,
            TextEditState {
                delete: 1,
                insert: Some("Disabled".into()),
                move_to_end: true,
                ..Default::default()
            },
        );
        assert_eq!(select.highlighted, None);
        assert_eq!(select.selected(), None);
    }

    #[test]
    fn keyboard_starts_at_the_edge_when_open_options_arrive_late() {
        for (up, expected) in [(false, 0), (true, 2)] {
            let mut select = Select::from_options(vec![]);
            select.set_open(true);
            select.set_option_items(vec![
                SelectOption::new("a", "A"),
                SelectOption::new("b", "B"),
                SelectOption::new("c", "C"),
            ]);
            assert_eq!(select.highlighted, None);
            keyboard(
                &mut select,
                TextEditState {
                    move_up: usize::from(up),
                    move_down: usize::from(!up),
                    ..Default::default()
                },
            );
            assert_eq!(select.highlighted, Some(SelectRow::Option(expected)));
            assert_eq!(select.selected(), None);
        }
    }

    #[test]
    fn stable_value_survives_option_reordering() {
        let mut select = Select::from_options(vec![
            SelectOption::new("desktop", "Desktop"),
            SelectOption::new("web", "Web"),
        ]);
        select.set_value(Some("web"));
        select.set_option_items(vec![
            SelectOption::new("web", "Browser"),
            SelectOption::new("desktop", "Desktop"),
        ]);
        assert_eq!(select.value(), Some("web"));
        assert_eq!(
            select.selected_option().map(SelectOption::label),
            Some("Browser")
        );
    }

    #[test]
    fn disabled_option_cannot_be_selected() {
        let mut select = Select::from_options(vec![
            SelectOption::new("ready", "Ready"),
            SelectOption::new("soon", "Soon").with_disabled(true),
        ]);
        select.set_selected(Some(1));
        assert_eq!(select.selected(), None);
    }

    #[test]
    fn search_filters_by_label_and_value() {
        let mut select = Select::from_options(vec![
            SelectOption::new("desktop", "桌面端"),
            SelectOption::new("web", "浏览器"),
        ]);
        select.set_show_search(true);
        select.set_open(true);
        select.apply_search_edit(&TextEditState {
            insert: Some("web".into()),
            ..Default::default()
        });
        assert_eq!(select.filtered_indices(), vec![1]);
    }

    #[test]
    fn multi_select_toggles_items_keeps_popup_open_and_emits_selection_set() {
        let mut select = Select::from_options(vec![
            SelectOption::new("a", "Alpha"),
            SelectOption::new("b", "Beta"),
            SelectOption::new("c", "Gamma"),
            SelectOption::new("d", "Disabled").with_disabled(true),
        ]);
        select.set_multiple(true);
        select.set_allow_clear(true);
        select.layout(Vec2::ZERO, Vec2::new(220.0, 28.0));
        select.set_open(true);

        assert_eq!(select.commit(0), SelectEvent::Changed(0));
        assert!(select.is_open());
        assert_eq!(select.selected_values(), vec!["a"]);

        let ev = select.commit(2);
        assert_eq!(ev, SelectEvent::Changed(2));
        assert!(select.is_open());
        assert_eq!(select.selected_values(), vec!["a", "c"]);
        assert_eq!(select.display_text().0.as_ref(), "Alpha, Gamma");

        let update = select.event_update(ev);
        assert_eq!(update.actions.len(), 1);
        assert_eq!(update.actions[0].kind, UiActionKind::SelectionChanged);
        assert_eq!(
            update.actions[0].value,
            UiActionValue::SelectionSet {
                keys: vec![
                    UiSelectionKey::Text("a".into()),
                    UiSelectionKey::Text("c".into()),
                ],
                primary: Some(UiSelectionKey::Text("c".into())),
            }
        );

        // Disabled option cannot be toggled
        assert_eq!(select.commit(3), SelectEvent::None);

        // Re-clicking toggles off
        assert_eq!(select.commit(0), SelectEvent::Changed(0));
        assert_eq!(select.selected_values(), vec!["c"]);
        assert_eq!(select.display_text().0.as_ref(), "Gamma");

        // set_option_items preserves remaining selected values
        select.set_values(&["a", "b", "c"]);
        assert_eq!(
            select.display_text().0.as_ref(),
            "已选 3 项 · Alpha、Beta、Gamma"
        );
        select.set_option_items(vec![
            SelectOption::new("c", "Gamma2"),
            SelectOption::new("a", "Alpha2"),
        ]);
        assert_eq!(select.selected_values(), vec!["c", "a"]);

        // Clear empties all selections
        assert_eq!(select.clear_selection(), SelectEvent::Cleared);
        assert!(select.selected_indices().is_empty());
    }

    #[test]
    fn select_opens_only_once_per_press() {
        let mut select = Select::new(vec!["A".into()]);
        select.layout(Vec2::ZERO, Vec2::new(220.0, 32.0));
        let pressed = EventState {
            pointer: Some(PointerState {
                position: Vec2::new(10.0, 10.0),
                pressed: true,
                released: false,
            }),
            ..Default::default()
        };
        assert_eq!(
            select.update_interaction(pressed.clone()),
            SelectEvent::Opened
        );
        assert_eq!(select.update_interaction(pressed), SelectEvent::None);
        assert!(select.is_open());
    }

    #[test]
    fn select_popup_auto_clamps_to_viewport_and_scrolls_to_bottom_option() {
        let options: Vec<String> = (0..18).map(|i| format!("Font {i}")).collect();
        let mut select = Select::new(options);
        select.set_available_bounds(Rect::from_min_max(Vec2::ZERO, Vec2::new(400.0, 220.0)));
        select.layout(Vec2::new(10.0, 10.0), Vec2::new(200.0, 30.0));
        select.set_open(true);

        let popup = select.popup_bounds().expect("popup should be open");
        assert!(
            popup.max.y <= 220.0,
            "popup must clamp within viewport height"
        );
        assert!(
            select.is_popup_scrollable(),
            "overflowing popup must enable scrolling"
        );
        assert!(
            select.popup_scrollbar_metrics().is_some(),
            "scrollable popup must expose scrollbar metrics"
        );

        // Wheel scroll to the bottom and verify the last option becomes reachable
        let center = Vec2::new(
            (popup.min.x + popup.max.x) * 0.5,
            (popup.min.y + popup.max.y) * 0.5,
        );
        for _ in 0..20 {
            select.scroll_popup(center, -120.0);
        }
        assert!(
            select
                .row_bounds
                .iter()
                .any(|(row, _)| *row == SelectRow::Option(17)),
            "bottom-most option must be reachable after scrolling"
        );
    }

    #[test]
    fn select_popup_expands_width_for_long_options_and_omits_scrollbar_when_space_suffices() {
        let mut select = Select::new(vec![
            "Regular".into(),
            "Microsoft YaHei Semibold Extra Wide Label".into(),
            "Bold".into(),
        ]);
        select.set_available_bounds(Rect::from_min_max(Vec2::ZERO, Vec2::new(500.0, 400.0)));
        select.layout(Vec2::new(10.0, 10.0), Vec2::new(96.0, 28.0));
        select.set_open(true);

        let popup = select.popup_bounds().expect("popup should be open");
        assert_eq!(
            select.visible_rows, 3,
            "all rows should be visible when vertical space suffices"
        );
        assert!(
            !select.is_popup_scrollable(),
            "scrollbar must stay hidden when all rows fit"
        );
        assert!(select.popup_scrollbar_metrics().is_none());
        assert!(
            popup.width() > 96.0 && popup.width() <= 500.0,
            "popup width should expand beyond narrow trigger to fit option labels: {:?}",
            popup
        );
    }
}
