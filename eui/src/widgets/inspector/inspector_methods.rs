//! Inspector 分类与属性管理、搜索过滤、重置及值同步方法实现。

use super::*;

impl Inspector {
    /// 按默认主题创建空属性面板，标题与筛选控件沿同一保留树建立。
    pub fn new(title: impl Into<String>) -> Self {
        Self::themed(
            title.into(),
            InspectorStyle::from_theme(&Theme::default()),
            true,
        )
    }

    /// 以显式视觉样式创建属性面板，不自动跟随主题。
    pub fn with_style(title: impl Into<String>, style: InspectorStyle) -> Self {
        Self::themed(title.into(), style, false)
    }

    pub(super) fn themed(title: String, style: InspectorStyle, theme_managed: bool) -> Self {
        let theme = Theme::default();
        let subtitle = "检查并编辑当前选择".to_owned();
        let header = InspectorHeader::new(title.clone(), subtitle.clone(), style);
        let mut scroll = ScrollView::with_content(Box::new(Collapse::new()));
        scroll.set_padding(Vec2::ZERO);
        scroll.set_allow_horizontal_scroll(false);
        apply_scroll_style(&mut scroll, style);
        let mut empty = Typography::paragraph("未选择对象");
        empty.set_tone(TypographyTone::Secondary);
        let mut inspector = Self {
            id: Uuid::new_v4(),
            title,
            subtitle,
            empty_message: "未选择对象".into(),
            categories: Vec::new(),
            style,
            applied_style: style,
            theme,
            theme_managed,
            declarative_managed: false,
            header,
            scroll,
            empty,
            empty_visible: true,
            search_query: String::new(),
            filter: InspectorFilter::All,
            show_advanced: false,
            locked: false,
            active_editor: None,
            bounds: zero_rect(),
            dirty: true,
            layout_dirty: true,
        };
        inspector.apply_composite_style();
        inspector.rebuild_body();
        inspector
    }

    /// 返回当前标题文本。
    pub fn title(&self) -> &str {
        &self.title
    }

    /// 静默更新标题投影与标题控件，并请求布局。
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = title.into();
        self.header.set_title(self.title.clone());
        self.layout_dirty = true;
        self.dirty = true;
    }

    /// 返回当前副标题文本。
    pub fn subtitle(&self) -> &str {
        &self.subtitle
    }

    /// 静默更新副标题投影与标题控件，并请求布局。
    pub fn set_subtitle(&mut self, subtitle: impl Into<String>) {
        self.subtitle = subtitle.into();
        self.header.set_subtitle(self.subtitle.clone());
        self.layout_dirty = true;
        self.dirty = true;
    }

    /// 更新空状态提示并请求重新布局。
    pub fn set_empty_message(&mut self, message: impl Into<String>) {
        self.empty_message = message.into();
        self.empty.set_text(self.empty_message.clone());
        self.layout_dirty = true;
        self.dirty = true;
    }

    /// 锁定时忽略替换；否则按稳定 key 保留分类展开与属性收藏，清除活动编辑器并重建正文。
    pub fn set_categories(&mut self, mut categories: Vec<InspectorCategory>) {
        if self.locked {
            return;
        }
        let expanded = self
            .categories
            .iter()
            .map(|category| (category.key.clone(), category.expanded))
            .collect::<BTreeMap<_, _>>();
        let favorites = self
            .categories
            .iter()
            .flat_map(|category| &category.properties)
            .map(|property| (property.key.clone(), property.favorite))
            .collect::<BTreeMap<_, _>>();
        for category in &mut categories {
            if let Some(previous) = expanded.get(&category.key) {
                category.expanded = *previous;
            }
            for property in &mut category.properties {
                if let Some(previous) = favorites.get(&property.key) {
                    property.favorite = *previous;
                }
                property.value.normalize_choice();
                if let Some(default) = &mut property.default_value {
                    if property.value.matches_type(default) {
                        default.normalize_choice();
                    } else {
                        property.default_value = None;
                    }
                }
            }
        }
        self.categories = categories;
        self.active_editor = None;
        self.rebuild_body();
    }

    pub fn categories(&self) -> &[InspectorCategory] {
        &self.categories
    }

    /// 清空属性分类与活动编辑器，并重建空状态正文。
    pub fn clear(&mut self) {
        self.categories.clear();
        self.active_editor = None;
        self.rebuild_body();
    }

    pub fn categories_len(&self) -> usize {
        self.categories.len()
    }

    pub fn visible_property_count(&self) -> usize {
        self.categories
            .iter()
            .flat_map(|category| &category.properties)
            .filter(|property| self.property_visible(property))
            .count()
    }

    pub fn search_query(&self) -> &str {
        &self.search_query
    }

    /// 静默同步搜索框与查询条件，只在变化时重建可见正文。
    pub fn set_search_query(&mut self, query: impl Into<String>) {
        let query = query.into();
        if self.search_query != query {
            self.search_query = query;
            self.header.set_search_query(self.search_query.clone());
            self.reconcile_visible_rows();
        }
    }

    pub fn filter(&self) -> InspectorFilter {
        self.filter
    }

    /// 静默切换全部／已修改／收藏筛选，只在变化时重建正文。
    pub fn set_filter(&mut self, filter: InspectorFilter) {
        if self.filter != filter {
            self.filter = filter;
            self.header.set_filter(filter);
            self.reconcile_visible_rows();
        }
    }

    pub fn show_advanced(&self) -> bool {
        self.show_advanced
    }

    /// 静默同步高级项开关，只在变化时重建可见正文。
    pub fn set_show_advanced(&mut self, show: bool) {
        if self.show_advanced != show {
            self.show_advanced = show;
            self.header.set_show_advanced(show);
            self.reconcile_visible_rows();
        }
    }

    pub fn is_locked(&self) -> bool {
        self.locked
    }

    /// 同步标题锁定开关并请求绘制；锁定期间拒绝分类替换。
    pub fn set_locked(&mut self, locked: bool) {
        if self.locked != locked {
            self.locked = locked;
            self.header.set_locked(locked);
            self.dirty = true;
        }
    }

    /// 静默展开全部分类并重建正文，不报告用户分类切换事件。
    pub fn expand_all(&mut self) {
        for category in &mut self.categories {
            category.expanded = true;
        }
        self.rebuild_body();
    }

    /// 静默收起全部分类并重建正文，分类投影仍保留。
    pub fn collapse_all(&mut self) {
        for category in &mut self.categories {
            category.expanded = false;
        }
        self.rebuild_body();
    }

    /// 按稳定 key 静默更新属性投影与编辑器；未知 key、类型不匹配或相同值返回 false。
    /// Choice 同步有序选项和下标；越界下标夹到末项，空列表用下标 0 表示无选择。
    pub fn set_property_value(&mut self, key: &str, mut value: InspectorValue) -> bool {
        let Some(property) = self.find_property_mut(key) else {
            return false;
        };
        if !property.value.matches_type(&value) {
            return false;
        }
        value.normalize_choice();
        if property.value == value {
            return false;
        }
        let was_modified = property.is_modified();
        property.value = value.clone();
        let changed_modified = was_modified != property.is_modified();
        let mut layout_changed = false;
        self.for_each_row_mut(|row| {
            if row.key() == key {
                layout_changed = row.set_value(value.clone());
            }
        });
        if changed_modified && self.filter == InspectorFilter::Modified {
            self.reconcile_visible_rows();
        }
        self.layout_dirty |= layout_changed;
        self.dirty = true;
        true
    }

    pub fn has_text_focus(&self) -> bool {
        self.header.has_text_focus()
            || self
                .active_editor
                .as_ref()
                .is_some_and(|(key, _)| self.row_has_text_focus(key))
    }

    /// 执行 blur 并丢弃其返回事件；需要消费最终值时应直接调用 blur。
    pub fn clear_focus(&mut self) {
        let _ = self.blur();
    }

    /// 清除搜索及活动编辑器焦点，汇总各行失焦后的最终值并返回属性回执。
    pub fn blur(&mut self) -> InspectorResponse {
        self.header.clear_focus();
        self.active_editor = None;
        let mut pending = Vec::new();
        self.for_each_row_mut(|row| {
            let update = row.clear_focus();
            if update.value.is_some() {
                pending.push((row.key().to_owned(), update));
            }
        });
        self.apply_row_updates(pending)
    }

    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &InspectorStyle {
        &self.style
    }

    /// 取得完整可变样式并退出主题与声明式样式管理；访问即请求布局与绘制，即使调用方不改值。
    pub fn style_mut(&mut self) -> &mut InspectorStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.style
    }

    /// 推进标题、滚动区和属性行的交互，按稳定 key 汇总变化回执。
    pub fn update_interaction(&mut self, interaction: EventState) -> InspectorResponse {
        self.sync_composite_style();
        let header_update = self.header.manual_update(interaction.clone());
        self.sync_header_state(header_update);
        let body_interaction = self.body_interaction(interaction.clone());
        let collapse_event = self
            .collapse_mut()
            .and_then(|collapse| collapse.update_interaction(body_interaction.clone()));
        let mut response = InspectorResponse::default();
        if let Some(event) = collapse_event {
            self.set_category_expanded(&event.key, event.expanded);
            response.events.push(InspectorEvent::CategoryToggled {
                key: event.key,
                expanded: event.expanded,
            });
        }
        if let Some(pointer) = body_interaction.pointer
            && pointer.pressed
        {
            self.active_editor = self.editor_at(pointer.position);
        }
        let active = self.active_editor.clone();
        let mut pending = Vec::new();
        self.for_each_visible_row_mut(|row| {
            let focused = active.as_ref().is_some_and(|(key, _)| key == row.key());
            let update = row.manual_update(body_interaction.clone(), focused);
            if update.value.is_some() || update.submitted || update.favorite_changed {
                pending.push((row.key().to_owned(), update));
            }
        });
        response
            .events
            .extend(self.apply_row_updates(pending).events);
        response
    }

    pub(super) fn body_interaction(&self, mut interaction: EventState) -> EventState {
        if let Some(pointer) = &mut interaction.pointer
            && contains(self.scroll.viewport_rect(), pointer.position)
        {
            pointer.position += self.scroll.scroll_offset();
        }
        interaction
    }

    pub(super) fn sync_header_state(&mut self, update: HeaderUpdate) {
        self.search_query = self.header.search_query().to_owned();
        self.filter = self.header.filter();
        self.show_advanced = self.header.show_advanced();
        self.locked = self.header.locked();
        if update.needs_rebuild() {
            self.reconcile_visible_rows();
        } else if update.locked_changed {
            self.dirty = true;
        }
    }

    pub(super) fn property_visible(&self, property: &InspectorProperty) -> bool {
        if property.advanced && !self.show_advanced {
            return false;
        }
        let filter_matches = match self.filter {
            InspectorFilter::All => true,
            InspectorFilter::Modified => property.is_modified(),
            InspectorFilter::Favorites => property.favorite,
        };
        if !filter_matches {
            return false;
        }
        let query = self.search_query.trim().to_lowercase();
        query.is_empty()
            || crate::widgets::text_helpers::contains_ignore_case(&property.key, &query)
            || crate::widgets::text_helpers::contains_ignore_case(&property.label, &query)
            || property.description.as_ref().is_some_and(|description| {
                crate::widgets::text_helpers::contains_ignore_case(description, &query)
            })
    }

    pub(super) fn rebuild_body(&mut self) {
        let mut collapse = Collapse::with_style(collapse_style(self.style));
        collapse.set_size(CollapseSize::Small);
        collapse.set_bordered(false);
        collapse.set_ghost(false);
        for category in &self.categories {
            let visible = category
                .properties
                .iter()
                .filter(|property| self.property_visible(property))
                .cloned()
                .collect::<Vec<_>>();
            if visible.is_empty() {
                continue;
            }
            let mut rows = VBox::new();
            rows.set_padding(Vec2::ZERO);
            rows.set_spacing(self.style.row_spacing);
            let visible_count = visible.len();
            for property in visible {
                rows.push(InspectorPropertyRow::new(property, self.style, &self.theme));
            }
            let mut item = CollapseItem::new(&category.key, &category.label, rows)
                .with_expanded(category.expanded);
            item.set_extra(visible_count.to_string());
            collapse
                .add_item(item)
                .expect("Inspector category keys must be non-empty and unique");
        }
        self.empty_visible = collapse.items().is_empty();
        self.scroll.set_content(Box::new(collapse));
        self.layout_dirty = true;
        self.dirty = true;
    }

    /// Filter changes are projections of the current selection, not a fresh selection. Keep
    /// every surviving category and row instance so focus, editor buffers and overlays stay owned.
    pub(super) fn reconcile_visible_rows(&mut self) {
        let projected: Vec<_> = self
            .categories
            .iter()
            .filter_map(|category| {
                let rows: Vec<_> = category
                    .properties
                    .iter()
                    .filter(|property| self.property_visible(property))
                    .collect();
                (!rows.is_empty()).then_some((category, rows))
            })
            .collect();
        let matches =
            self.collapse().is_some_and(|collapse| {
                collapse.items().len() == projected.len()
                    && collapse.items().iter().zip(&projected).all(
                        |(item, (category, expected))| {
                            item.key() == category.key
                                && inspector_rows(item)
                                    .children()
                                    .iter()
                                    .map(|row| inspector_row_key(row.as_ref()))
                                    .eq(expected.iter().map(|property| property.key.as_str()))
                        },
                    )
            });
        if matches {
            return;
        }
        if self.active_editor.as_ref().is_some_and(|(key, _)| {
            !projected
                .iter()
                .any(|(_, rows)| rows.iter().any(|property| &property.key == key))
        }) {
            self.active_editor = None;
        }
        let style = self.style;
        let theme = self.theme;
        let collapse = self
            .scroll
            .content_mut_untracked()
            .and_then(|content| content.as_any_mut().downcast_mut::<Collapse>())
            .expect("Inspector owns its Collapse");
        collapse.reconcile_items(|old| {
            let mut old: BTreeMap<_, _> = old
                .into_iter()
                .map(|item| (item.key().to_owned(), item))
                .collect();
            projected
                .into_iter()
                .map(|(category, desired)| {
                    let mut item = old.remove(&category.key).unwrap_or_else(|| {
                        let mut rows = VBox::new();
                        rows.set_padding(Vec2::ZERO);
                        rows.set_spacing(style.row_spacing);
                        CollapseItem::new(&category.key, &category.label, rows)
                            .with_expanded(category.expanded)
                    });
                    let rows = item
                        .content_mut()
                        .as_any_mut()
                        .downcast_mut::<VBox>()
                        .expect("Inspector owns each row list");
                    let old_ids: BTreeMap<_, _> = rows
                        .children()
                        .iter()
                        .map(|row| (inspector_row_key(row.as_ref()).to_owned(), row.id()))
                        .collect();
                    let order: Vec<_> = desired
                        .iter()
                        .map(|property| {
                            old_ids.get(&property.key).copied().unwrap_or_else(|| {
                                rows.push(InspectorPropertyRow::new(
                                    (**property).clone(),
                                    style,
                                    &theme,
                                ))
                            })
                        })
                        .collect();
                    let retained: BTreeSet<_> = order.iter().copied().collect();
                    for id in old_ids.into_values().filter(|id| !retained.contains(id)) {
                        rows.remove_child(id);
                    }
                    rows.reorder_children(&order)
                        .expect("order covers all surviving Inspector rows");
                    item.set_extra(order.len().to_string());
                    item
                })
                .collect()
        });
        self.empty_visible = collapse.items().is_empty();
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub(super) fn apply_composite_style(&mut self) {
        self.header.apply_style(self.style, &self.theme);
        apply_scroll_style(&mut self.scroll, self.style);
        *self.empty.style_mut() = empty_style(self.style, &self.theme);
        let collapse_style = collapse_style(self.style);
        if let Some(collapse) = self.collapse_mut() {
            *collapse.style_mut() = collapse_style;
        }
        let style = self.style;
        let theme = self.theme;
        self.for_each_row_mut(|row| row.apply_style(style, &theme));
        self.applied_style = self.style;
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub(super) fn sync_composite_style(&mut self) {
        if self.style != self.applied_style {
            self.apply_composite_style();
        }
    }

    pub(super) fn collapse(&self) -> Option<&Collapse> {
        self.scroll
            .content()
            .and_then(|content| content.as_any().downcast_ref::<Collapse>())
    }

    pub(super) fn collapse_mut(&mut self) -> Option<&mut Collapse> {
        self.scroll
            .content_mut_untracked()
            .and_then(|content| content.as_any_mut().downcast_mut::<Collapse>())
    }

    pub(super) fn for_each_row(&self, mut visitor: impl FnMut(&InspectorPropertyRow)) {
        let Some(collapse) = self.collapse() else {
            return;
        };
        for item in collapse.items() {
            let Some(rows) = item.content().as_any().downcast_ref::<VBox>() else {
                continue;
            };
            for child in rows.children() {
                if let Some(row) = child.as_any().downcast_ref::<InspectorPropertyRow>() {
                    visitor(row);
                }
            }
        }
    }

    pub(super) fn for_each_row_mut(&mut self, mut visitor: impl FnMut(&mut InspectorPropertyRow)) {
        let Some(collapse) = self.collapse_mut() else {
            return;
        };
        for item in collapse.items_mut() {
            let Some(rows) = item.content_mut().as_any_mut().downcast_mut::<VBox>() else {
                continue;
            };
            for child in rows.children_mut() {
                if let Some(row) = child.as_any_mut().downcast_mut::<InspectorPropertyRow>() {
                    visitor(row);
                }
            }
        }
    }

    pub(super) fn for_each_visible_row_mut(&mut self, mut visitor: impl FnMut(&mut InspectorPropertyRow)) {
        let Some(collapse) = self.collapse_mut() else {
            return;
        };
        for item in collapse.items_mut() {
            if !item.is_expanded() {
                continue;
            }
            let Some(rows) = item.content_mut().as_any_mut().downcast_mut::<VBox>() else {
                continue;
            };
            for child in rows.children_mut() {
                if let Some(row) = child.as_any_mut().downcast_mut::<InspectorPropertyRow>() {
                    visitor(row);
                }
            }
        }
    }

    pub(super) fn row_has_text_focus(&self, key: &str) -> bool {
        let mut result = false;
        self.for_each_row(|row| {
            if row.key() == key {
                result = row.has_text_focus();
            }
        });
        result
    }

    pub(super) fn editor_at(&self, position: Vec2) -> Option<(String, usize)> {
        let mut result = None;
        self.for_each_row(|row| {
            if result.is_none()
                && let Some(component) = row.editor_component_at(position)
            {
                result = Some((row.key().to_owned(), component));
            }
        });
        result
    }

    pub(super) fn find_property_mut(&mut self, key: &str) -> Option<&mut InspectorProperty> {
        self.categories
            .iter_mut()
            .flat_map(|category| &mut category.properties)
            .find(|property| property.key == key)
    }

    pub(super) fn set_category_expanded(&mut self, key: &str, expanded: bool) {
        if let Some(category) = self
            .categories
            .iter_mut()
            .find(|category| category.key == key)
        {
            category.expanded = expanded;
        }
        if !expanded {
            self.dismiss_category(key);
        }
    }

    pub(super) fn dismiss_category(&mut self, key: &str) {
        let Some(collapse) = self.collapse_mut() else {
            return;
        };
        let Some(item) = collapse.item_mut(key) else {
            return;
        };
        let Some(rows) = item.content_mut().as_any_mut().downcast_mut::<VBox>() else {
            return;
        };
        for child in rows.children_mut() {
            if let Some(row) = child.as_any_mut().downcast_mut::<InspectorPropertyRow>() {
                row.dismiss_transient();
            }
        }
    }

    pub(super) fn sync_category_expansion(&mut self) -> Vec<InspectorEvent> {
        // A category filtered out of the body keeps its previous expanded state.
        let active = self
            .collapse()
            .map(|collapse| {
                collapse
                    .items()
                    .iter()
                    .map(|item| (item.key().to_owned(), item.is_expanded()))
                    .collect::<BTreeMap<_, _>>()
            })
            .unwrap_or_default();
        let mut events = Vec::new();
        let mut collapsed = Vec::new();
        for category in &mut self.categories {
            let Some(&expanded) = active.get(&category.key) else {
                continue;
            };
            if category.expanded != expanded {
                category.expanded = expanded;
                events.push(InspectorEvent::CategoryToggled {
                    key: category.key.clone(),
                    expanded,
                });
                if !expanded {
                    collapsed.push(category.key.clone());
                }
            }
        }
        for key in collapsed {
            self.dismiss_category(&key);
        }
        events
    }

    pub(super) fn apply_row_updates(&mut self, updates: Vec<(String, RowUpdate)>) -> InspectorResponse {
        let mut response = InspectorResponse::default();
        let mut reconcile = false;
        let filter_modified = self.filter == InspectorFilter::Modified;
        for (key, update) in updates {
            self.layout_dirty |= update.layout_changed;
            if let Some(value) = update.value {
                if let Some(property) = self.find_property_mut(&key) {
                    let was_modified = property.is_modified();
                    property.value = value.clone();
                    reconcile |= filter_modified && was_modified != property.is_modified();
                }
                response.events.push(InspectorEvent::ValueChanged {
                    key: key.clone(),
                    value,
                });
            }
            if update.submitted {
                response
                    .events
                    .push(InspectorEvent::Submitted { key: key.clone() });
            }
            if update.favorite_changed {
                let mut favorite = None;
                self.for_each_row(|row| {
                    if row.key() == key {
                        favorite = Some(row.favorite());
                    }
                });
                if let (Some(property), Some(favorite)) = (self.find_property_mut(&key), favorite) {
                    property.favorite = favorite;
                }
                reconcile |= self.filter == InspectorFilter::Favorites;
            }
        }
        if reconcile {
            self.reconcile_visible_rows();
        }
        response
    }

    pub(super) fn sync_routed_children(&mut self, target: WidgetId, event: &UiEvent) -> InspectorResponse {
        let header_update = HeaderUpdate {
            search_changed: self.search_query != self.header.search_query(),
            filter_changed: self.filter != self.header.filter(),
            advanced_changed: self.show_advanced != self.header.show_advanced(),
            locked_changed: self.locked != self.header.locked(),
        };
        self.sync_header_state(header_update);
        let mut pending = Vec::new();
        self.for_each_row_mut(|row| {
            let update = row.sync_after_routed_event(target, event);
            if update.value.is_some() || update.submitted || update.favorite_changed {
                pending.push((row.key().to_owned(), update));
            }
        });
        let mut response = self.apply_row_updates(pending);
        response.events.extend(self.sync_category_expansion());
        response
    }

    pub(super) fn emit_response(&self, ctx: &mut EventContext<'_>, response: InspectorResponse) {
        let active_keys = self
            .categories
            .iter()
            .filter(|category| category.expanded)
            .map(|category| category.key.clone())
            .collect::<Vec<_>>();
        for event in response.events {
            match event {
                InspectorEvent::ValueChanged { key, value } => ctx.emit_action_value(
                    UiActionKind::ValueChanged,
                    UiActionValue::Property {
                        key,
                        value: inspector_action_value(value),
                    },
                ),
                InspectorEvent::CategoryToggled { key, expanded } => ctx.emit_action_value(
                    if expanded {
                        UiActionKind::Expanded
                    } else {
                        UiActionKind::Collapsed
                    },
                    UiActionValue::Expansion {
                        key,
                        active_keys: active_keys.clone(),
                    },
                ),
                InspectorEvent::Submitted { key } => {
                    ctx.emit_action_value(UiActionKind::Submitted, UiActionValue::Text(key));
                }
            }
        }
    }
}


impl Inspector {
    pub(super) fn apply_resolved_style(&mut self, style: InspectorStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: InspectorStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}


impl Inspector {
    #[cfg(test)]
    pub(super) fn apply_event_state_for_test(&mut self, interaction: EventState) -> WidgetUpdate {
        let response = self.update_interaction(interaction);
        let layout_requested = response
            .events
            .iter()
            .any(|event| matches!(event, InspectorEvent::CategoryToggled { .. }));
        let actions = response
            .events
            .into_iter()
            .map(|event| inspector_event_action(self.id, event, &self.categories))
            .collect();
        WidgetUpdate {
            actions,
            layout_requested,
            ..WidgetUpdate::default()
        }
    }

    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

