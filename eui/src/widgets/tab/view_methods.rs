//! TabView 标签页管理、布局计算、交互状态与样式辅助方法实现。

use super::*;

impl TabView {
    /// 替换完整样式，并准确请求 Paint／Layout 失效。
    /// 与 `style_mut` 一样，调用方由此接管样式，不再随主题传播覆盖。
    pub fn set_style(&mut self, style: TabStyle) {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.apply_resolved_style(style);
    }

    /// 创建默认主题管理的空页面宿主，默认显示页签栏。
    pub fn new() -> Self {
        Self::themed(TabStyle::from_theme(&Theme::default()), true)
    }

    /// 使用调用方完整拥有的显式样式构造控件，后续默认主题切换不覆盖该样式。
    pub fn with_style(style: TabStyle) -> Self {
        Self::themed(style, false)
    }

    pub(super) fn themed(style: TabStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            pages: Vec::new(),
            active: None,
            enabled: true,
            focused: false,
            focus_visible: false,
            focused_tab: None,
            reveal_focused_tab: false,
            pointer_down: false,
            style,
            tab_bar_visibility: TabBarVisibility::Visible,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            tab_bar_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            tab_bar_trailing_inset: 0.0,
            total_tabs_width: 0.0,
            tab_scroll: ScrollMetrics::default(),
            reveal_active_tab: true,
            content_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            layouts: Vec::new(),
            hovered_tab: None,
            last_hovered_tab: None,
            pressed_tab: None,
            hovered_close: None,
            last_hovered_close: None,
            pressed_close: None,
            dragged_tab: None,
            hover_motion: InteractionMotion::default(),
            close_hover_motion: InteractionMotion::default(),
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn id(&self) -> WidgetId {
        self.id
    }

    /// 返回当前解析后的样式配置。
    pub fn style(&self) -> &TabStyle {
        &self.style
    }

    /// 取得样式的可变引用，转为调用方完整拥有，退出默认主题及声明式管理；立即请求 Layout 和重绘。
    pub fn style_mut(&mut self) -> &mut TabStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    /// 返回页签栏显示策略。
    pub fn tab_bar_visibility(&self) -> TabBarVisibility {
        self.tab_bar_visibility
    }

    /// 静默切换页签栏显示并请求 Layout；保留全部页面和当前活动页。
    pub fn set_tab_bar_visibility(&mut self, visibility: TabBarVisibility) {
        if self.tab_bar_visibility != visibility {
            self.tab_bar_visibility = visibility;
            self.reveal_active_tab = true;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 接管页面并返回稳定 ID；首个页面成为活动页，清理页签按压并请求 Layout，不产生 Selected。
    pub fn push_page(&mut self, page: TabPage) -> TabId {
        let id = page.id();
        if self.active.is_none() && page.enabled {
            self.active = Some(self.pages.len());
            self.reveal_active_tab = true;
        }
        self.pages.push(page);
        self.reset_transient_tab_state();
        self.dirty = true;
        self.layout_dirty = true;
        id
    }

    /// 将下标钳到集合长度后插入并激活新页；保留其他内容对象，清理页签暂态并请求 Layout。
    pub fn insert_page(&mut self, index: usize, page: TabPage) -> TabId {
        let id = page.id();
        let index = index.min(self.pages.len());
        if let Some(active) = self.active
            && active >= index
        {
            self.active = Some(active + 1);
        }
        let enabled = page.enabled;
        self.pages.insert(index, page);
        if enabled {
            self.active = Some(index);
        }
        self.reveal_active_tab = true;
        self.reset_transient_tab_state();
        self.dirty = true;
        self.layout_dirty = true;
        id
    }

    /// 以盒装保留内容创建并追加页面，行为与 push_page 相同。
    pub fn push(&mut self, title: impl Into<String>, content: WidgetRef) -> TabId {
        self.push_page(TabPage::with_widget(title, content))
    }

    /// 接管具体 Widget 为页面内容并追加，首个页面自动激活。
    pub fn push_with_widget<W: Widget + 'static>(
        &mut self,
        title: impl Into<String>,
        content: W,
    ) -> TabId {
        self.push_page(TabPage::new(title, content))
    }

    /// 返回全部保留页面，包含非活动页。
    pub fn pages(&self) -> &[TabPage] {
        &self.pages
    }

    /// 可变访问全部页面，同时请求 Layout 与重绘；未活动页面内容仍保留。
    pub fn pages_mut(&mut self) -> &mut [TabPage] {
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.pages
    }

    /// 返回保留页面数量。
    pub fn len(&self) -> usize {
        self.pages.len()
    }

    /// 查询当前集合或结果是否为空。
    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    /// 返回当前活动页面的稳定 ID。
    pub fn active(&self) -> Option<TabId> {
        self.active.map(|index| self.pages[index].id())
    }

    /// 静默切换整组可用性；禁用取消捕获候选与键盘焦点，保留活动页及页面对象。
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.focused = false;
            self.focus_visible = false;
            self.focused_tab = None;
            self.reset_transient_tab_state();
            self.dirty = true;
        }
    }
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }
    /// 页签焦点独立于活动页，Enter/Space 显式激活。
    pub fn focused_tab(&self) -> Option<TabId> {
        self.focused_index().map(|index| self.pages[index].id)
    }
    pub(super) fn focused_index(&self) -> Option<usize> {
        self.focused_tab.and_then(|id| {
            self.pages
                .iter()
                .position(|page| page.id == id && page.enabled)
        })
    }
    pub(super) fn focus_tab_index(&mut self, index: usize) {
        self.focused_tab = Some(self.pages[index].id);
        self.dirty = true;
        if self.layouts.get(index).is_none_or(|layout| {
            layout.bounds.min.x < self.tab_bar_bounds.min.x
                || layout.bounds.max.x > self.tab_bar_bounds.max.x
        }) {
            self.reveal_focused_tab = true;
            self.layout_dirty = true;
        }
    }

    /// 返回当前活动页面的应用 key。
    pub fn active_key(&self) -> Option<&str> {
        self.active.and_then(|index| self.pages[index].key())
    }

    /// 按稳定页面 ID 静默切换；未知 ID 忽略，变化请求 Layout 并将页签滚入可见区域。
    pub fn set_active(&mut self, id: TabId) {
        if let Some(index) = self.pages.iter().position(|page| page.id() == id)
            && self.active != Some(index)
        {
            self.active = Some(index);
            self.reveal_active_tab = true;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 按应用 key 静默切换；找到页面即返回 true，同值不重复布局，未知 key 返回 false。
    pub fn set_active_key(&mut self, key: &str) -> bool {
        let Some(index) = self.pages.iter().position(|page| page.key() == Some(key)) else {
            return false;
        };
        if self.active != Some(index) {
            self.active = Some(index);
            self.reveal_active_tab = true;
            self.dirty = true;
            self.layout_dirty = true;
        }
        true
    }

    /// 移出页面并交回内容所有权；邻页恢复选择和失效沿 take_page 处理。
    pub fn remove(&mut self, id: TabId) -> Option<WidgetRef> {
        self.take_page(id).map(|page| page.content)
    }

    /// 按 ID 移出完整页面并保留图标及内容；必要时选择相邻页，清除暂态并请求 Layout。
    pub fn take_page(&mut self, id: TabId) -> Option<TabPage> {
        if let Some(index) = self.pages.iter().position(|page| page.id() == id) {
            let previous_active = self.active();
            let page = self.pages.remove(index);
            if let Some(active) = self.active {
                if active == index {
                    self.active = self
                        .pages
                        .iter()
                        .enumerate()
                        .filter(|(_, page)| page.enabled)
                        .min_by_key(|(candidate, _)| candidate.abs_diff(index))
                        .map(|(candidate, _)| candidate);
                } else if active > index {
                    self.active = Some(active - 1);
                }
            }
            self.reset_transient_tab_state();
            self.reveal_active_tab |= self.active() != previous_active;
            self.layouts.truncate(self.pages.len());
            self.dirty = true;
            self.layout_dirty = true;
            return Some(page);
        }
        None
    }

    pub fn tab_at(&self, position: Vec2) -> Option<(usize, TabId)> {
        if !rect_contains(self.tab_strip_bounds(), position) {
            return None;
        }
        self.layouts
            .iter()
            .enumerate()
            .find(|(_, layout)| rect_contains(layout.bounds, position))
            .map(|(index, _)| (index, self.pages[index].id()))
    }

    pub fn close_button_at(&self, position: Vec2) -> Option<TabId> {
        if !rect_contains(self.tab_strip_bounds(), position) {
            return None;
        }
        self.layouts.iter().enumerate().find_map(|(index, layout)| {
            layout
                .close_rect
                .filter(|rect| rect_contains(*rect, position))
                .map(|_| self.pages[index].id())
        })
    }

    pub fn tab_bounds(&self, id: TabId) -> Option<Rect> {
        self.pages
            .iter()
            .position(|page| page.id() == id)
            .and_then(|index| self.layouts.get(index))
            .map(|layout| layout.bounds)
    }

    /// 返回页签栏右侧为外部操作按钮预留的像素宽度。
    pub fn tab_bar_trailing_inset(&self) -> f32 {
        self.tab_bar_trailing_inset
    }

    /// 设置页签栏右侧为外部操作按钮预留的像素宽度；页签栏背景与底边线仍通栏绘制，但页签本身在右侧裁剪并滚动。
    pub fn set_tab_bar_trailing_inset(&mut self, inset: f32) {
        let inset = if inset.is_finite() {
            inset.max(0.0)
        } else {
            0.0
        };
        if (self.tab_bar_trailing_inset - inset).abs() > f32::EPSILON {
            self.tab_bar_trailing_inset = inset;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 返回除去右侧预留操作区后可供页签绘制与命中的实际条带区域。
    pub fn tab_strip_bounds(&self) -> Rect {
        let max_x = (self.tab_bar_bounds.max.x - self.tab_bar_trailing_inset)
            .max(self.tab_bar_bounds.min.x);
        Rect::from_min_max(
            self.tab_bar_bounds.min,
            Vec2::new(max_x, self.tab_bar_bounds.max.y),
        )
    }

    /// 返回所有页签排列所需的总宽度（不含右侧操作按钮预留）。
    pub fn total_tabs_width(&self) -> f32 {
        self.total_tabs_width
    }

    /// 返回当前页签条带是否发生水平溢出（可用于动态显示 `…` 溢出菜单按钮）。
    pub fn has_tab_overflow(&self) -> bool {
        self.tab_bar_visibility == TabBarVisibility::Visible
            && self.tab_scroll.max_scroll > f32::EPSILON
    }

    /// 查询指定下标的页签当前是否被水平裁剪或滚出可见页签条带。
    pub fn is_tab_overflowed(&self, index: usize) -> bool {
        let Some(layout) = self.layouts.get(index) else {
            return false;
        };
        let strip = self.tab_strip_bounds();
        layout.bounds.min.x < strip.min.x - 0.5 || layout.bounds.max.x > strip.max.x + 0.5
    }

    pub(super) fn reset_transient_tab_state(&mut self) {
        self.pointer_down = false;
        self.hovered_tab = None;
        self.pressed_tab = None;
        self.hovered_close = None;
        self.pressed_close = None;
    }

    /// 返回当前正在拖拽中的页签 ID（用于源页签淡化与抑制悬停高亮）。
    pub fn dragged_tab(&self) -> Option<TabId> {
        self.dragged_tab
    }

    /// 设置或清除当前正在拖拽中的页签 ID，并同步清理暂态悬停/按压状态。
    pub fn set_dragged_tab(&mut self, tab: Option<TabId>) {
        if self.dragged_tab != tab {
            self.dragged_tab = tab;
            self.reset_transient_tab_state();
            self.dirty = true;
        }
    }

    /// 按稳定 ID 可变访问页面，同时请求 Layout 与重绘；未知 ID 返回 None。
    pub fn tab_mut(&mut self, id: TabId) -> Option<&mut TabPage> {
        self.dirty = true;
        self.layout_dirty = true;
        self.pages.iter_mut().find(|page| page.id() == id)
    }

    /// 返回当前页签栏布局边界。
    pub fn tab_bar_bounds(&self) -> Rect {
        self.tab_bar_bounds
    }

    /// 返回已排列内容区域。
    pub fn content_bounds(&self) -> Rect {
        self.content_bounds
    }

    /// 查找任一页面的直接内容根并借出可变引用，不递归查找后代，也不额外标记宿主失效。
    pub fn child_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        for page in &mut self.pages {
            if page.content.id() == id {
                return Some(page.content_mut());
            }
        }
        None
    }

    pub fn update_interaction(&mut self, interaction: EventState) -> TabEvent {
        let mut event = TabEvent::None;
        if self.tab_bar_visibility == TabBarVisibility::Hidden || !self.enabled {
            return event;
        }
        if self.focused != interaction.focus || self.focus_visible != interaction.focus_visible {
            self.focused = interaction.focus;
            self.focus_visible = interaction.focus_visible;
            self.dirty = true;
        }
        if self.focused && self.focused_index().is_none() {
            self.focused_tab = self
                .active
                .and_then(|i| self.pages.get(i))
                .filter(|page| page.enabled)
                .or_else(|| self.pages.iter().find(|page| page.enabled))
                .map(|page| page.id);
        }
        if self.focused {
            if let Some(edit) = &interaction.text_edit {
                let choices = self
                    .pages
                    .iter()
                    .enumerate()
                    .filter_map(|(i, page)| page.enabled.then_some(i))
                    .collect::<Vec<_>>();
                let current = self
                    .focused_index()
                    .and_then(|index| choices.iter().position(|i| *i == index));
                let forward = edit.move_right.max(edit.move_down);
                let backward = edit.move_left.max(edit.move_up);
                let next = if edit.move_to_start {
                    choices.first().copied()
                } else if edit.move_to_end {
                    choices.last().copied()
                } else if forward > 0 && !choices.is_empty() {
                    Some(choices[current.map_or(0, |i| (i + forward) % choices.len())])
                } else if backward > 0 && !choices.is_empty() {
                    Some(
                        choices[current.map_or(choices.len() - 1, |i| {
                            (i + choices.len() - backward % choices.len()) % choices.len()
                        })],
                    )
                } else {
                    None
                };
                if let Some(index) = next {
                    self.focus_tab_index(index);
                }
            }
            if (interaction.activate
                || interaction
                    .text_edit
                    .as_ref()
                    .is_some_and(|edit| edit.submit))
                && let Some(index) = self.focused_index()
                && self.active != Some(index)
            {
                self.active = Some(index);
                self.reveal_active_tab = true;
                self.layout_dirty = true;
                self.dirty = true;
                event = TabEvent::Selected(self.pages[index].id);
            }
        }
        if let Some(pointer) = interaction.pointer {
            let hovered_tab = self
                .tab_at(pointer.position)
                .map(|(index, _)| index)
                .filter(|index| self.pages[*index].enabled);
            let hovered_close = self.close_button_at(pointer.position).and_then(|id| {
                self.pages
                    .iter()
                    .position(|page| page.id() == id && page.enabled)
            });

            if hovered_close != self.hovered_close {
                self.hovered_close = hovered_close;
                self.dirty = true;
            }
            if hovered_tab != self.hovered_tab {
                self.hovered_tab = hovered_tab;
                self.dirty = true;
            }

            if pointer.pressed && !self.pointer_down {
                self.pointer_down = true;
                if let Some(index) = hovered_close {
                    self.pressed_close = Some(index);
                    self.dirty = true;
                } else if let Some(index) = hovered_tab {
                    self.pressed_tab = Some(index);
                    self.focused_tab = Some(self.pages[index].id);
                    self.dirty = true;
                }
            }

            if pointer.released {
                self.pointer_down = false;
                if let Some(index) = self.pressed_close.take() {
                    if hovered_close == Some(index) {
                        event = TabEvent::CloseRequested(self.pages[index].id());
                    }
                    self.dirty = true;
                } else if let Some(index) = self.pressed_tab.take() {
                    if hovered_tab == Some(index) && self.active != Some(index) {
                        self.active = Some(index);
                        self.reveal_active_tab = true;
                        self.layout_dirty = true;
                        event = TabEvent::Selected(self.pages[index].id());
                    }
                    self.dirty = true;
                }
            }
        } else {
            self.pointer_down = false;
            if self.hovered_tab.is_some() || self.hovered_close.is_some() {
                self.hovered_tab = None;
                self.hovered_close = None;
                self.dirty = true;
            }
            if self.pressed_tab.is_some() || self.pressed_close.is_some() {
                self.pressed_tab = None;
                self.pressed_close = None;
                self.dirty = true;
            }
        }

        event
    }

    pub(crate) fn active_page(&self) -> Option<&TabPage> {
        self.active.map(|index| &self.pages[index])
    }

    pub(crate) fn active_page_mut(&mut self) -> Option<&mut TabPage> {
        self.active.map(|index| &mut self.pages[index])
    }
}


impl TabView {
    /// 应用已解析样式；相同值保持不动，按布局字段差异区分 Layout 与 Paint 失效。
    pub(super) fn apply_resolved_style(&mut self, style: TabStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 应用声明式解析样式并标记声明式所有权；变更始终重绘，仅布局字段变化时请求 Layout。
    pub(crate) fn set_declarative_style(&mut self, style: TabStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl TabStyle {
    /// 比较会影响测量或排列的样式字段，供调用方区分 Layout 与 Paint 失效。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.container.border_width == other.container.border_width
            && self.container.corner_radii == other.container.corner_radii
            && self.outer_padding == other.outer_padding
            && self.tab_padding == other.tab_padding
            && self.tab_spacing == other.tab_spacing
            && self.bar_content_gap == other.bar_content_gap
            && self.font_size == other.font_size
            && self.tab_min_width == other.tab_min_width
            && self.tab_max_width == other.tab_max_width
            && self.tab_bar_height == other.tab_bar_height
            && self.tab_vertical_inset == other.tab_vertical_inset
            && self.tab_corner_radii == other.tab_corner_radii
            && self.close_button_size == other.close_button_size
            && self.close_button_padding == other.close_button_padding
            && self.close_icon_thickness == other.close_icon_thickness
            && self.close_corner_radius == other.close_corner_radius
            && self.content_padding == other.content_padding
    }
}

impl TabView {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

impl TabView {
    pub(crate) fn advance_motion(&mut self, delta_seconds: f32, theme: MotionTheme) -> bool {
        let hovered_tab = self
            .hovered_tab
            .filter(|&idx| self.enabled && self.active != Some(idx) && self.pages.get(idx).is_some_and(|p| p.enabled));
        if hovered_tab.is_some() && hovered_tab != self.last_hovered_tab {
            self.last_hovered_tab = hovered_tab;
            self.hover_motion.snap_to(false, false, self.focus_visible);
        }
        let tab_changed = self.hover_motion.update(
            hovered_tab.is_some(),
            self.pressed_tab.is_some(),
            self.enabled && self.focus_visible && self.focused,
            delta_seconds,
            theme,
        );
        if hovered_tab.is_none() && self.hover_motion.hover() <= f32::EPSILON {
            self.last_hovered_tab = None;
        }

        let hovered_close = self.hovered_close.filter(|_| self.enabled);
        if hovered_close.is_some() && hovered_close != self.last_hovered_close {
            self.last_hovered_close = hovered_close;
            self.close_hover_motion.snap_to(false, false, false);
        }
        let close_changed = self.close_hover_motion.update(
            hovered_close.is_some(),
            self.pressed_close.is_some(),
            false,
            delta_seconds,
            theme,
        );
        if hovered_close.is_none() && self.close_hover_motion.hover() <= f32::EPSILON {
            self.last_hovered_close = None;
        }

        if tab_changed || close_changed {
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub(super) fn apply_event_state_impl(
        &mut self,
        interaction: EventState,
        delta_seconds: f32,
        motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let event = TabView::update_interaction(self, interaction);
        self.advance_motion(delta_seconds, motion_theme);
        let mut output = self.event_update(event);
        output.layout_requested |= self.layout_dirty;
        output
    }

    pub(super) fn event_update(&self, event: TabEvent) -> WidgetUpdate {
        let (kind, id) = match event {
            TabEvent::None => return WidgetUpdate::default(),
            TabEvent::Selected(id) => (UiActionKind::SelectionChanged, id),
            TabEvent::CloseRequested(id) => (UiActionKind::CloseRequested, id),
        };
        let Some(index) = self.pages.iter().position(|page| page.id() == id) else {
            return WidgetUpdate::default();
        };
        let key = self.pages[index]
            .key()
            .map(|key| UiSelectionKey::Text(key.to_owned()))
            .unwrap_or_else(|| UiSelectionKey::StableId(id.as_uuid()));
        WidgetUpdate {
            actions: vec![
                UiAction::new(self.id, kind).with_value(UiActionValue::Selection {
                    index,
                    key: Some(key),
                }),
            ],
            layout_requested: kind == UiActionKind::SelectionChanged,
            ..WidgetUpdate::default()
        }
    }
}

