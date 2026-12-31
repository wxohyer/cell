//! Select 控件核心状态、选项/分组管理、键盘导航与弹层几何计算。

use super::*;

impl Select {
    /// AX 虚拟行与有界 Inspector 观察均从此保留选项派生选择身份和状态，
    /// 不通过翻译后的标签映射。
    pub(super) fn semantics_option(&self, index: usize) -> (&SelectOption, bool, bool) {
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

    pub(super) fn themed(options: Vec<SelectOption>, style: SelectStyle, theme_managed: bool) -> Self {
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
            search_preedit: String::new(),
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
            content_revision: 0,
            popup_width_cache: None,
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

    pub(super) fn field_icon_rect(&self) -> Option<Rect> {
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

    pub(super) fn has_selection(&self) -> bool {
        if self.multiple {
            !self.selected_indices.is_empty()
        } else {
            self.selected.is_some()
        }
    }

    pub(super) fn field_action_space(&self) -> f32 {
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
        self.content_revision = self.content_revision.wrapping_add(1);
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
        self.content_revision = self.content_revision.wrapping_add(1);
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
                self.search_preedit.clear();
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
                self.search_preedit.clear();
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

    pub(super) fn filtered_indices(&self) -> Vec<usize> {
        let query = self.search_query.trim().to_lowercase();
        self.options
            .iter()
            .enumerate()
            .filter_map(|(index, option)| {
                (query.is_empty()
                    || super::super::text_helpers::contains_ignore_case(&option.label, &query)
                    || super::super::text_helpers::contains_ignore_case(&option.value, &query))
                .then_some(index)
            })
            .collect()
    }

    pub(super) fn popup_rows(&self) -> Vec<SelectRow> {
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

    pub(super) fn refresh_popup_rows(&mut self, highlighted_id: Option<WidgetId>) {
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

    pub(super) fn is_searching(&self) -> bool {
        !self.search_query.trim().is_empty()
    }

    pub(super) fn group_is_expanded(&self, index: usize) -> bool {
        self.is_searching() || self.group_states[index].expanded
    }

    pub(super) fn row_is_enabled(&self, row: SelectRow) -> bool {
        match row {
            SelectRow::Group(_) => !self.is_searching(),
            SelectRow::Option(index) => !self.options[index].disabled,
        }
    }

    pub(super) fn row_semantic_id(&self, row: SelectRow) -> WidgetId {
        match row {
            SelectRow::Group(index) => self.group_states[index].semantic_id,
            SelectRow::Option(index) => self.option_semantic_ids[index],
        }
    }

    pub(super) fn first_visible_enabled(&self) -> Option<SelectRow> {
        self.rows
            .iter()
            .copied()
            .find(|&row| self.row_is_enabled(row))
    }

    pub(super) fn is_popup_scrollable(&self) -> bool {
        self.visible_rows > 0 && self.rows.len() > self.visible_rows
    }

    pub(super) fn popup_scrollbar_metrics(&self) -> Option<(Rect, Rect)> {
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

    pub(super) fn popup_scrollbar_hit_rect(&self) -> Option<Rect> {
        let (track, _) = self.popup_scrollbar_metrics()?;
        Some(Rect::from_min_max(
            Vec2::new(
                (self.popup_bounds.max.x - 10.0).min(track.min.x),
                self.popup_bounds.min.y,
            ),
            Vec2::new(self.popup_bounds.max.x, self.popup_bounds.max.y),
        ))
    }

    pub(super) fn scroll_popup_to_pointer_y(&mut self, pointer_y: f32) -> bool {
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

    pub(super) fn popup_content_width(&mut self, scrollable: bool) -> f32 {
        let stamp = super::super::widget::font_measurement_stamp();
        if let Some(cache) = &self.popup_width_cache
            && cache.content_revision == self.content_revision
            && cache.rows == self.rows
            && cache.scrollable == scrollable
            && cache.multiple == self.multiple
            && cache.font_size == self.style.font_size
            && cache.option_height == self.style.option_height
            && cache.popup_padding_x == self.style.popup_padding.x
            && cache.option_padding_x == self.style.option_padding.x
            && cache.empty_text == self.style.empty_text
            && cache.stamp == stamp
        {
            return cache.width;
        }
        let width = self.measure_popup_content_width(scrollable);
        match &mut self.popup_width_cache {
            Some(cache) => {
                cache.content_revision = self.content_revision;
                cache.rows.clear();
                cache.rows.extend_from_slice(&self.rows);
                cache.scrollable = scrollable;
                cache.multiple = self.multiple;
                cache.font_size = self.style.font_size;
                cache.option_height = self.style.option_height;
                cache.popup_padding_x = self.style.popup_padding.x;
                cache.option_padding_x = self.style.option_padding.x;
                cache.empty_text.clear();
                cache.empty_text.push_str(&self.style.empty_text);
                cache.stamp = stamp;
                cache.width = width;
            }
            None => {
                self.popup_width_cache = Some(PopupContentWidthCache {
                    content_revision: self.content_revision,
                    rows: self.rows.clone(),
                    scrollable,
                    multiple: self.multiple,
                    font_size: self.style.font_size,
                    option_height: self.style.option_height,
                    popup_padding_x: self.style.popup_padding.x,
                    option_padding_x: self.style.option_padding.x,
                    empty_text: self.style.empty_text.clone(),
                    stamp,
                    width,
                });
            }
        }
        width
    }

    pub(super) fn measure_popup_content_width(&self, scrollable: bool) -> f32 {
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
        let group_keys: BTreeMap<&str, ()> =
            self.groups.iter().map(|group| (group.key(), ())).collect();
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
                        .is_some_and(|key| group_keys.contains_key(key));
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

    pub(super) fn update_popup_bounds(&mut self) {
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

    pub(super) fn refresh_row_geometry(&mut self) {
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

    pub(super) fn reveal_highlight(&mut self) {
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

    pub(super) fn scroll_popup(&mut self, position: Vec2, delta: f32) -> bool {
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

    pub(super) fn hit_row(&self, position: Vec2) -> Option<SelectRow> {
        self.row_bounds
            .iter()
            .find_map(|(row, rect)| rect_contains(*rect, position).then_some(*row))
    }

    pub(super) fn apply_search_edit(&mut self, edit: &TextEditState) -> bool {
        if !self.show_search || !self.open {
            return false;
        }
        if let Some(preedit) = &edit.preedit
            && self.search_preedit != *preedit
        {
            self.search_preedit.clone_from(preedit);
            self.dirty = true;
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
            self.search_preedit.clear();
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
    pub(super) fn clear_selection(&mut self) -> SelectEvent {
        if self.has_selection() {
            self.selected = None;
            self.selected_indices.clear();
            self.dirty = true;
            SelectEvent::Cleared
        } else {
            SelectEvent::None
        }
    }

    pub(super) fn navigate_options(&mut self, edit: &TextEditState) {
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
    pub(super) fn commit(&mut self, index: usize) -> SelectEvent {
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

    pub(super) fn set_group_expanded(&mut self, index: usize, expanded: bool) {
        if !self.is_searching() && self.group_states[index].expanded != expanded {
            self.group_states[index].expanded = expanded;
            let id = self.group_states[index].semantic_id;
            self.refresh_popup_rows(Some(id));
            self.dirty = true;
        }
    }

    pub(super) fn activate_row(&mut self, row: SelectRow) -> SelectEvent {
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
            if !self.focused && !self.search_preedit.is_empty() {
                self.search_preedit.clear();
            }
            self.dirty = true;
        }
        if !self.enabled {
            self.search_preedit.clear();
            self.pointer_down = interaction.pointer.is_some_and(|pointer| pointer.pressed);
            return SelectEvent::None;
        }

        if let Some(edit) = interaction.text_edit.as_ref() {
            self.apply_search_edit(edit);
            let composing = self.show_search && self.open && !self.search_preedit.is_empty();
            if !composing {
                self.navigate_options(edit);
                if edit.submit
                    && self.open
                    && let Some(row) = self.highlighted.or_else(|| self.first_visible_enabled())
                {
                    return self.activate_row(row);
                }
            }
        }

        let block_space_activate = self.open
            && self.show_search
            && (!self.search_preedit.is_empty() || !self.search_query.is_empty());
        if interaction.activate && self.focused && !block_space_activate {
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

    pub(super) fn selected_summary_text(&self) -> Option<Cow<'_, str>> {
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

    pub(super) fn display_text(&self) -> (Cow<'_, str>, Color32) {
        if self.open
            && self.show_search
            && (!self.search_query.is_empty() || !self.search_preedit.is_empty())
        {
            if self.search_preedit.is_empty() {
                (Cow::Borrowed(&self.search_query), self.style.text_color)
            } else if self.search_query.is_empty() {
                (Cow::Borrowed(&self.search_preedit), self.style.text_color)
            } else {
                (
                    Cow::Owned(format!("{}{}", self.search_query, self.search_preedit)),
                    self.style.text_color,
                )
            }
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
    pub(super) fn event_update(&self, event: SelectEvent) -> WidgetUpdate {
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


impl Select {
    /// 应用已解析样式；相同值保持不动，按布局字段差异区分 Layout 与 Paint 失效。
    pub(super) fn apply_resolved_style(&mut self, style: SelectStyle) {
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


impl Select {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

