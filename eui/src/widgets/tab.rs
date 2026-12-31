//! 标签页控件门面：定义 TabId、TabPage、TabStyle 与 TabView 结构，并拆分视图方法、Widget 实现与单元测试子模块。

//! 标签页控件：维护页面集合和当前活动页面。

use crate::geometry::rect_contains;
use crate::widgets::widget::WidgetSurface;
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use crate::{
    IconRef, IconRequestCollector,
    layout::container::{ContainerStyle, draw_container_background},
    layout::panel::ScrollMetrics,
    motion::{InteractionMotion, MotionTheme},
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

/// 页签栏整体外观模式。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TabBarAppearance {
    /// 传统扁平/胶囊页签。
    #[default]
    Classic,
    /// 类 VS Code / 现代浏览器联通文件夹式页签：活动页签底部与内容区无缝融合并带外展内凹圆角，
    /// 非活动页签间显示细微竖向分隔线（相邻活动或悬停页签时自动隐藏）。
    ConnectedFolder,
}

/// 页签关闭按钮（`×`）的显隐策略。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TabCloseButtonVisibility {
    /// 所有可关闭页签常驻显示关闭按钮。
    #[default]
    Always,
    /// 对齐 VS Code：活动页签常驻显示，非活动页签仅在悬停时淡入显示（布局仍预留宽度避免抖动）。
    ActiveOrHover,
    /// 仅当前悬停页签显示关闭按钮。
    HoverOnly,
}

/// 选项卡控件的样式配置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabStyle {
    pub container: ContainerStyle,
    pub appearance: TabBarAppearance,
    pub close_button_visibility: TabCloseButtonVisibility,
    pub outer_padding: Vec2,
    pub tab_padding: Vec2,
    pub tab_spacing: f32,
    pub bar_background: Color32,
    pub bar_border_color: Color32,
    pub active_border_color: Color32,
    pub divider_color: Color32,
    pub active_fillet_radius: f32,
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
            appearance: TabBarAppearance::Classic,
            close_button_visibility: TabCloseButtonVisibility::Always,
            outer_padding: Vec2::splat(12.0),
            tab_padding: Vec2::new(16.0, 8.0),
            tab_spacing: 8.0,
            bar_background: palette.surface,
            bar_border_color: palette.border,
            active_border_color: palette.border,
            divider_color: Color32::from_rgba_unmultiplied(
                palette.border.r(),
                palette.border.g(),
                palette.border.b(),
                110,
            ),
            active_fillet_radius: 6.0,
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
            close_icon_pressed_color: theme.accent_ink(),
            close_hover_background: palette.elevated,
            close_pressed_background: palette.field,
            close_corner_radius: 3.0,
            pinned_indicator_color: theme.accent_ink(),
            preview_indicator_color: palette.muted,
            content_padding: Vec2::new(12.0, 12.0),
        }
    }
}

// 与布局共用字体测量上下文，并保留完整页面标题。
fn ellipsize_tab_title(title: &str, font_size: f32, width: f32) -> String {
    crate::widgets::widget::ellipsize_to_width(title, "…", width, |candidate| {
        estimate_text_size(candidate, font_size).x
    })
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
    tab_bar_trailing_inset: f32,
    total_tabs_width: f32,
    tab_scroll: ScrollMetrics,
    reveal_active_tab: bool,
    content_bounds: Rect,
    layouts: Vec<TabLayout>,
    hovered_tab: Option<usize>,
    last_hovered_tab: Option<usize>,
    pressed_tab: Option<usize>,
    hovered_close: Option<usize>,
    last_hovered_close: Option<usize>,
    pressed_close: Option<usize>,
    dragged_tab: Option<TabId>,
    hover_motion: InteractionMotion,
    close_hover_motion: InteractionMotion,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Default for TabView {
    fn default() -> Self {
        Self::new()
    }
}

mod view_methods;
mod widget_impl;

#[cfg(test)]
mod tests;
