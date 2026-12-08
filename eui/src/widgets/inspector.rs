//! UE 风格的 Details/Inspector 组合面板。
//!
//! 分类复用 [`Collapse`]，值编辑复用 EUI 标准控件，标签与只读值复用 [`Typography`]。
//! 应用持有模型所有权，通过稳定属性 key 交换变化。

use crate::widgets::widget::WidgetExt;
use std::collections::{BTreeMap, BTreeSet};

use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::{
    Collapse, CollapseItem, CollapseSize, CollapseStyle, ScrollView, Typography, TypographyStyle,
    TypographyTone, UiActionKind, UiActionValue, UiPropertyValue, VBox,
    inspector_composite::{HeaderUpdate, InspectorHeader, InspectorPropertyRow, RowUpdate},
    widget::{
        EventContext, EventState, LayoutConstraints, SemanticsRole, UiEvent, UiEventPhase, Widget,
        WidgetId, WidgetInvalidation, WidgetSemantics, WidgetUpdate,
    },
};
use crate::{layout::panel::ScrollbarStyle, renderer::Renderer, style::Theme};

/// 描述属性行可呈现的类型化值及选择项，实际模型由应用持有。
#[derive(Clone, Debug, PartialEq)]
pub enum InspectorValue {
    Text(String),
    Number(f64),
    Boolean(bool),
    Vector2([f64; 2]),
    Vector3([f64; 3]),
    Choice {
        selected: usize,
        options: Vec<String>,
    },
    ReadOnly(String),
}

impl InspectorValue {
    fn matches_type(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }

    fn normalize_choice(&mut self) {
        if let Self::Choice { selected, options } = self {
            *selected = (*selected).min(options.len().saturating_sub(1));
        }
    }
}

/// 保存属性行的稳定 key、当前投影值、默认值及编辑限制。
#[derive(Clone, Debug, PartialEq)]
pub struct InspectorProperty {
    pub key: String,
    pub label: String,
    pub description: Option<String>,
    pub value: InspectorValue,
    pub default_value: Option<InspectorValue>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: f64,
    pub favorite: bool,
    pub advanced: bool,
    pub enabled: bool,
}

impl InspectorProperty {
    /// 创建具有稳定 key 的属性投影，默认可编辑、非高级且未收藏。
    pub fn new(key: impl Into<String>, label: impl Into<String>, value: InspectorValue) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            description: None,
            value,
            default_value: None,
            min: None,
            max: None,
            step: 1.0,
            favorite: false,
            advanced: false,
            enabled: true,
        }
    }

    /// 附加属性说明文字，供标签下方展示及搜索匹配。
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// 记录默认值，供已修改筛选与重置操作比较。
    pub fn with_default(mut self, value: InspectorValue) -> Self {
        self.default_value = Some(value);
        self
    }

    /// 记录可选数字上下限，具体约束由生成的数字编辑器消费。
    pub fn with_range(mut self, min: Option<f64>, max: Option<f64>) -> Self {
        self.min = min;
        self.max = max;
        self
    }

    /// 仅接受有限正步长；非法输入保留原步长。
    pub fn with_step(mut self, step: f64) -> Self {
        if step.is_finite() && step > 0.0 {
            self.step = step;
        }
        self
    }

    /// 设置属性的初始收藏标记。
    pub fn with_favorite(mut self, favorite: bool) -> Self {
        self.favorite = favorite;
        self
    }

    /// 设置属性是否仅在显示高级项时出现。
    pub fn with_advanced(mut self, advanced: bool) -> Self {
        self.advanced = advanced;
        self
    }

    /// 设置该属性行的初始编辑可用性。
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// 仅在存在默认值且当前值不等于默认值时返回 true。
    pub fn is_modified(&self) -> bool {
        self.default_value
            .as_ref()
            .is_some_and(|default| default != &self.value)
    }
}

/// 保存具有稳定 key 的属性分类、展开状态和属性列表。
#[derive(Clone, Debug, PartialEq)]
pub struct InspectorCategory {
    pub key: String,
    pub label: String,
    pub expanded: bool,
    pub properties: Vec<InspectorProperty>,
}

impl InspectorCategory {
    /// 创建初始展开的空分类，保存应用稳定 key 与标题。
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            expanded: true,
            properties: Vec::new(),
        }
    }

    /// 按顺序追加属性投影。
    pub fn with_property(mut self, property: InspectorProperty) -> Self {
        self.properties.push(property);
        self
    }

    /// 设置分类初始展开状态。
    pub fn with_expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }
}

/// 选择显示全部、已修改或收藏的属性。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum InspectorFilter {
    #[default]
    All,
    Modified,
    Favorites,
}

/// 按稳定属性或分类 key 报告编辑、提交和展开状态变化。
#[derive(Clone, Debug, PartialEq)]
pub enum InspectorEvent {
    ValueChanged { key: String, value: InspectorValue },
    CategoryToggled { key: String, expanded: bool },
    Submitted { key: String },
}

/// 按顺序收集一次 Inspector 更新产生的事件。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InspectorResponse {
    pub events: Vec<InspectorEvent>,
}

impl InspectorResponse {
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}

/// 组合筛选标题、可折叠分类与标准编辑器，保留属性投影并向应用报告变化。
pub struct Inspector {
    id: WidgetId,
    title: String,
    subtitle: String,
    empty_message: String,
    categories: Vec<InspectorCategory>,
    style: InspectorStyle,
    applied_style: InspectorStyle,
    theme: Theme,
    theme_managed: bool,
    declarative_managed: bool,
    header: InspectorHeader,
    scroll: ScrollView,
    empty: Typography,
    empty_visible: bool,
    search_query: String,
    filter: InspectorFilter,
    show_advanced: bool,
    locked: bool,
    active_editor: Option<(String, usize)>,
    bounds: Rect,
    dirty: bool,
    layout_dirty: bool,
}

pub type DetailsPanel = Inspector;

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

    fn themed(title: String, style: InspectorStyle, theme_managed: bool) -> Self {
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

    fn body_interaction(&self, mut interaction: EventState) -> EventState {
        if let Some(pointer) = &mut interaction.pointer
            && contains(self.scroll.viewport_rect(), pointer.position)
        {
            pointer.position += self.scroll.scroll_offset();
        }
        interaction
    }

    fn sync_header_state(&mut self, update: HeaderUpdate) {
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

    fn property_visible(&self, property: &InspectorProperty) -> bool {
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
            || property.key.to_lowercase().contains(&query)
            || property.label.to_lowercase().contains(&query)
            || property
                .description
                .as_ref()
                .is_some_and(|description| description.to_lowercase().contains(&query))
    }

    fn rebuild_body(&mut self) {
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
    fn reconcile_visible_rows(&mut self) {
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

    fn apply_composite_style(&mut self) {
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

    fn sync_composite_style(&mut self) {
        if self.style != self.applied_style {
            self.apply_composite_style();
        }
    }

    fn collapse(&self) -> Option<&Collapse> {
        self.scroll
            .content()
            .and_then(|content| content.as_any().downcast_ref::<Collapse>())
    }

    fn collapse_mut(&mut self) -> Option<&mut Collapse> {
        self.scroll
            .content_mut_untracked()
            .and_then(|content| content.as_any_mut().downcast_mut::<Collapse>())
    }

    fn for_each_row(&self, mut visitor: impl FnMut(&InspectorPropertyRow)) {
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

    fn for_each_row_mut(&mut self, mut visitor: impl FnMut(&mut InspectorPropertyRow)) {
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

    fn for_each_visible_row_mut(&mut self, mut visitor: impl FnMut(&mut InspectorPropertyRow)) {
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

    fn row_has_text_focus(&self, key: &str) -> bool {
        let mut result = false;
        self.for_each_row(|row| {
            if row.key() == key {
                result = row.has_text_focus();
            }
        });
        result
    }

    fn editor_at(&self, position: Vec2) -> Option<(String, usize)> {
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

    fn find_property_mut(&mut self, key: &str) -> Option<&mut InspectorProperty> {
        self.categories
            .iter_mut()
            .flat_map(|category| &mut category.properties)
            .find(|property| property.key == key)
    }

    fn set_category_expanded(&mut self, key: &str, expanded: bool) {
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

    fn dismiss_category(&mut self, key: &str) {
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

    fn sync_category_expansion(&mut self) -> Vec<InspectorEvent> {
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

    fn apply_row_updates(&mut self, updates: Vec<(String, RowUpdate)>) -> InspectorResponse {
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

    fn sync_routed_children(&mut self, target: WidgetId, event: &UiEvent) -> InspectorResponse {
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

    fn emit_response(&self, ctx: &mut EventContext<'_>, response: InspectorResponse) {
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

fn inspector_rows(item: &CollapseItem) -> &VBox {
    item.content()
        .as_any()
        .downcast_ref::<VBox>()
        .expect("Inspector owns each row list")
}

fn inspector_row_key(row: &dyn Widget) -> &str {
    row.as_any()
        .downcast_ref::<InspectorPropertyRow>()
        .expect("Inspector owns each row")
        .key()
}

impl Widget for Inspector {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.min_size
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(self.preferred_size())
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.sync_composite_style();
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        let header_height = self.header.required_height(max_size.x).min(max_size.y);
        self.header
            .layout(origin, Vec2::new(max_size.x, header_height));
        let body_origin = origin + Vec2::new(0.0, header_height);
        let body_size = Vec2::new(max_size.x, (max_size.y - header_height).max(0.0));
        self.scroll.layout(body_origin, body_size);
        let available_bounds = self.bounds;
        self.for_each_row_mut(|row| row.set_available_bounds(available_bounds));
        self.empty.layout(
            body_origin + Vec2::new(self.style.padding.x, 20.0),
            Vec2::new((body_size.x - self.style.padding.x * 2.0).max(0.0), 80.0),
        );
        self.layout_dirty = false;
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        renderer.render_widget(&self.header);
        renderer.render_widget(&self.scroll);
        if self.empty_visible {
            renderer.render_widget(&self.empty);
        }
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty
            || self.header.invalidation().needs_layout()
            || self.scroll.invalidation().needs_layout()
        {
            WidgetInvalidation::Layout
        } else if self.dirty
            || self.header.is_dirty()
            || self.scroll.is_dirty()
            || (self.empty_visible && self.empty.is_dirty())
        {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        self.header.mark_clean();
        self.scroll.mark_clean();
        self.empty.mark_clean();
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.header);
        visitor(&self.scroll);
        if self.empty_visible {
            visitor(&self.empty);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.header);
        visitor(&mut self.scroll);
        if self.empty_visible {
            visitor(&mut self.empty);
        }
    }


    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.current_target() != self.id || ctx.phase() != UiEventPhase::Bubble {
            return;
        }
        let before_layout = self.layout_dirty;
        let response = self.sync_routed_children(ctx.target(), event);
        self.emit_response(ctx, response);
        if self.layout_dirty && !before_layout {
            ctx.request_layout();
        } else if self.dirty {
            ctx.request_paint();
        }
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.theme = *theme;
        if self.theme_managed {
            self.style = InspectorStyle::from_theme(theme);
        }
        self.apply_composite_style();
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            needs_frame: self.collapse().is_some_and(WidgetExt::needs_frame),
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
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::OverlayWidget for Inspector {

    fn render_overlay(&self, renderer: &mut Renderer) {
        self.for_each_row(|row| row.render_overlay_content(renderer));
    }
}

impl crate::widgets::widget::ClipboardWidget for Inspector {

    fn descendant_semantics_edited(&mut self, source: WidgetId) -> WidgetUpdate {
        // 虚拟单选激活可直接到达保留式筛选控件，不经过输入冒泡；
        // 必须在下一次输入前同步当前所有者的模型。
        if source != self.header.filter_widget_id() || self.filter == self.header.filter() {
            return WidgetUpdate::default();
        }
        self.sync_header_state(HeaderUpdate {
            filter_changed: true,
            ..Default::default()
        });
        WidgetUpdate {
            layout_requested: true,
            ..Default::default()
        }
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for Inspector {

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Group).with_label("Properties")
    }
}

impl crate::widgets::widget::WidgetSurface for Inspector {

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.header);
        visitor(&self.scroll);
        visitor(&self.empty);
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.header);
        visitor(&mut self.scroll);
        visitor(&mut self.empty);
    }
}

#[cfg(test)]
fn inspector_event_action(
    source: WidgetId,
    event: InspectorEvent,
    categories: &[InspectorCategory],
) -> super::UiAction {
    match event {
        InspectorEvent::ValueChanged { key, value } => {
            super::UiAction::new(source, UiActionKind::ValueChanged).with_value(
                UiActionValue::Property {
                    key,
                    value: inspector_action_value(value),
                },
            )
        }
        InspectorEvent::CategoryToggled { key, expanded } => super::UiAction::new(
            source,
            if expanded {
                UiActionKind::Expanded
            } else {
                UiActionKind::Collapsed
            },
        )
        .with_value(UiActionValue::Expansion {
            key,
            active_keys: categories
                .iter()
                .filter(|category| category.expanded)
                .map(|category| category.key.clone())
                .collect(),
        }),
        InspectorEvent::Submitted { key } => {
            super::UiAction::new(source, UiActionKind::Submitted)
                .with_value(UiActionValue::Text(key))
        }
    }
}

fn inspector_action_value(value: InspectorValue) -> UiPropertyValue {
    match value {
        InspectorValue::Text(value) => UiPropertyValue::Text(value),
        InspectorValue::Number(value) => UiPropertyValue::Number(value),
        InspectorValue::Boolean(value) => UiPropertyValue::Boolean(value),
        InspectorValue::Vector2(value) => UiPropertyValue::Vector2(value),
        InspectorValue::Vector3(value) => UiPropertyValue::Vector3(value),
        InspectorValue::Choice { selected, options } => {
            UiPropertyValue::Choice { selected, options }
        }
        InspectorValue::ReadOnly(value) => UiPropertyValue::ReadOnly(value),
    }
}

/// 配置 Inspector 标题、属性行、分类与空状态的统一视觉参数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InspectorStyle {
    pub min_size: Vec2,
    pub padding: Vec2,
    pub header_height: f32,
    pub category_height: f32,
    pub row_height: f32,
    pub row_spacing: f32,
    pub label_width: f32,
    pub editor_margin_y: f32,
    pub vector_gap: f32,
    pub description_height: f32,
    pub action_button_size: Vec2,
    pub control_corner_radius: f32,
    pub background: Color32,
    pub header_background: Color32,
    pub category_background: Color32,
    pub row_background: Color32,
    pub empty_background: Color32,
    pub border_color: Color32,
    pub row_separator: Color32,
    pub title_color: Color32,
    pub category_text_color: Color32,
    pub label_color: Color32,
    pub value_color: Color32,
    pub muted_color: Color32,
    pub accent_color: Color32,
    pub title_offset: Vec2,
    pub subtitle_offset: Vec2,
    pub title_font_size: f32,
    pub subtitle_font_size: f32,
    pub label_font_size: f32,
    pub value_font_size: f32,
    pub description_font_size: f32,
}

impl Default for InspectorStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl InspectorStyle {
    /// 从主题解析属性面板的默认视觉参数，不修改控件状态。
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        Self {
            min_size: Vec2::new(280.0, 480.0),
            padding: Vec2::new(10.0, 8.0),
            header_height: 124.0,
            category_height: 32.0,
            row_height: 36.0,
            row_spacing: 0.0,
            label_width: 112.0,
            editor_margin_y: 4.0,
            vector_gap: 3.0,
            description_height: 16.0,
            action_button_size: Vec2::new(24.0, 28.0),
            control_corner_radius: theme.metrics.corner_radius.min(4.0),
            background: palette.surface,
            header_background: palette.surface,
            category_background: palette.elevated,
            row_background: palette.surface,
            empty_background: palette.field,
            border_color: palette.border,
            row_separator: multiply_alpha(palette.border, 0.72),
            title_color: palette.text,
            category_text_color: palette.text,
            label_color: palette.muted,
            value_color: palette.text,
            muted_color: palette.muted,
            accent_color: palette.accent,
            title_offset: Vec2::new(12.0, 8.0),
            subtitle_offset: Vec2::new(12.0, 31.0),
            title_font_size: 15.0,
            subtitle_font_size: 10.5,
            label_font_size: 11.0,
            value_font_size: 11.0,
            description_font_size: 9.5,
        }
    }
}

fn collapse_style(style: InspectorStyle) -> CollapseStyle {
    CollapseStyle {
        min_width: style.min_size.x,
        header_height: style.category_height,
        header_padding: Vec2::new(style.padding.x, 6.0),
        body_padding: Vec2::ZERO,
        font_size: 11.5,
        extra_font_size: 9.5,
        arrow_size: 10.0,
        arrow_stroke_width: 1.0,
        arrow_gap: 6.0,
        icon_size: 14.0,
        icon_gap: 6.0,
        border_width: 1.0,
        corner_radii: math::CornerRadii::ZERO,
        background: style.background,
        header_background: style.category_background,
        header_hover_background: style.empty_background,
        body_background: style.background,
        border_color: style.border_color,
        text_color: style.category_text_color,
        disabled_text_color: style.muted_color,
        extra_text_color: style.muted_color,
        arrow_color: style.muted_color,
        icon_color: style.accent_color,
        focus_color: style.accent_color,
    }
}

fn apply_scroll_style(scroll: &mut ScrollView, style: InspectorStyle) {
    let target = scroll.style_mut();
    target.background = Some(style.background);
    target.border_color = None;
    target.border_width = 0.0;
    target.corner_radii = math::CornerRadii::ZERO;
    target.shadow = None;
    target.scrollbar.thumb_pressed_color =
        style.accent_color.with_alpha(ScrollbarStyle::PRESSED_ALPHA);
}

fn empty_style(style: InspectorStyle, theme: &Theme) -> TypographyStyle {
    let mut target = TypographyStyle::from_theme(
        theme,
        super::TypographyVariant::Paragraph,
        TypographyTone::Secondary,
    );
    target.color = style.muted_color;
    target.font_size = 11.0;
    target.margin_top = 0.0;
    target.margin_bottom = 0.0;
    target.inline_padding = Vec2::new(14.0, 14.0);
    target.code_background = style.empty_background;
    target.code_border = style.border_color;
    target
}

fn multiply_alpha(color: Color32, alpha: f32) -> Color32 {
    let [red, green, blue, source_alpha] = color.to_rgba();
    Color32::from_rgba_unmultiplied(
        red,
        green,
        blue,
        (f32::from(source_alpha) * alpha.clamp(0.0, 1.0)).round() as u8,
    )
}

fn contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}

impl Inspector {
    fn apply_resolved_style(&mut self, style: InspectorStyle) {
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

impl InspectorStyle {
    /// 只比较影响测量与排列的样式字段，供纯视觉更新保留布局。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.min_size == other.min_size
            && self.padding == other.padding
            && self.header_height == other.header_height
            && self.category_height == other.category_height
            && self.row_height == other.row_height
            && self.row_spacing == other.row_spacing
            && self.label_width == other.label_width
            && self.editor_margin_y == other.editor_margin_y
            && self.vector_gap == other.vector_gap
            && self.description_height == other.description_height
            && self.action_button_size == other.action_button_size
            && self.control_corner_radius == other.control_corner_radius
            && self.title_offset == other.title_offset
            && self.subtitle_offset == other.subtitle_offset
            && self.title_font_size == other.title_font_size
            && self.subtitle_font_size == other.subtitle_font_size
            && self.label_font_size == other.label_font_size
            && self.value_font_size == other.value_font_size
            && self.description_font_size == other.description_font_size
    }
}

impl Inspector {
    #[cfg(test)]
    fn apply_event_state_for_test(&mut self, interaction: EventState) -> WidgetUpdate {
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

#[cfg(test)]
mod tests {
    use super::super::PointerState;
    use super::*;
    use crate::widgets::{UiInput, UiScene};

    fn basic_categories() -> Vec<InspectorCategory> {
        vec![
            InspectorCategory::new("node", "节点")
                .with_property(
                    InspectorProperty::new(
                        "node.title",
                        "标题",
                        InspectorValue::Text("Add".into()),
                    )
                    .with_description("面向用户显示的节点名称")
                    .with_default(InspectorValue::Text("Node".into())),
                )
                .with_property(
                    InspectorProperty::new("node.enabled", "启用", InspectorValue::Boolean(true))
                        .with_default(InspectorValue::Boolean(true))
                        .with_favorite(true),
                )
                .with_property(
                    InspectorProperty::new(
                        "node.mode",
                        "模式",
                        InspectorValue::Choice {
                            selected: 0,
                            options: vec!["自动".into(), "手动".into()],
                        },
                    )
                    .with_advanced(true),
                ),
        ]
    }

    #[test]
    fn segmented_filter_keyboard_and_virtual_activation_sync_owner_and_real_rows() {
        use crate::{SemanticsAction, SemanticsActionRequest, UiRuntime};
        use input::{UiInputCollector, UiInputKey};
        let mut inspector = Inspector::new("Details");
        inspector.set_categories(basic_categories());
        let id = inspector.id();
        let filter = inspector.header.filter_widget_id();
        let size = Vec2::new(320., 560.);
        let mut runtime = UiRuntime::new(UiScene::new(inspector));
        runtime.update(size);
        runtime.focus_widget(filter);
        runtime.update(size);
        let mut input = UiInputCollector::default();
        input.key_input(UiInputKey::ArrowRight, true, false);
        let frame = runtime.update_with_input(size, &input.next_frame_with_delta(None, 0.));
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|a| a.source == filter && a.kind == UiActionKind::SelectionChanged)
                .count(),
            1
        );
        let state = |runtime: &UiRuntime| {
            runtime
                .scene()
                .with_widget(id, |w| {
                    let inspector = w.as_any().downcast_ref::<Inspector>().unwrap();
                    let mut rows = Vec::new();
                    inspector.for_each_row(|row| rows.push(row.key().to_owned()));
                    (inspector.filter(), rows)
                })
                .unwrap()
        };
        assert_eq!(
            state(&runtime),
            (InspectorFilter::Modified, vec!["node.title".into()])
        );
        let tree = runtime.scene().semantics_tree().unwrap();
        let favorite = tree
            .find(filter)
            .unwrap()
            .children
            .iter()
            .find(|n| n.semantics.label.as_deref() == Some("收藏"))
            .unwrap()
            .id;
        runtime.perform_semantics_action(SemanticsActionRequest {
            target: favorite,
            action: SemanticsAction::Activate,
        });
        let frame = runtime.update(size);
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|a| a.source == filter && a.kind == UiActionKind::SelectionChanged)
                .count(),
            1
        );
        assert_eq!(
            state(&runtime),
            (InspectorFilter::Favorites, vec!["node.enabled".into()])
        );
    }

    #[test]
    fn composed_inspector_uses_collapse_and_standard_editors() {
        fn collect_types(widget: &dyn Widget, types: &mut BTreeSet<String>) {
            types.insert(widget.type_name().to_owned());
            widget.visit_all_children(&mut |child| collect_types(child, types));
        }

        let mut inspector = Inspector::new("Details");
        inspector.set_categories(basic_categories());
        inspector.layout(Vec2::ZERO, Vec2::new(320.0, 560.0));

        assert_eq!(inspector.categories_len(), 1);
        assert_eq!(inspector.visible_property_count(), 2);
        assert_eq!(inspector.collapse().unwrap().items().len(), 1);
        let mut types = BTreeSet::new();
        collect_types(&inspector, &mut types);
        assert!(types.iter().any(|name| name.ends_with("Collapse")));
        assert!(types.iter().any(|name| name.ends_with("Typography")));
        assert!(types.iter().any(|name| name.ends_with("TextInput")));
        assert!(types.iter().any(|name| name.ends_with("Switch")));
    }

    #[test]
    fn search_modified_favorites_and_advanced_filters_are_deterministic() {
        let mut inspector = Inspector::new("Details");
        inspector.set_categories(basic_categories());
        assert_eq!(inspector.visible_property_count(), 2);

        inspector.set_show_advanced(true);
        assert_eq!(inspector.visible_property_count(), 3);
        inspector.set_filter(InspectorFilter::Modified);
        assert_eq!(inspector.visible_property_count(), 1);
        inspector.set_filter(InspectorFilter::Favorites);
        assert_eq!(inspector.visible_property_count(), 1);
        inspector.set_filter(InspectorFilter::All);
        inspector.set_search_query("模式");
        assert_eq!(inspector.visible_property_count(), 1);
    }

    fn editor_id<T: Widget + 'static>(inspector: &Inspector, key: &str) -> Option<WidgetId> {
        let mut result = None;
        inspector.for_each_row(|row| {
            if row.key() == key {
                row.visit_children(&mut |widget| {
                    if widget.as_any().is::<T>() {
                        result = Some(widget.id());
                    }
                });
            }
        });
        result
    }

    #[test]
    fn narrow_header_checkboxes_hit_their_centers_in_the_routed_scene() {
        let mut inspector = Inspector::new("Details");
        inspector.set_categories(basic_categories());
        let owner = inspector.id();
        let header = inspector.header.id();
        let size = Vec2::new(280., 560.);
        let mut scene = UiScene::new(inspector);
        scene.update(size, UiInput::default());
        let tree = scene.semantics_tree().unwrap();
        let header_node = tree.find(header).unwrap();
        for label in ["高级", "锁定"] {
            let target = header_node
                .children
                .iter()
                .find(|node| {
                    node.semantics.role == SemanticsRole::CheckBox
                        && node.semantics.label.as_deref() == Some(label)
                })
                .unwrap();
            let position = (target.bounds.min + target.bounds.max) * 0.5;
            assert!(position.y > 124. && contains(header_node.bounds, position));
            for down in [true, false] {
                scene.update(
                    size,
                    UiInput {
                        pointer: Some(PointerState {
                            position,
                            pressed: down,
                            released: !down,
                        }),
                        pointer_pressed: down,
                        ..UiInput::default()
                    },
                );
            }
        }
        assert_eq!(
            scene.with_widget(owner, |widget| {
                let inspector = widget.as_any().downcast_ref::<Inspector>().unwrap();
                (
                    inspector.show_advanced(),
                    inspector.is_locked(),
                    inspector.visible_property_count(),
                )
            }),
            Some((true, true, 3))
        );
    }

    #[test]
    fn programmatic_modified_filter_keeps_the_focused_row_and_ime() {
        use super::super::{Switch, TextInput};
        use crate::UiRuntime;
        use input::UiInputCollector;

        let mut inspector = Inspector::new("Details");
        let owner = inspector.id();
        let mut categories = basic_categories();
        categories.push(
            InspectorCategory::new("extra", "另组").with_property(
                InspectorProperty::new("extra.enabled", "启用", InspectorValue::Boolean(false))
                    .with_default(InspectorValue::Boolean(false)),
            ),
        );
        inspector.set_categories(categories);
        inspector.set_filter(InspectorFilter::Modified);
        let editor = editor_id::<TextInput>(&inspector, "node.title").unwrap();
        let collapse = inspector.collapse().unwrap().id();
        let size = Vec2::new(320., 560.);
        let mut runtime = UiRuntime::new(UiScene::new(inspector));
        runtime.update(size);
        runtime.focus_widget(editor);
        runtime.update(size);
        let mut input = UiInputCollector::default();
        input.preedit_text("拼音", Some((0, 6)));
        runtime.update_with_input(size, &input.next_frame_with_delta(None, 0.));
        for (value, visible) in [(true, true), (false, false)] {
            runtime
                .scene_mut()
                .with_widget_mut(owner, |widget| {
                    let inspector = widget.as_any_mut().downcast_mut::<Inspector>().unwrap();
                    assert!(
                        inspector
                            .set_property_value("extra.enabled", InspectorValue::Boolean(value))
                    );
                    assert_eq!(inspector.collapse().unwrap().id(), collapse);
                    assert_eq!(
                        editor_id::<TextInput>(inspector, "node.title"),
                        Some(editor)
                    );
                    assert_eq!(
                        editor_id::<Switch>(inspector, "extra.enabled").is_some(),
                        visible
                    );
                    assert_eq!(
                        inspector.visible_property_count(),
                        if visible { 2 } else { 1 }
                    );
                    assert!(
                        inspector.categories()[1].expanded,
                        "a hidden category retains its expansion"
                    );
                })
                .unwrap();
            let frame = runtime.update(size);
            assert!(frame.actions.is_empty());
            assert_eq!(runtime.scene().focused_widget(), Some(editor));
            assert_eq!(
                runtime
                    .scene()
                    .with_widget(editor, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<TextInput>()
                            .unwrap()
                            .preedit()
                            .to_owned()
                    })
                    .as_deref(),
                Some("拼音")
            );
        }
    }

    #[test]
    fn programmatic_choice_updates_options_and_selection_on_the_same_open_editor() {
        use super::super::Select;

        let mut inspector = Inspector::new("Details");
        let owner = inspector.id();
        inspector.set_categories(basic_categories());
        inspector.set_show_advanced(true);
        let id = editor_id::<Select>(&inspector, "node.mode").unwrap();
        let mut scene = UiScene::new(inspector);
        let size = Vec2::new(320., 560.);
        scene.update(size, UiInput::default());
        scene.with_widget_mut(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<Select>()
                .unwrap()
                .set_open(true)
        });
        let new = InspectorValue::Choice {
            selected: 1,
            options: vec!["延迟".into(), "手动".into(), "自动".into()],
        };
        scene
            .with_widget_mut(owner, |widget| {
                let inspector = widget.as_any_mut().downcast_mut::<Inspector>().unwrap();
                assert!(!inspector.set_property_value("node.mode", InspectorValue::Boolean(false)));
                assert!(inspector.set_property_value("node.mode", new.clone()));
                assert!(!inspector.set_property_value("node.mode", new.clone()));
                assert_eq!(inspector.categories()[0].properties[2].value, new);
            })
            .unwrap();
        assert!(scene.update(size, UiInput::default()).actions.is_empty());
        assert_eq!(
            scene.with_widget(id, |widget| {
                let choice = widget.as_any().downcast_ref::<Select>().unwrap();
                (
                    choice.is_open(),
                    choice.selected(),
                    choice
                        .options()
                        .iter()
                        .map(|o| o.label().to_owned())
                        .collect::<Vec<_>>(),
                )
            }),
            Some((
                true,
                Some(1),
                vec!["延迟".into(), "手动".into(), "自动".into()]
            ))
        );
        for (options, expected) in [(vec!["仅此项".into()], Some(0)), (vec![], None)] {
            scene
                .with_widget_mut(owner, |widget| {
                    let inspector = widget.as_any_mut().downcast_mut::<Inspector>().unwrap();
                    assert!(inspector.set_property_value(
                        "node.mode",
                        InspectorValue::Choice {
                            selected: usize::MAX,
                            options: options.clone()
                        }
                    ));
                    assert_eq!(
                        inspector.categories()[0].properties[2].value,
                        InspectorValue::Choice {
                            selected: 0,
                            options
                        }
                    );
                })
                .unwrap();
            assert!(scene.update(size, UiInput::default()).actions.is_empty());
            assert_eq!(
                scene.with_widget(id, |widget| widget
                    .as_any()
                    .downcast_ref::<Select>()
                    .unwrap()
                    .selected()),
                Some(expected)
            );
        }
    }

    #[test]
    fn locked_inspector_preserves_current_selection() {
        let mut inspector = Inspector::new("Details");
        inspector.set_categories(basic_categories());
        inspector.set_locked(true);
        inspector.set_categories(vec![InspectorCategory::new("other", "Other")]);

        assert_eq!(inspector.categories()[0].key, "node");
    }

    #[test]
    fn reset_emits_stable_property_value() {
        let mut inspector = Inspector::new("Details");
        inspector.set_categories(basic_categories());
        inspector.layout(Vec2::ZERO, Vec2::new(320.0, 560.0));
        let mut reset_position = None;
        inspector.for_each_row(|row| {
            if row.key() == "node.title" {
                let bounds = row.reset_button_bounds();
                reset_position = Some((bounds.min + bounds.max) * 0.5);
            }
        });
        let position = reset_position.unwrap();
        inspector.update_interaction(EventState {
            pointer: Some(PointerState {
                position,
                pressed: true,
                released: false,
            }),
            ..EventState::default()
        });
        let response = inspector.update_interaction(EventState {
            pointer: Some(PointerState {
                position,
                pressed: false,
                released: true,
            }),
            ..EventState::default()
        });
        assert!(response.events.iter().any(|event| matches!(
            event,
            InspectorEvent::ValueChanged {
                key,
                value: InspectorValue::Text(value)
            } if key == "node.title" && value == "Node"
        )));
    }

    #[test]
    fn runtime_action_preserves_typed_property_value() {
        let mut inspector = Inspector::new("Details");
        inspector.set_categories(basic_categories());
        inspector.layout(Vec2::ZERO, Vec2::new(320.0, 560.0));
        let mut switch_bounds = None;
        inspector.for_each_row(|row| {
            if row.key() == "node.enabled" {
                switch_bounds = row.editor_bounds().first().copied();
            }
        });
        let bounds = switch_bounds.unwrap();
        let position = (bounds.min + bounds.max) * 0.5;
        inspector.apply_event_state_for_test(EventState {
            pointer: Some(PointerState {
                position,
                pressed: true,
                released: false,
            }),
            ..EventState::default()
        });
        let output = inspector.apply_event_state_for_test(EventState {
            pointer: Some(PointerState {
                position,
                pressed: false,
                released: true,
            }),
            ..EventState::default()
        });
        assert!(output.actions.iter().any(|action| {
            action.kind == UiActionKind::ValueChanged
                && action.value
                    == UiActionValue::Property {
                        key: "node.enabled".into(),
                        value: UiPropertyValue::Boolean(false),
                    }
        }));
    }

    #[test]
    fn theme_switch_preserves_values_filter_and_lock() {
        let mut inspector = Inspector::new("Details");
        inspector.set_categories(basic_categories());
        inspector.set_search_query("node");
        inspector.set_show_advanced(true);
        inspector.set_locked(true);
        inspector.apply_theme(&Theme::light());

        assert_eq!(inspector.search_query(), "node");
        assert!(inspector.show_advanced());
        assert!(inspector.is_locked());
        assert_eq!(inspector.style().value_color, Theme::light().palette.text);
    }

    #[test]
    fn scene_maps_child_editor_change_to_inspector_property_action() {
        fn find_switch(node: &crate::widgets::SemanticsNode) -> Option<WidgetId> {
            if node.semantics.role == SemanticsRole::Switch {
                return Some(node.id);
            }
            node.children.iter().find_map(find_switch)
        }

        let mut inspector = Inspector::new("Details");
        let inspector_id = inspector.id();
        inspector.set_categories(basic_categories());
        let mut scene = UiScene::new(inspector);
        let size = Vec2::new(320.0, 560.0);
        scene.render(size);
        let switch_id = find_switch(&scene.semantics_tree().unwrap()).unwrap();
        let bounds = scene.with_widget(switch_id, Widget::bounds).unwrap();
        let position = (bounds.min + bounds.max) * 0.5;
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        let frame = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );

        assert!(frame.actions.iter().any(|action| {
            action.source == inspector_id
                && action.kind == UiActionKind::ValueChanged
                && action.value
                    == UiActionValue::Property {
                        key: "node.enabled".into(),
                        value: UiPropertyValue::Boolean(false),
                    }
        }));
    }
}
