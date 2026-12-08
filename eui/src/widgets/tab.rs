//! 标签页控件：维护页面集合和当前活动页面。

use crate::widgets::widget::WidgetSurface;
use math::{Color32, CornerRadii, Rect, Vec2};
use unicode_segmentation::UnicodeSegmentation;
use uuid::Uuid;

use crate::{
    IconRef, IconRequestCollector,
    layout::container::{ContainerStyle, draw_container_background},
    layout::panel::ScrollMetrics,
    motion::MotionTheme,
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

use super::{
    UiAction, UiActionKind, UiActionValue, UiSelectionKey,
    widget::{
        EventContext, EventState, PointerEventKind, SemanticsRole, UiEvent, UiEventKind,
        UiEventPhase, Widget, WidgetId, WidgetRef, WidgetSemantics, WidgetUpdate,
        estimate_text_size,
    },
};

/// 选项卡的唯一标识。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TabId(Uuid);

impl Default for TabId {
    fn default() -> Self {
        Self::new()
    }
}

impl TabId {
    /// 生成新的稳定页面身份。
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub const fn as_uuid(self) -> Uuid {
        self.0
    }

    pub const fn from_uuid(id: Uuid) -> Self {
        Self(id)
    }
}

/// 选项卡控件产生的事件。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabEvent {
    None,
    Selected(TabId),
    CloseRequested(TabId),
}

/// 拥有单页稳定身份、标题、图标与内容子树；移动或切换页面时保留内容状态。
pub struct TabPage {
    id: TabId,
    key: Option<String>,
    title: String,
    icon: Option<IconRef>,
    closable: bool,
    pinned: bool,
    preview: bool,
    enabled: bool,
    content: WidgetRef,
}

impl TabPage {
    /// 接管具体 Widget 为保留页面内容，初始不固定、不可关闭且不是预览页。
    pub fn new<W: Widget + 'static>(title: impl Into<String>, content: W) -> Self {
        Self::with_widget(title, Box::new(content))
    }

    /// 接管盒装 Widget 为保留页面内容，并生成稳定页面身份。
    pub fn with_widget(title: impl Into<String>, content: WidgetRef) -> Self {
        Self {
            id: TabId::new(),
            key: None,
            title: title.into(),
            icon: None,
            closable: false,
            pinned: false,
            preview: false,
            enabled: true,
            content,
        }
    }

    /// 只控制页签导航入口；通过 TabView 的可变页面入口修改以使展示失效。
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn id(&self) -> TabId {
        self.id
    }

    /// 返回应用指定的稳定 key。
    pub fn key(&self) -> Option<&str> {
        self.key.as_deref()
    }

    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// 设置页面应用 key；页面自身不管理宿主失效，应通过 TabView 的可变页面入口修改。
    pub fn set_key(&mut self, key: Option<String>) {
        self.key = key;
    }

    /// 返回当前标题文本。
    pub fn title(&self) -> &str {
        &self.title
    }

    /// 替换页面标题；宿主排列和失效由取得页面的 TabView 可变入口负责。
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = title.into();
    }

    /// 返回当前图标引用。
    pub fn icon(&self) -> Option<&IconRef> {
        self.icon.as_ref()
    }

    pub fn with_icon(mut self, icon: IconRef) -> Self {
        self.icon = Some(icon);
        self
    }

    /// 替换页面图标引用；保留页面内容身份，不直接请求场景资源准备。
    pub fn set_icon(&mut self, icon: Option<IconRef>) {
        self.icon = icon;
    }

    /// 兼容的图标引用设置入口，与 set_icon 保持同一路径。
    pub fn set_icon_ref(&mut self, icon: Option<IconRef>) {
        self.set_icon(icon);
    }

    /// 设置页面关闭入口标记，不直接移除页面或内容。
    pub fn set_closable(&mut self, closable: bool) {
        self.closable = closable;
    }

    /// 查询页面是否显示关闭入口。
    pub fn is_closable(&self) -> bool {
        self.closable
    }

    /// 设置固定标记；固定页面同时取消预览标记。
    pub fn set_pinned(&mut self, pinned: bool) {
        self.pinned = pinned;
        if pinned {
            self.preview = false;
        }
    }

    /// 查询页面是否固定。
    pub fn is_pinned(&self) -> bool {
        self.pinned
    }

    /// 设置预览标记；固定页面不能进入预览状态。
    pub fn set_preview(&mut self, preview: bool) {
        self.preview = preview && !self.pinned;
    }

    /// 查询页面是否为预览页。
    pub fn is_preview(&self) -> bool {
        self.preview
    }

    pub fn content(&self) -> &dyn Widget {
        self.content.as_ref()
    }

    pub fn content_mut(&mut self) -> &mut dyn Widget {
        self.content.as_mut()
    }

    pub fn into_parts(self) -> (Option<String>, String, bool, bool, bool, WidgetRef) {
        (
            self.key,
            self.title,
            self.closable,
            self.pinned,
            self.preview,
            self.content,
        )
    }

    /// 移出页面，同时保留已注册图标与内容状态。
    pub fn into_parts_with_icon(
        self,
    ) -> (
        Option<String>,
        String,
        Option<IconRef>,
        bool,
        bool,
        bool,
        WidgetRef,
    ) {
        (
            self.key,
            self.title,
            self.icon,
            self.closable,
            self.pinned,
            self.preview,
            self.content,
        )
    }
}

const TAB_ICON_SIZE: f32 = 16.0;
const TAB_ICON_GAP: f32 = 6.0;

fn tab_icon_space(page: &TabPage) -> f32 {
    if page.icon.is_some() {
        TAB_ICON_SIZE + TAB_ICON_GAP
    } else {
        0.0
    }
}

/// 控制页签栏是否显示；隐藏页签栏不移除页面内容或身份。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TabBarVisibility {
    #[default]
    Visible,
    Hidden,
}

/// 选项卡控件的样式配置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabStyle {
    pub container: ContainerStyle,
    pub outer_padding: Vec2,
    pub tab_padding: Vec2,
    pub tab_spacing: f32,
    pub bar_background: Color32,
    pub bar_content_gap: f32,
    pub font_size: f32,
    pub tab_min_width: f32,
    /// 可选页签宽度上限；上下限冲突时优先满足最小宽度。
    pub tab_max_width: Option<f32>,
    pub tab_bar_height: f32,
    pub tab_vertical_inset: f32,
    pub tab_corner_radii: CornerRadii,
    pub active_tab_color: Color32,
    pub inactive_tab_color: Color32,
    pub hover_tab_color: Color32,
    pub active_text_color: Color32,
    pub inactive_text_color: Color32,
    pub hover_text_color: Color32,
    pub close_button_size: Vec2,
    pub close_button_padding: f32,
    pub close_icon_thickness: f32,
    pub close_icon_color: Color32,
    pub close_icon_hover_color: Color32,
    pub close_icon_pressed_color: Color32,
    pub close_hover_background: Color32,
    pub close_pressed_background: Color32,
    pub close_corner_radius: f32,
    pub pinned_indicator_color: Color32,
    pub preview_indicator_color: Color32,
    pub content_padding: Vec2,
}

impl Default for TabStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl TabStyle {
    fn constrain_tab_width(&self, width: f32) -> f32 {
        let width = width.max(self.tab_min_width);
        match self.tab_max_width.filter(|limit| limit.is_finite()) {
            Some(limit) => width.min(limit.max(self.tab_min_width)),
            None => width,
        }
    }

    /// 从当前主题及给定角色生成样式快照；本方法不注册持续主题订阅。
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        Self {
            container: ContainerStyle::from_theme(theme),
            outer_padding: Vec2::splat(12.0),
            tab_padding: Vec2::new(16.0, 8.0),
            tab_spacing: 8.0,
            bar_background: palette.surface,
            bar_content_gap: 8.0,
            font_size: theme.typography.text.font_size,
            tab_min_width: 80.0,
            tab_max_width: None,
            tab_bar_height: 36.0,
            tab_vertical_inset: 0.0,
            tab_corner_radii: CornerRadii::new(8.0, 8.0, 0.0, 0.0),
            active_tab_color: palette.elevated,
            inactive_tab_color: palette.surface,
            hover_tab_color: palette.elevated,
            active_text_color: palette.text,
            inactive_text_color: palette.muted,
            hover_text_color: palette.text,
            close_button_size: Vec2::new(16.0, 16.0),
            close_button_padding: 6.0,
            close_icon_thickness: 2.0,
            close_icon_color: palette.muted,
            close_icon_hover_color: palette.text,
            close_icon_pressed_color: palette.accent,
            close_hover_background: palette.elevated,
            close_pressed_background: palette.field,
            close_corner_radius: 3.0,
            pinned_indicator_color: palette.accent,
            preview_indicator_color: palette.muted,
            content_padding: Vec2::new(12.0, 12.0),
        }
    }
}

// 与布局共用字体测量上下文，并保留完整页面标题。
fn ellipsize_tab_title(title: &str, font_size: f32, width: f32) -> String {
    if estimate_text_size(title, font_size).x <= width {
        return title.to_owned();
    }
    if estimate_text_size("…", font_size).x > width {
        return String::new();
    }
    let boundaries = title
        .grapheme_indices(true)
        .map(|(index, _)| index)
        .chain([title.len()])
        .collect::<Vec<_>>();
    let mut low = 0;
    let mut high = boundaries.len() - 1;
    while low < high {
        let middle = (low + high).div_ceil(2);
        let candidate = format!("{}…", &title[..boundaries[middle]]);
        if estimate_text_size(&candidate, font_size).x <= width {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    format!("{}…", &title[..boundaries[low]])
}

/// 单个页签的派生栏内几何与文字位置，用于绘制和命中。
struct TabLayout {
    bounds: Rect,
    icon_rect: Option<Rect>,
    text_origin: Vec2,
    display_title: String,
    text_clip: Rect,
    close_rect: Option<Rect>,
}

/// 拥有全部页面、当前活动页和栏内滚动状态的宿主；非活动页仍保留对象与内容状态。
pub struct TabView {
    id: WidgetId,
    pages: Vec<TabPage>,
    active: Option<usize>,
    enabled: bool,
    focused: bool,
    focus_visible: bool,
    focused_tab: Option<TabId>,
    reveal_focused_tab: bool,
    pointer_down: bool,
    style: TabStyle,
    tab_bar_visibility: TabBarVisibility,
    bounds: Rect,
    tab_bar_bounds: Rect,
    tab_scroll: ScrollMetrics,
    reveal_active_tab: bool,
    content_bounds: Rect,
    layouts: Vec<TabLayout>,
    hovered_tab: Option<usize>,
    pressed_tab: Option<usize>,
    hovered_close: Option<usize>,
    pressed_close: Option<usize>,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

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

    fn themed(style: TabStyle, theme_managed: bool) -> Self {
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
            tab_scroll: ScrollMetrics::default(),
            reveal_active_tab: true,
            content_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            layouts: Vec::new(),
            hovered_tab: None,
            pressed_tab: None,
            hovered_close: None,
            pressed_close: None,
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
    fn focused_index(&self) -> Option<usize> {
        self.focused_tab.and_then(|id| {
            self.pages
                .iter()
                .position(|page| page.id == id && page.enabled)
        })
    }
    fn focus_tab_index(&mut self, index: usize) {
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
        if !rect_contains(self.tab_bar_bounds, position) {
            return None;
        }
        self.layouts
            .iter()
            .enumerate()
            .find(|(_, layout)| rect_contains(layout.bounds, position))
            .map(|(index, _)| (index, self.pages[index].id()))
    }

    pub fn close_button_at(&self, position: Vec2) -> Option<TabId> {
        if !rect_contains(self.tab_bar_bounds, position) {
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

    fn reset_transient_tab_state(&mut self) {
        self.pointer_down = false;
        self.hovered_tab = None;
        self.pressed_tab = None;
        self.hovered_close = None;
        self.pressed_close = None;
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

impl Default for TabView {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for TabView {

    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if matches!(&event.kind, UiEventKind::Pointer(pointer) if pointer.kind == PointerEventKind::Cancel)
        {
            self.reset_transient_tab_state();
            self.dirty = true;
            ctx.release_pointer();
            ctx.request_paint();
            return;
        }
        if !self.enabled {
            return;
        }
        if matches!(&event.kind, UiEventKind::Key(key) if key.key == super::widget::UiKey::Escape) {
            self.reset_transient_tab_state();
            self.dirty = true;
            ctx.release_pointer();
            ctx.request_paint();
            return;
        }

        let handled_key = if let UiEventKind::Key(key) = &event.kind {
            if ctx.phase() != UiEventPhase::Target
                || !ctx.is_focused()
                || key.modifiers.shift
                || key.modifiers.control
                || key.modifiers.alt
                || key.modifiers.command
            {
                return;
            }
            self.tab_bar_visibility == TabBarVisibility::Visible
                && self.pages.iter().any(|page| page.enabled)
                && matches!(
                    key.key,
                    super::widget::UiKey::ArrowLeft
                        | super::widget::UiKey::ArrowRight
                        | super::widget::UiKey::ArrowUp
                        | super::widget::UiKey::ArrowDown
                        | super::widget::UiKey::Home
                        | super::widget::UiKey::End
                        | super::widget::UiKey::Enter
                        | super::widget::UiKey::Space
                )
        } else {
            false
        };
        if let UiEventKind::Wheel(wheel) = &event.kind {
            if ctx.phase() == UiEventPhase::Target && self.accepts_wheel_input_at(wheel.position) {
                // 水平页签栏也接收普通鼠标滚轮。
                let delta = if wheel.delta.x.abs() >= wheel.delta.y.abs() {
                    wheel.delta.x
                } else {
                    wheel.delta.y
                };
                if delta.is_finite() && self.tab_scroll.set_offset(self.tab_scroll.offset + delta) {
                    self.reveal_active_tab = false;
                    self.reset_transient_tab_state();
                    self.dirty = true;
                    self.layout_dirty = true;
                    ctx.request_layout();
                }
                ctx.stop_propagation();
            }
            return;
        }
        if ctx.phase() == UiEventPhase::Target
            && let UiEventKind::Pointer(pointer) = &event.kind
        {
            match pointer.kind {
                PointerEventKind::Down => ctx.capture_pointer(),
                PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
                PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Leave => {}
            }
        }
        if let Some(interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let update = self.apply_event_state_impl(interaction, 0.0, ctx.motion_theme());
            ctx.apply_widget_update(update);
            if handled_key {
                ctx.stop_propagation();
            }
        }
    }

    fn preferred_size(&self) -> Vec2 {
        let mut width = self.style.outer_padding.x * 2.0 + self.style.content_padding.x * 2.0;
        let mut height = self.style.outer_padding.y * 2.0 + self.style.content_padding.y * 2.0;

        let mut tab_width = 0.0;
        let mut tab_height = 0.0;
        if self.tab_bar_visibility == TabBarVisibility::Visible {
            tab_width = self.style.outer_padding.x * 2.0;
            tab_height = self.style.tab_bar_height;
            for (index, page) in self.pages.iter().enumerate() {
                let label_size = estimate_text_size(&page.title, self.style.font_size);
                tab_height = tab_height
                    .max(label_size.y + self.style.tab_padding.y * 2.0)
                    .max(self.style.tab_bar_height);
                let close_extra = if page.closable && !page.pinned {
                    self.style.close_button_size.x + self.style.close_button_padding
                } else {
                    0.0
                };
                let width_needed = self.style.constrain_tab_width(
                    label_size.x
                        + tab_icon_space(page)
                        + self.style.tab_padding.x * 2.0
                        + close_extra,
                );
                tab_width += width_needed;
                if index + 1 < self.pages.len() {
                    tab_width += self.style.tab_spacing;
                }
            }
        }

        if !self.pages.is_empty() && self.tab_bar_visibility == TabBarVisibility::Visible {
            height += tab_height + self.style.bar_content_gap;
        }

        if let Some(page) = self.active_page() {
            let preferred = page.content().preferred_size();
            width = width.max(tab_width.max(
                self.style.outer_padding.x * 2.0 + self.style.content_padding.x * 2.0 + preferred.x,
            ));
            height += preferred.y;
        }

        Vec2::new(width.max(120.0), height.max(tab_height + 60.0))
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let width = max_size.x.max(0.0);
        let height = max_size.y.max(0.0);
        let new_bounds = Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
            self.layout_dirty = true;
        } else {
            self.bounds = new_bounds;
        }

        let mut layouts = Vec::with_capacity(self.pages.len());
        let mut cursor_x = origin.x + self.style.outer_padding.x;
        let bar_min_y = origin.y + self.style.outer_padding.y;
        let mut bar_height = if self.tab_bar_visibility == TabBarVisibility::Visible {
            self.style.tab_bar_height
        } else {
            0.0
        };
        let mut label_sizes: Vec<Vec2> = Vec::with_capacity(self.pages.len());
        if self.tab_bar_visibility == TabBarVisibility::Visible {
            for page in &self.pages {
                let label_size = estimate_text_size(&page.title, self.style.font_size);
                bar_height = bar_height
                    .max(label_size.y + self.style.tab_padding.y * 2.0)
                    .max(self.style.tab_bar_height);
                label_sizes.push(label_size);
            }
        }
        let bar_max_y =
            (bar_min_y + bar_height).min(origin.y + height - self.style.outer_padding.y);
        let new_bar_bounds = Rect::from_min_max(
            Vec2::new(cursor_x, bar_min_y),
            Vec2::new(origin.x + width - self.style.outer_padding.x, bar_max_y),
        );
        let bar_width_changed = self.tab_bar_bounds.width() != new_bar_bounds.width();
        if self.tab_bar_bounds.min != new_bar_bounds.min
            || self.tab_bar_bounds.max != new_bar_bounds.max
        {
            self.tab_bar_bounds = new_bar_bounds;
            self.dirty = true;
            self.layout_dirty = true;
        } else {
            self.tab_bar_bounds = new_bar_bounds;
        }

        let tab_widths = self
            .pages
            .iter()
            .zip(label_sizes.iter())
            .map(|(page, label_size)| {
                let close_extra = if page.closable && !page.pinned {
                    self.style.close_button_size.x + self.style.close_button_padding
                } else {
                    0.0
                };
                self.style.constrain_tab_width(
                    label_size.x
                        + tab_icon_space(page)
                        + self.style.tab_padding.x * 2.0
                        + close_extra,
                )
            })
            .collect::<Vec<_>>();
        let viewport_width = self.tab_bar_bounds.width().max(0.0);
        let total_width = tab_widths.iter().sum::<f32>()
            + self.style.tab_spacing * tab_widths.len().saturating_sub(1) as f32;
        self.tab_scroll.max_scroll = (total_width - viewport_width).max(0.0);
        self.tab_scroll.clamp_offset();
        if (self.reveal_active_tab || self.reveal_focused_tab || bar_width_changed)
            && let Some(active) = (if self.reveal_focused_tab {
                self.focused_index()
            } else {
                self.active
            })
            .filter(|index| *index < tab_widths.len())
        {
            let start = tab_widths.iter().take(active).sum::<f32>()
                + self.style.tab_spacing * active as f32;
            let end = start + tab_widths[active];
            if end > self.tab_scroll.offset + viewport_width {
                self.tab_scroll.set_offset(end - viewport_width);
            } else if start < self.tab_scroll.offset {
                self.tab_scroll.set_offset(start);
            }
        }
        self.reveal_active_tab = false;
        self.reveal_focused_tab = false;
        cursor_x = self.tab_bar_bounds.min.x - self.tab_scroll.offset;
        for (index, page) in self.pages.iter().enumerate().take(label_sizes.len()) {
            let tab_width = tab_widths[index];
            let tab_max_x = cursor_x + tab_width;
            let vertical_inset = self
                .style
                .tab_vertical_inset
                .max(0.0)
                .min(self.tab_bar_bounds.height() * 0.5);
            let tab_bounds = Rect::from_min_max(
                Vec2::new(cursor_x, self.tab_bar_bounds.min.y + vertical_inset),
                Vec2::new(tab_max_x, self.tab_bar_bounds.max.y - vertical_inset),
            );
            let mut text_area_min = tab_bounds.min.x + self.style.tab_padding.x;
            let mut text_area_max = tab_bounds.max.x - self.style.tab_padding.x;
            let close_visible = page.closable
                && !page.pinned
                && tab_bounds.width()
                    >= self.style.tab_padding.x * 2.0
                        + self.style.close_button_size.x
                        + self.style.close_button_padding;
            if close_visible {
                text_area_max -= self.style.close_button_size.x + self.style.close_button_padding;
            }
            let icon_rect = if page.icon.is_some()
                && text_area_max - text_area_min >= TAB_ICON_SIZE
                && tab_bounds.height() >= TAB_ICON_SIZE
            {
                let rect = Rect::from_min_max(
                    Vec2::new(
                        text_area_min,
                        tab_bounds.min.y + (tab_bounds.height() - TAB_ICON_SIZE) * 0.5,
                    ),
                    Vec2::new(
                        text_area_min + TAB_ICON_SIZE,
                        tab_bounds.min.y + (tab_bounds.height() + TAB_ICON_SIZE) * 0.5,
                    ),
                );
                text_area_min += TAB_ICON_SIZE + TAB_ICON_GAP;
                Some(rect)
            } else {
                None
            };
            let available_width = (text_area_max - text_area_min).max(0.0);
            let display_title =
                ellipsize_tab_title(&page.title, self.style.font_size, available_width);
            let label_size = estimate_text_size(&display_title, self.style.font_size);
            let text_origin = Vec2::new(
                text_area_min + (available_width - label_size.x).max(0.0) * 0.5,
                tab_bounds.min.y + (tab_bounds.height() - label_size.y).max(0.0) * 0.5,
            );
            let text_clip = Rect::from_min_max(
                Vec2::new(
                    text_area_min.max(self.tab_bar_bounds.min.x),
                    tab_bounds.min.y.max(self.tab_bar_bounds.min.y),
                ),
                Vec2::new(
                    text_area_max
                        .min(self.tab_bar_bounds.max.x)
                        .max(text_area_min.max(self.tab_bar_bounds.min.x)),
                    tab_bounds.max.y.min(self.tab_bar_bounds.max.y),
                ),
            );

            let close_rect = if close_visible {
                let close_max_x = tab_bounds.max.x - self.style.tab_padding.x;
                let close_min_x = close_max_x - self.style.close_button_size.x;
                let close_min_y = tab_bounds.min.y
                    + (tab_bounds.height() - self.style.close_button_size.y).max(0.0) * 0.5;
                let close_max_y = close_min_y + self.style.close_button_size.y;
                Some(Rect::from_min_max(
                    Vec2::new(close_min_x, close_min_y),
                    Vec2::new(close_max_x, close_max_y),
                ))
            } else {
                None
            };

            layouts.push(TabLayout {
                bounds: tab_bounds,
                icon_rect,
                text_origin,
                display_title,
                text_clip,
                close_rect,
            });
            cursor_x = tab_bounds.max.x + self.style.tab_spacing;
        }

        let layouts_changed = self.layouts.len() != layouts.len()
            || self.layouts.iter().zip(layouts.iter()).any(|(a, b)| {
                a.bounds != b.bounds
                    || a.icon_rect != b.icon_rect
                    || a.text_origin != b.text_origin
                    || a.text_clip != b.text_clip
                    || a.close_rect != b.close_rect
            });
        if layouts_changed {
            self.dirty = true;
            self.layout_dirty = true;
        }
        self.layouts = layouts;

        let content_min_y = if self.tab_bar_visibility == TabBarVisibility::Visible {
            self.tab_bar_bounds.max.y + self.style.bar_content_gap
        } else {
            origin.y + self.style.outer_padding.y + self.style.content_padding.y
        };
        let content_min = Vec2::new(
            origin.x + self.style.outer_padding.x + self.style.content_padding.x,
            content_min_y,
        );
        let content_max = Vec2::new(
            origin.x + width - self.style.outer_padding.x - self.style.content_padding.x,
            origin.y + height - self.style.outer_padding.y - self.style.content_padding.y,
        );
        let new_content_bounds = Rect::from_min_max(content_min, content_max);
        if self.content_bounds.min != new_content_bounds.min
            || self.content_bounds.max != new_content_bounds.max
        {
            self.content_bounds = new_content_bounds;
            self.dirty = true;
            self.layout_dirty = true;
        } else {
            self.content_bounds = new_content_bounds;
        }

        let content_size = Vec2::new(
            (content_max.x - content_min.x).max(0.0),
            (content_max.y - content_min.y).max(0.0),
        );

        for page in &mut self.pages {
            page.content
                .arrange(Rect::from_min_max(content_min, content_min + content_size));
        }

        // 布局可以更新子内容，但仅在几何变化时标脏。
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        draw_container_background(renderer, self.bounds, &self.style.container);

        if self.tab_bar_visibility == TabBarVisibility::Visible {
            renderer.draw_rect(self.tab_bar_bounds, Some(self.style.bar_background), None);
        }

        if self.tab_bar_visibility == TabBarVisibility::Visible {
            renderer.push_clip(self.tab_bar_bounds);
        }
        for (index, page) in self.pages.iter().enumerate().take(self.layouts.len()) {
            let layout = &self.layouts[index];
            let mut color = self.style.inactive_tab_color;
            let mut text_color = self.style.inactive_text_color;
            if self.active == Some(index) {
                color = self.style.active_tab_color;
                text_color = self.style.active_text_color;
            } else if self.hovered_tab == Some(index) {
                color = self.style.hover_tab_color;
                text_color = self.style.hover_text_color;
            }

            if !self.enabled || !page.enabled {
                text_color = super::visual::multiply_alpha(text_color, 0.45);
            }

            renderer.draw_rounded_rect(
                layout.bounds,
                self.style.tab_corner_radii,
                Some(color),
                None,
            );

            if self.focus_visible
                && self.focused
                && self.focused_tab == Some(page.id)
                && page.enabled
            {
                renderer.draw_rounded_rect(
                    Rect::from_min_max(
                        layout.bounds.min + Vec2::splat(2.),
                        layout.bounds.max - Vec2::splat(2.),
                    ),
                    self.style.tab_corner_radii,
                    None,
                    Some(StrokeStyle::new(self.style.active_text_color, 1.5)),
                );
            }

            if page.pinned {
                renderer.draw_rect(
                    Rect::from_min_max(
                        layout.bounds.min,
                        Vec2::new(layout.bounds.min.x + 3.0, layout.bounds.max.y),
                    ),
                    Some(self.style.pinned_indicator_color),
                    None,
                );
            } else if page.preview {
                renderer.draw_rect(
                    Rect::from_min_max(
                        Vec2::new(layout.bounds.min.x, layout.bounds.max.y - 1.0),
                        layout.bounds.max,
                    ),
                    Some(self.style.preview_indicator_color),
                    None,
                );
            }

            if let (Some(icon), Some(rect)) = (page.icon(), layout.icon_rect)
                && renderer.is_rect_visible(rect)
            {
                renderer.draw_icon(icon, rect, text_color);
            }

            if layout.text_clip.width() > 0.0 {
                // 标题保持单行；裁剪同时处理仅部分滚入可见区的页签。
                renderer.push_clip(layout.text_clip);
                renderer.draw_text(
                    layout.text_origin,
                    &layout.display_title,
                    text_color,
                    self.style.font_size,
                    None,
                );
                renderer.pop_clip();
            }

            if let Some(close_rect) = layout.close_rect {
                let mut icon_color = self.style.close_icon_color;
                if self.pressed_close == Some(index) {
                    icon_color = self.style.close_icon_pressed_color;
                    renderer.draw_rounded_rect(
                        close_rect,
                        CornerRadii::same(self.style.close_corner_radius.max(0.0)),
                        Some(self.style.close_pressed_background),
                        None,
                    );
                } else if self.hovered_close == Some(index) {
                    icon_color = self.style.close_icon_hover_color;
                    renderer.draw_rounded_rect(
                        close_rect,
                        CornerRadii::same(self.style.close_corner_radius.max(0.0)),
                        Some(self.style.close_hover_background),
                        None,
                    );
                }
                let stroke = StrokeStyle::new(icon_color, self.style.close_icon_thickness);
                let icon_inset = close_rect.width().min(close_rect.height()) * 0.3;
                let min = close_rect.min + Vec2::splat(icon_inset);
                let max = close_rect.max - Vec2::splat(icon_inset);
                renderer.draw_polyline(&[min, max], stroke, false);
                renderer.draw_polyline(
                    &[Vec2::new(min.x, max.y), Vec2::new(max.x, min.y)],
                    stroke,
                    false,
                );
            }
        }
        if self.tab_bar_visibility == TabBarVisibility::Visible {
            renderer.pop_clip();
        }

        if let Some(page) = self.active_page() {
            let bounds = self.content_bounds;
            if bounds.width() > 0.0 && bounds.height() > 0.0 {
                renderer.push_clip(bounds);
                renderer.render_widget(page.content());
                renderer.pop_clip();
            } else {
                renderer.render_widget(page.content());
            }
        }
    }

    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if self.layout_dirty {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else if self.dirty {
            crate::widgets::widget::WidgetInvalidation::Paint
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        for page in &mut self.pages {
            page.content_mut().mark_clean();
        }
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(page) = self.active_page() {
            visitor(page.content());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(page) = self.active_page_mut() {
            visitor(page.content_mut());
        }
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(TabStyle::from_theme(theme));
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
            focus_policy: if {

        self.enabled
            && self.tab_bar_visibility == TabBarVisibility::Visible
            && self.pages.iter().any(|page| page.enabled)
    
} { crate::widgets::widget::FocusPolicy::Strong } else { crate::widgets::widget::FocusPolicy::None },
            enabled: self.enabled,
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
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

impl crate::widgets::widget::BoundedSemanticsWidget for TabView {

    fn semantics_children(&self) -> Vec<crate::SemanticsNode> {
        if self.tab_bar_visibility == TabBarVisibility::Hidden {
            return Vec::new();
        }
        self.pages
            .iter()
            .enumerate()
            .filter_map(|(index, page)| {
                let bounds = self.tab_bounds(page.id())?;
                Some(crate::SemanticsNode {
                    id: page.id().as_uuid(),
                    owner: self.id,
                    clips_children: false,
                    bounds,
                    enabled: self.enabled && page.enabled,
                    focused: self.focused && self.focused_tab == Some(page.id),
                    semantics: WidgetSemantics {
                        role: SemanticsRole::Tab,
                        label: Some(page.title.clone()),
                        selected: Some(self.active == Some(index)),
                        actions: if self.enabled && page.enabled {
                            vec![
                                crate::SemanticsActionKind::Focus,
                                crate::SemanticsActionKind::Activate,
                            ]
                        } else {
                            Vec::new()
                        },
                        ..Default::default()
                    },
                    children: Vec::new(),
                })
            })
            .collect()
    }
    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if !self.enabled
            || self.tab_bar_visibility == TabBarVisibility::Hidden
            || !matches!(
                action,
                crate::SemanticsAction::Focus | crate::SemanticsAction::Activate
            )
        {
            return None;
        }
        let id = self
            .pages
            .iter()
            .find(|page| page.id().as_uuid() == target && page.enabled)?
            .id();
        let index = self.pages.iter().position(|page| page.id == id)?;
        self.focused = true;
        self.focus_visible = true;
        self.focus_tab_index(index);
        if *action == crate::SemanticsAction::Focus {
            return Some(WidgetUpdate {
                layout_requested: self.layout_dirty,
                ..Default::default()
            });
        }
        let previous = self.active;
        self.set_active(id);
        self.reveal_active_tab = true;
        self.dirty = true;
        self.layout_dirty = true;
        Some(WidgetUpdate {
            layout_requested: true,
            ..self.event_update(if previous == self.active {
                TabEvent::None
            } else {
                TabEvent::Selected(id)
            })
        })
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::TabList,
            value: self.active_page().map(|page| page.title.clone()),
            ..WidgetSemantics::default()
        }
    }

    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(usize::from(self.active_page().is_some()))
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        if index == 0 {
            self.active_page().map(|page| page.content())
        } else {
            None
        }
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        if index == 0 {
            self.active_page_mut().map(|page| page.content_mut())
        } else {
            None
        }
    }
}

impl crate::widgets::widget::WidgetSurface for TabView {
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        if self.tab_bar_visibility == TabBarVisibility::Hidden {
            return;
        }
        let clip = collector.clip();
        for (page, layout) in self.pages.iter().zip(&self.layouts) {
            if let (Some(icon), Some(rect)) = (page.icon(), layout.icon_rect)
                && rect.max.x > clip.min.x.max(self.tab_bar_bounds.min.x)
                && rect.min.x < clip.max.x.min(self.tab_bar_bounds.max.x)
                && rect.max.y > clip.min.y.max(self.tab_bar_bounds.min.y)
                && rect.min.y < clip.max.y.min(self.tab_bar_bounds.max.y)
            {
                collector.request(icon, rect);
            }
        }
    }

    fn accepts_wheel_input_at(&self, position: Vec2) -> bool {
        self.tab_bar_visibility == TabBarVisibility::Visible
            && self.tab_bar_bounds.width() > f32::EPSILON
            && self.tab_bar_bounds.height() > f32::EPSILON
            && self.tab_scroll.max_scroll > f32::EPSILON
            && rect_contains(self.tab_bar_bounds, position)
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for page in &self.pages {
            visitor(page.content());
        }
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for page in &mut self.pages {
            visitor(page.content_mut());
        }
    }

    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.content_bounds())
    }

    fn captures_pointer_before_children(&self, position: Vec2) -> bool {
        self.tab_bar_visibility == TabBarVisibility::Visible
            && rect_contains(self.tab_bar_bounds(), position)
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

impl TabView {
    /// 应用已解析样式；相同值保持不动，按布局字段差异区分 Layout 与 Paint 失效。
    fn apply_resolved_style(&mut self, style: TabStyle) {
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
    fn apply_event_state_impl(
        &mut self,
        interaction: EventState,
        _delta_seconds: f32,
        _motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let event = TabView::update_interaction(self, interaction);
        let mut output = self.event_update(event);
        output.layout_requested |= self.layout_dirty;
        output
    }

    fn event_update(&self, event: TabEvent) -> WidgetUpdate {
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

#[cfg(test)]
mod tests {
    use crate::widgets::widget::{BoundedSemanticsWidget, WidgetSurface};
    use crate::widgets::Label;

    use super::*;

    #[test]
    fn capped_title_preserves_scene_identity_icon_and_close_target() {
        let title = "世界场景包含很多中文字符和一段很长的场景名称.scene";
        let mut tabs = TabView::with_style(TabStyle {
            tab_max_width: Some(180.0),
            ..TabStyle::default()
        });
        let mut page = TabPage::new(title, Label::new("scene"))
            .with_key("scene-identity")
            .with_icon(IconRef::from_static("test/scene"));
        page.set_closable(true);
        let id = tabs.push_page(page);
        tabs.layout(Vec2::ZERO, Vec2::new(600.0, 300.0));
        let layout = &tabs.layouts[0];
        assert_eq!(layout.bounds.width(), 180.0);
        assert!(layout.display_title.ends_with('…'));
        assert!(
            estimate_text_size(&layout.display_title, tabs.style.font_size).x
                <= layout.text_clip.width()
        );
        assert_eq!(tabs.pages()[0].title(), title);
        assert_eq!(
            tabs.semantics_children()[0].semantics.label.as_deref(),
            Some(title)
        );
        assert_eq!(tabs.active_key(), Some("scene-identity"));
        assert!(layout.icon_rect.is_some());
        let close = layout.close_rect.unwrap();
        assert_eq!(
            tabs.close_button_at((close.min + close.max) * 0.5),
            Some(id)
        );
        assert!(layout.text_clip.max.x <= close.min.x);
    }

    #[test]
    fn title_width_limit_preserves_short_names_and_default_widths() {
        assert_eq!(ellipsize_tab_title("Main.scene", 14.0, 180.0), "Main.scene");
        assert_eq!(ellipsize_tab_title("中文", 14.0, 0.0), "");
        let mut tabs = TabView::new();
        let title = "A very long document name that exceeds the optional maximum width";
        tabs.push_page(TabPage::new(title, Label::new("content")));
        tabs.layout(Vec2::ZERO, Vec2::new(1000.0, 300.0));
        assert!(tabs.layouts[0].bounds.width() > 180.0);
        assert_eq!(tabs.layouts[0].display_title, title);
        tabs.style_mut().tab_max_width = Some(180.0);
        tabs.layout(Vec2::ZERO, Vec2::new(1000.0, 300.0));
        assert_eq!(tabs.layouts[0].bounds.width(), 180.0);
        assert!(tabs.layouts[0].display_title.ends_with('…'));
    }

    #[test]
    fn theme_switch_updates_tab_container_with_its_icon_header() {
        let mut tabs = TabView::new();
        tabs.push_page(
            TabPage::new("Document", Label::new("draft"))
                .with_icon(IconRef::from_static("test/document")),
        );
        let page_id = tabs.pages()[0].id();
        let theme = Theme::light();
        tabs.apply_theme(&theme);
        assert_eq!(
            tabs.style().container.background,
            Some(theme.palette.surface)
        );
        assert_eq!(
            tabs.style().container.border_color,
            Some(theme.palette.border)
        );
        assert_eq!(tabs.pages()[0].id(), page_id);
        assert_eq!(tabs.pages()[0].icon().unwrap().as_str(), "test/document");
    }

    #[test]
    fn page_icon_survives_detachment_with_content_and_flags() {
        let icon = IconRef::from_static("test/document");
        let content = Label::new("unsaved content");
        let content_id = content.id();
        let mut page = TabPage::new("Document", content)
            .with_key("document")
            .with_icon(icon.clone());
        page.set_closable(true);
        page.set_preview(true);
        let (key, title, detached_icon, closable, pinned, preview, content) =
            page.into_parts_with_icon();
        assert_eq!(key.as_deref(), Some("document"));
        assert_eq!(title, "Document");
        assert_eq!(detached_icon, Some(icon));
        assert!(closable && preview && !pinned);
        assert_eq!(content.id(), content_id);
    }

    #[test]
    fn tab_icon_has_its_own_slot_before_the_label_and_close_button() {
        let mut page = TabPage::new("Document", Label::new("content"))
            .with_icon(IconRef::from_static("test/document"));
        page.set_closable(true);
        let mut tabs = TabView::new();
        tabs.push_page(page);
        tabs.layout(Vec2::ZERO, Vec2::new(260.0, 140.0));
        let layout = &tabs.layouts[0];
        let icon = layout.icon_rect.unwrap();
        assert_eq!(icon.size(), Vec2::splat(TAB_ICON_SIZE));
        assert!(layout.text_clip.min.x >= icon.max.x + TAB_ICON_GAP);
        assert!(layout.text_clip.max.x <= layout.close_rect.unwrap().min.x);
        let mut requests = IconRequestCollector::new(tabs.bounds(), 2.0);
        tabs.collect_icon_requests(&mut requests);
        assert_eq!(requests.len(), 1);
        tabs.set_tab_bar_visibility(TabBarVisibility::Hidden);
        tabs.layout(Vec2::ZERO, Vec2::new(260.0, 140.0));
        assert!(tabs.layouts.is_empty());
        let mut requests = IconRequestCollector::new(tabs.bounds(), 2.0);
        tabs.collect_icon_requests(&mut requests);
        assert!(requests.is_empty());
    }

    #[test]
    fn icon_collection_uses_the_scrolled_tab_bar_viewport() {
        let mut tabs = TabView::new();
        for index in 0..6 {
            let page = TabPage::new(format!("Document {index}"), Label::new("content"))
                .with_icon(IconRef::parse(format!("test/document-{index}")).unwrap());
            let id = tabs.push_page(page);
            if index == 5 {
                tabs.set_active(id);
            }
        }
        tabs.layout(Vec2::ZERO, Vec2::new(180.0, 160.0));
        let mut requests = IconRequestCollector::new(tabs.bounds(), 1.0);
        tabs.collect_icon_requests(&mut requests);
        assert_eq!(requests.len(), 1);
        assert!(tabs.layouts[0].icon_rect.unwrap().max.x < tabs.tab_bar_bounds.min.x);
    }

    #[test]
    fn hidden_tab_bar_gives_the_active_page_the_full_content_area() {
        let mut tabs = TabView::new();
        let first = TabPage::new("Explorer", Label::new("files")).with_key("explorer");
        let second = TabPage::new("Search", Label::new("results")).with_key("search");
        tabs.push_page(first);
        tabs.push_page(second);
        tabs.set_tab_bar_visibility(TabBarVisibility::Hidden);
        assert!(tabs.set_active_key("search"));
        tabs.layout(Vec2::ZERO, Vec2::new(260.0, 600.0));

        assert_eq!(tabs.active_key(), Some("search"));
        assert_eq!(tabs.tab_bar_bounds().height(), 0.0);
        assert_eq!(tabs.content_bounds().min, Vec2::new(24.0, 24.0));
    }

    #[test]
    fn narrow_tab_bar_clips_single_line_titles_and_skips_zero_width_tabs() {
        let style = TabStyle {
            outer_padding: Vec2::ZERO,
            content_padding: Vec2::ZERO,
            tab_padding: Vec2::new(8.0, 4.0),
            tab_min_width: 0.0,
            tab_bar_height: 32.0,
            ..Default::default()
        };
        let mut tabs = TabView::with_style(style);
        tabs.push_with_widget("PROBLEMS", crate::Label::new(""));
        tabs.push_with_widget("OUTPUT", crate::Label::new(""));
        tabs.push_with_widget("TERMINAL", crate::Label::new(""));
        tabs.set_active(tabs.pages()[2].id());
        tabs.layout(Vec2::ZERO, Vec2::new(92.0, 120.0));

        assert!(tabs.layouts.iter().all(|layout| {
            layout.bounds.width() > 0.0 && layout.text_clip.height() == layout.bounds.height()
        }));
        assert_eq!(tabs.layouts.len(), tabs.pages.len());
        let active = tabs.active.unwrap();
        assert!(tabs.layouts[active].bounds.max.x <= tabs.tab_bar_bounds.max.x + f32::EPSILON);
    }

    #[test]
    fn selection_action_uses_the_application_key() {
        let mut tabs = TabView::new();
        tabs.push_page(TabPage::new("Explorer", Label::new("files")).with_key("explorer"));
        tabs.push_page(TabPage::new("Search", Label::new("results")).with_key("search"));
        tabs.layout(Vec2::ZERO, Vec2::new(320.0, 240.0));
        let second = tabs.layouts[1].bounds;
        tabs.update_interaction(EventState {
            pointer: Some(super::super::widget::PointerState {
                position: (second.min + second.max) * 0.5,
                pressed: true,
                released: false,
            }),
            ..EventState::default()
        });
        let update = tabs.apply_event_state_impl(
            EventState {
                pointer: Some(super::super::widget::PointerState {
                    position: (second.min + second.max) * 0.5,
                    pressed: false,
                    released: true,
                }),
                ..EventState::default()
            },
            0.0,
            MotionTheme::default(),
        );

        assert!(matches!(
            update.actions[0].value,
            UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(ref key)),
                ..
            } if key == "search"
        ));
    }

    #[test]
    fn take_and_insert_page_preserve_identity_key_and_content() {
        let mut first = TabView::new();
        let page = TabPage::new("Explorer", Label::new("files")).with_key("explorer");
        let id = first.push_page(page);
        let mut page = first.take_page(id).unwrap();
        page.set_title("Moved Explorer");

        let mut second = TabView::new();
        let inserted = second.insert_page(0, page);

        assert_eq!(inserted, id);
        assert!(first.is_empty());
        assert_eq!(second.len(), 1);
        assert_eq!(second.active_key(), Some("explorer"));
        assert_eq!(second.pages()[0].title(), "Moved Explorer");
    }

    #[test]
    fn managed_tab_view_follows_runtime_theme() {
        let mut tabs = TabView::new();
        tabs.apply_theme(&Theme::light());
        assert_eq!(tabs.style().bar_background, Theme::light().palette.surface);
        assert_eq!(tabs.style().active_text_color, Theme::light().palette.text);
    }

    #[test]
    fn tab_color_style_change_repaints_without_reflowing_content() {
        let mut tabs = TabView::new();
        tabs.push_page(TabPage::new("First", Label::new("first content")));
        tabs.push_page(TabPage::new("Second", Label::new("second content")));
        let id = tabs.id();
        let mut scene = crate::UiScene::new(tabs);
        let size = Vec2::new(320., 240.);
        scene.update(size, Default::default());
        let before = scene
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<TabView>()
                    .unwrap()
                    .content_bounds()
            })
            .unwrap();
        scene.with_widget_mut_preserving_structure(id, |widget| {
            let tabs = widget.as_any_mut().downcast_mut::<TabView>().unwrap();
            let mut style = tabs.style().clone();
            style.bar_background = math::Color32::from_rgb(33, 45, 57);
            tabs.set_style(style);
        });
        let changed = scene.update(size, Default::default());
        eprintln!(
            "EUI_AUDIT tab_color_layout_passes={}",
            changed.timings.layout_passes
        );
        assert_eq!(changed.timings.layout_passes, 0);
        assert!(changed.mesh_changed);
        assert_eq!(
            scene.with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<TabView>()
                .unwrap()
                .content_bounds()),
            Some(before)
        );
        assert!(!scene.update(size, Default::default()).mesh_changed);
    }

    #[test]
    fn transient_tab_feedback_is_paint_but_selection_relayouts_and_retires_old_page() {
        let mut tabs = TabView::new();
        let first = Label::new("first");
        let first_id = first.id();
        let second = Label::new("second");
        let second_id = second.id();
        tabs.push_page(TabPage::new("First", first));
        let next_tab = tabs.push_page(TabPage::new("Second", second));
        let id = tabs.id();
        let mut scene = crate::UiScene::new(tabs);
        let size = Vec2::new(320., 240.);
        scene.update(size, Default::default());
        let positions = scene
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<TabView>()
                    .unwrap()
                    .layouts
                    .iter()
                    .map(|layout| (layout.bounds.min + layout.bounds.max) * 0.5)
                    .collect::<Vec<_>>()
            })
            .unwrap();
        for (position, pressed, released) in [
            (positions[0], false, false),
            (positions[0], true, false),
            (positions[0], false, true),
            (positions[1], true, false),
        ] {
            scene.with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<TabView>()
                    .unwrap()
                    .update_interaction(EventState {
                        pointer: Some(super::super::widget::PointerState {
                            position,
                            pressed,
                            released,
                        }),
                        ..Default::default()
                    });
            });
            assert_eq!(
                scene.with_widget(id, Widget::invalidation),
                Some(crate::WidgetInvalidation::Paint)
            );
            assert_eq!(
                scene.update(size, Default::default()).timings.layout_passes,
                0
            );
        }
        scene.with_widget_mut_preserving_structure(id, |widget| {
            let tabs = widget.as_any_mut().downcast_mut::<TabView>().unwrap();
            assert_eq!(
                tabs.update_interaction(EventState {
                    pointer: Some(super::super::widget::PointerState {
                        position: positions[1],
                        pressed: false,
                        released: true
                    }),
                    ..Default::default()
                }),
                TabEvent::Selected(next_tab)
            );
        });
        assert_eq!(
            scene.with_widget(id, Widget::invalidation),
            Some(crate::WidgetInvalidation::Layout)
        );
        assert_eq!(
            scene.update(size, Default::default()).timings.layout_passes,
            1
        );
        let visible = scene
            .with_widget(id, |widget| {
                let mut ids = Vec::new();
                widget.visit_children(&mut |child| ids.push(child.id()));
                ids
            })
            .unwrap();
        assert!(!visible.contains(&first_id));
        assert!(visible.contains(&second_id));
        assert!(
            scene.with_widget(first_id, |_| ()).is_some(),
            "inactive page retains its original identity"
        );
    }

    #[test]
    fn close_button_hover_uses_dedicated_highlight_background() {
        let mut tabs = TabView::new();
        let mut page = TabPage::new("Closable", Label::new("content"));
        page.set_closable(true);
        tabs.push_page(page);
        tabs.layout(Vec2::ZERO, Vec2::new(240.0, 160.0));
        let close = tabs.layouts[0].close_rect.unwrap();

        tabs.update_interaction(EventState {
            pointer: Some(super::super::widget::PointerState {
                position: (close.min + close.max) * 0.5,
                pressed: false,
                released: false,
            }),
            ..EventState::default()
        });

        assert_eq!(tabs.hovered_close, Some(0));
        assert_ne!(
            tabs.style().close_hover_background,
            tabs.style().bar_background
        );
    }
}
