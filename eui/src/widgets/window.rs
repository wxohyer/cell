//! 可拖动、可调整大小的窗口控件。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind,
    cursor::CursorIcon,
    widget::{EventState, SemanticsRole, Widget, WidgetId, WidgetSemantics, WidgetUpdate},
};
use crate::frame::Shadow;
use crate::layout::Panel;
use crate::motion::MotionTheme;
use crate::renderer::{Renderer, StrokeStyle};
use crate::style::Theme;

// 正式图标库 key，不强制基础 EUI 加载可选的内置 SVG 图标包。
const MAXIMIZE_ICON: crate::IconRef = crate::IconRef::from_static("cell/navigation/fullscreen");
const RESTORE_ICON: crate::IconRef = crate::IconRef::from_static("cell/navigation/fit-view");
const CLOSE_ICON: crate::IconRef = crate::IconRef::from_static("cell/actions/close");

/// 窗口交互事件：描述一次更新中状态是否发生变化。
#[derive(Clone, Debug, Default)]
pub struct WindowEvent {
    pub moved: bool,
    pub resized: bool,
    pub collapsed: Option<bool>,
    pub maximized: Option<bool>,
    pub closed: bool,
}

impl WindowEvent {
    /// 查询当前集合或结果是否为空。
    pub fn is_empty(&self) -> bool {
        !self.moved
            && !self.resized
            && self.collapsed.is_none()
            && self.maximized.is_none()
            && !self.closed
    }
}

/// 一次窗口缩放手势启用的边集合，用于更新位置和尺寸。
#[derive(Clone, Copy, Debug, Default)]
struct ResizeEdges {
    left: bool,
    right: bool,
    top: bool,
    bottom: bool,
}

impl ResizeEdges {
    fn any(&self) -> bool {
        self.left || self.right || self.top || self.bottom
    }

    fn to_cursor_icon(self) -> Option<CursorIcon> {
        let horizontal = self.left || self.right;
        let vertical = self.top || self.bottom;

        if horizontal && vertical {
            if (self.left && self.top) || (self.right && self.bottom) {
                Some(CursorIcon::NwseResize)
            } else {
                Some(CursorIcon::NeswResize)
            }
        } else if horizontal {
            Some(CursorIcon::EwResize)
        } else if vertical {
            Some(CursorIcon::NsResize)
        } else {
            None
        }
    }
}

/// 当前窗口激活的拖拽或缩放手势状态（互斥枚举，避免布尔标志组合非法状态）。
#[derive(Clone, Copy, Debug, Default)]
enum WindowGesture {
    #[default]
    Idle,
    Dragging {
        offset: Vec2,
    },
    Resizing {
        edges: ResizeEdges,
        start_pointer: Vec2,
        start_position: Vec2,
        start_size: Vec2,
    },
}

impl WindowGesture {
    fn is_active(self) -> bool {
        !matches!(self, Self::Idle)
    }

    fn is_resizing(self) -> bool {
        matches!(self, Self::Resizing { .. })
    }

    fn resize_edges(self) -> Option<ResizeEdges> {
        match self {
            Self::Resizing { edges, .. } => Some(edges),
            _ => None,
        }
    }
}

/// 窗口装饰按钮与交互热区的悬停/按压状态。
#[derive(Clone, Copy, Debug, Default)]
struct WindowChromeInteraction {
    collapse_hovered: bool,
    collapse_pressed: bool,
    close_hovered: bool,
    close_pressed: bool,
    maximize_hovered: bool,
    maximize_pressed: bool,
    resize_hovered: bool,
    hover_edges: ResizeEdges,
}

impl WindowChromeInteraction {
    fn any_button_pressed(self) -> bool {
        self.chrome_interaction.close_pressed || self.chrome_interaction.collapse_pressed || self.chrome_interaction.maximize_pressed
    }

    fn clear_all(&mut self) {
        *self = Self::default();
    }
}

/// 窗口内部标题栏、按钮、内容区与父容器几何边界。
#[derive(Clone, Copy, Debug)]
struct WindowChromeBounds {
    title_bar: Rect,
    collapse_button: Rect,
    close_button: Rect,
    maximize_button: Rect,
    resize_handle: Rect,
    content: Rect,
    title_text: Rect,
    title_icon: Rect,
    parent: Rect,
}

impl Default for WindowChromeBounds {
    fn default() -> Self {
        let zero = Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
        Self {
            title_bar: zero,
            collapse_button: zero,
            close_button: zero,
            maximize_button: zero,
            resize_handle: zero,
            content: zero,
            title_text: zero,
            title_icon: zero,
            parent: zero,
        }
    }
}

/// 拥有标题装饰、内容 Panel 及移动／缩放／折叠／最大化状态的浮动窗口；保留内容身份并向宿主报告操作结果。
pub struct Window {
    id: WidgetId,
    title: String,
    subtitle: String,
    title_icon: Option<crate::IconRef>,
    style: WindowStyle,
    content: Panel,
    position: Vec2,
    world_position: Vec2,
    size: Vec2,
    min_size: Vec2,
    open: bool,
    collapsed: bool,
    title_bar: bool,
    closable: bool,
    maximizable: bool,
    maximized: bool,
    normal_geometry: Option<(Vec2, Vec2)>,
    has_parent_layout: bool,
    collapsible: bool,
    resizable: bool,
    constrain_to_parent: bool,
    allow_hscroll: bool,
    allow_vscroll: bool,
    bounds: Rect,
    chrome_bounds: WindowChromeBounds,
    maximize_button_id: WidgetId,
    close_button_id: WidgetId,
    parent_origin: Vec2,
    chrome_interaction: WindowChromeInteraction,
    gesture: WindowGesture,
    pointer_down: bool,
    theme_managed: bool,
    dirty: bool,
}

impl Window {
    /// 创建主题管理且打开的浮动窗口，内容由内部 Panel 保留，默认允许折叠、关闭和缩放。
    pub fn new(title: impl Into<String>) -> Self {
        Self::themed(
            title.into(),
            WindowStyle::from_theme(&Theme::default()),
            true,
        )
    }

    /// 使用调用方完整拥有的显式样式构造控件，后续默认主题切换不覆盖该样式。
    pub fn with_style(title: impl Into<String>, style: WindowStyle) -> Self {
        Self::themed(title.into(), style, false)
    }

    fn themed(title: String, style: WindowStyle, theme_managed: bool) -> Self {
        let mut content = Panel::new();
        content.set_padding(12.0);
        content.set_spacing(8.0);

        let mut window = Self {
            id: Uuid::new_v4(),
            title,
            subtitle: String::new(),
            title_icon: None,
            style,
            content,
            position: Vec2::ZERO,
            world_position: Vec2::ZERO,
            size: Vec2::new(320.0, 260.0),
            min_size: Vec2::new(220.0, 140.0),
            open: true,
            collapsed: false,
            title_bar: true,
            closable: true,
            maximizable: false,
            maximized: false,
            normal_geometry: None,
            has_parent_layout: false,
            collapsible: true,
            resizable: true,
            constrain_to_parent: false,
            allow_hscroll: false,
            allow_vscroll: true,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            chrome_bounds: WindowChromeBounds::default(),
            maximize_button_id: Uuid::new_v4(),
            close_button_id: Uuid::new_v4(),
            parent_origin: Vec2::ZERO,
            chrome_interaction: WindowChromeInteraction::default(),
            gesture: WindowGesture::Idle,
            pointer_down: false,
            theme_managed,
            dirty: true,
        };
        window.recalculate_bounds();
        window
    }

    pub fn id(&self) -> WidgetId {
        self.id
    }

    /// 返回当前标题文本。
    pub fn title(&self) -> &str {
        &self.title
    }

    /// 静默替换标题；变化标脏，不发出窗口操作 Action。
    pub fn set_title(&mut self, title: impl Into<String>) {
        let new_title = title.into();
        if self.title != new_title {
            self.title = new_title;
            self.dirty = true;
        }
    }

    /// 返回当前副标题文本。
    pub fn subtitle(&self) -> &str {
        &self.subtitle
    }

    /// 静默替换副标题；变化标脏，不发出窗口操作 Action。
    pub fn set_subtitle(&mut self, subtitle: impl Into<String>) {
        let subtitle = subtitle.into();
        if self.subtitle != subtitle {
            self.subtitle = subtitle;
            self.dirty = true;
        }
    }

    /// 静默替换标题图标并重算装饰几何，变化标脏。
    pub fn set_title_icon(&mut self, icon: Option<crate::IconRef>) {
        if self.title_icon != icon {
            self.title_icon = icon;
            self.recalculate_bounds();
            self.dirty = true;
        }
    }

    /// 显式启用标题栏最大化／还原按钮；其他窗口保持原有装饰。
    pub fn set_maximizable(&mut self, enabled: bool) {
        if self.maximizable != enabled {
            if !enabled {
                self.set_maximized(false);
            }
            self.maximizable = enabled;
            self.chrome_interaction.maximize_pressed = false;
            self.chrome_interaction.maximize_hovered = false;
            self.recalculate_bounds();
            self.dirty = true;
        }
    }

    /// 查询窗口是否最大化。
    pub fn is_maximized(&self) -> bool {
        self.maximized
    }

    /// 在最近排列的宿主范围内最大化，保留原内容对象。
    /// 可在首次布局前调用，几何在布局阶段解析。
    pub fn set_maximized(&mut self, maximized: bool) {
        if !self.maximizable || self.maximized == maximized {
            return;
        }
        self.maximized = maximized;
        self.gesture = WindowGesture::Idle;
        self.chrome_interaction.hover_edges = ResizeEdges::default();
        self.chrome_interaction.resize_hovered = false;
        if maximized {
            self.normal_geometry = Some((self.position, self.size));
            self.collapsed = false;
            if self.has_parent_layout {
                self.position = Vec2::ZERO;
                self.size = nonnegative_size(self.chrome_bounds.parent.size());
            }
        } else if let Some((position, size)) = self.normal_geometry.take() {
            self.position = position;
            self.size = size;
            if self.has_parent_layout {
                self.clamp_geometry_to_parent();
            }
        }
        self.recalculate_bounds();
        self.dirty = true;
    }

    /// 返回最大化／还原按钮的布局边界。
    pub fn maximize_button_bounds(&self) -> Rect {
        self.chrome_bounds.maximize_button
    }

    fn clamp_geometry_to_parent(&mut self) {
        let available = nonnegative_size(self.chrome_bounds.parent.size());
        self.size = Vec2::new(
            self.size.x.min(available.x).max(0.),
            self.size.y.min(available.y).max(0.),
        );
        let height = if self.collapsed {
            self.style.title_bar_height.min(available.y)
        } else {
            self.size.y
        };
        self.position.x = self
            .position
            .x
            .clamp(0., (available.x - self.size.x).max(0.));
        self.position.y = self.position.y.clamp(0., (available.y - height).max(0.));
    }

    /// 返回当前解析后的样式配置。
    pub fn style(&self) -> &WindowStyle {
        &self.style
    }

    /// 取得样式的可变引用并停止默认主题接管；立即请求 Layout 和重绘。
    pub fn style_mut(&mut self) -> &mut WindowStyle {
        self.theme_managed = false;
        self.dirty = true;
        &mut self.style
    }

    /// 静默设置相对父区域的位置并重算边界；最大化期间只更新还原位置。
    pub fn set_position(&mut self, position: Vec2) {
        if self.maximized {
            if let Some((normal_position, _)) = &mut self.normal_geometry {
                *normal_position = position;
            }
            return;
        }
        if (self.position - position).length_squared() > f32::EPSILON {
            self.position = position;
            self.world_position = self.parent_origin + self.position;
            self.recalculate_bounds();
            self.dirty = true;
        }
    }

    /// 返回相对父区域的位置。
    pub fn position(&self) -> Vec2 {
        self.position
    }

    /// 静默设置尺寸并服从最小尺寸及已启用的父区域约束；最大化期间只更新还原尺寸。
    pub fn set_size(&mut self, size: Vec2) {
        if self.maximized {
            if let Some((_, normal_size)) = &mut self.normal_geometry {
                *normal_size = Vec2::new(size.x.max(self.min_size.x), size.y.max(self.min_size.y));
            }
            return;
        }
        let mut new_size = Vec2::new(size.x.max(self.min_size.x), size.y.max(self.min_size.y));
        if (self.size - new_size).length_squared() > f32::EPSILON {
            if self.constrain_to_parent {
                let available = self.chrome_bounds.parent.max - self.world_position;
                new_size.x = new_size.x.min(available.x.max(self.min_size.x));
                new_size.y = new_size.y.min(available.y.max(self.min_size.y));
            }
            self.size = new_size;
            self.recalculate_bounds();
            self.dirty = true;
        }
    }

    pub fn size(&self) -> Vec2 {
        self.size
    }

    /// 更新最小尺寸并重新应用当前或还原尺寸，不发出用户缩放结果。
    pub fn set_min_size(&mut self, min_size: Vec2) {
        self.min_size = min_size;
        let normal_size = self.normal_geometry.map_or(self.size, |(_, size)| size);
        self.set_size(normal_size);
    }

    /// 查询当前打开状态。
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// 静默开关窗口可见状态并标脏，不发出用户 Closed Action。
    pub fn set_open(&mut self, open: bool) {
        if self.open != open {
            self.open = open;
            self.dirty = true;
        }
    }

    /// 查询窗口当前是否折叠。
    pub fn is_collapsed(&self) -> bool {
        self.collapsed
    }

    /// 静默投影折叠状态并重算边界；最大化时忽略折叠请求。
    pub fn set_collapsed(&mut self, collapsed: bool) {
        if self.maximized && collapsed {
            return;
        }
        if self.collapsed != collapsed {
            self.collapsed = collapsed;
            self.recalculate_bounds();
            self.dirty = true;
        }
    }

    /// 切换标题栏并重算边界；关闭标题栏时终止移动手势。
    pub fn set_title_bar(&mut self, enabled: bool) {
        if self.title_bar != enabled {
            self.title_bar = enabled;
            if !enabled {
                if matches!(self.gesture, WindowGesture::Dragging { .. }) {
                    self.gesture = WindowGesture::Idle;
                }
            }
            self.recalculate_bounds();
            self.dirty = true;
        }
    }

    /// 配置关闭按钮并清除其按压状态，变化重算装饰边界。
    pub fn set_closable(&mut self, closable: bool) {
        if self.closable != closable {
            self.closable = closable;
            self.chrome_interaction.close_pressed = false;
            self.recalculate_bounds();
            self.dirty = true;
        }
    }

    /// 配置折叠能力；禁用时同时展开并重算边界。
    pub fn set_collapsible(&mut self, collapsible: bool) {
        if self.collapsible != collapsible {
            self.collapsible = collapsible;
            if !collapsible {
                self.collapsed = false;
            }
            self.recalculate_bounds();
            self.dirty = true;
        }
    }

    /// 配置缩放能力；禁用时结束缩放并清空活动边，变化重算边界。
    pub fn set_resizable(&mut self, resizable: bool) {
        if self.resizable != resizable {
            self.resizable = resizable;
            if !resizable {
                if self.gesture.is_resizing() {
                    self.gesture = WindowGesture::Idle;
                }
            }
            self.recalculate_bounds();
            self.dirty = true;
        }
    }

    /// 配置后续几何更新是否受父区域约束；变化仅标脏，不立即钳制现有几何。
    pub fn set_constrain_to_parent(&mut self, constrain: bool) {
        if self.constrain_to_parent != constrain {
            self.constrain_to_parent = constrain;
            self.dirty = true;
        }
    }

    /// 配置内容 Panel 的水平滚动能力，变化标脏并在后续布局同步。
    pub fn set_horizontal_scroll(&mut self, enabled: bool) {
        if self.allow_hscroll != enabled {
            self.allow_hscroll = enabled;
            self.dirty = true;
        }
    }

    /// 配置内容 Panel 的垂直滚动能力，变化标脏并在后续布局同步。
    pub fn set_vertical_scroll(&mut self, enabled: bool) {
        if self.allow_vscroll != enabled {
            self.allow_vscroll = enabled;
            self.dirty = true;
        }
    }

    pub fn content(&self) -> &Panel {
        &self.content
    }

    /// 取得保留内容 Panel 的可变引用；本方法自身不标脏，实际变更由 Panel 的失效协议报告。
    pub fn content_mut(&mut self) -> &mut Panel {
        &mut self.content
    }

    /// 返回当前标题栏边界。
    pub fn title_bar_bounds(&self) -> Rect {
        self.chrome_bounds.title_bar
    }

    /// 返回当前折叠按钮边界。
    pub fn collapse_button_bounds(&self) -> Rect {
        self.chrome_bounds.collapse_button
    }

    /// 返回当前关闭按钮边界。
    pub fn close_button_bounds(&self) -> Rect {
        self.chrome_bounds.close_button
    }

    /// 返回已排列内容区域。
    pub fn content_bounds(&self) -> Rect {
        self.chrome_bounds.content
    }

    /// 返回当前右下缩放手柄边界。
    pub fn resize_handle_bounds(&self) -> Rect {
        self.chrome_bounds.resize_handle
    }

    fn hit_test_resize(&self, position: Vec2) -> ResizeEdges {
        if !self.resizable || self.collapsed || self.maximized {
            return ResizeEdges::default();
        }
        if !rect_contains(self.bounds, position) {
            return ResizeEdges::default();
        }

        // 优先使用右下角的尺寸拖拽手柄。
        if rect_contains(self.chrome_bounds.resize_handle, position) {
            return ResizeEdges {
                right: true,
                bottom: true,
                ..Default::default()
            };
        }

        let margin = self.style.resize_edge_size.max(0.0);
        if margin <= 0.0 {
            return ResizeEdges::default();
        }

        let mut edges = ResizeEdges::default();

        let near_left = position.x <= self.bounds.min.x + margin;
        let near_right = position.x >= self.bounds.max.x - margin;
        if near_left && near_right {
            if (position.x - self.bounds.min.x) <= (self.bounds.max.x - position.x) {
                edges.left = true;
            } else {
                edges.right = true;
            }
        } else if near_left {
            edges.left = true;
        } else if near_right {
            edges.right = true;
        }

        let near_top = position.y <= self.bounds.min.y + margin;
        let near_bottom = position.y >= self.bounds.max.y - margin;
        if near_top && near_bottom {
            if (position.y - self.bounds.min.y) <= (self.bounds.max.y - position.y) {
                edges.top = true;
            } else {
                edges.bottom = true;
            }
        } else if near_top {
            edges.top = true;
        } else if near_bottom {
            edges.bottom = true;
        }

        edges
    }

    fn perform_resize(&mut self, pointer: Vec2) -> (bool, bool) {
        let WindowGesture::Resizing {
            edges,
            start_pointer,
            start_position,
            start_size,
        } = self.gesture
        else {
            return (false, false);
        };
        if !edges.any() {
            return (false, false);
        }

        let mut left = start_position.x;
        let mut right = start_position.x + start_size.x;
        let mut top = start_position.y;
        let mut bottom = start_position.y + start_size.y;

        let delta = pointer - start_pointer;

        if edges.left {
            left += delta.x;
        }
        if edges.right {
            right += delta.x;
        }
        if edges.top {
            top += delta.y;
        }
        if edges.bottom {
            bottom += delta.y;
        }

        if self.constrain_to_parent {
            let parent_min = self.chrome_bounds.parent.min;
            let parent_max = self.chrome_bounds.parent.max;
            if edges.left {
                left = left.max(parent_min.x);
            }
            if edges.right {
                right = right.min(parent_max.x);
            }
            if edges.top {
                top = top.max(parent_min.y);
            }
            if edges.bottom {
                bottom = bottom.min(parent_max.y);
            }
        }

        let mut width = right - left;
        if width < self.min_size.x {
            if edges.left && !edges.right {
                left = right - self.min_size.x;
                if self.constrain_to_parent {
                    left = left.max(self.chrome_bounds.parent.min.x);
                    right = left + self.min_size.x;
                    right = right.min(self.chrome_bounds.parent.max.x);
                    left = right - self.min_size.x;
                }
            } else {
                right = left + self.min_size.x;
                if self.constrain_to_parent && edges.right && !edges.left {
                    right = right.min(self.chrome_bounds.parent.max.x);
                    left = right - self.min_size.x;
                }
            }
            width = self.min_size.x;
        }

        let mut height = bottom - top;
        if height < self.min_size.y {
            if edges.top && !edges.bottom {
                top = bottom - self.min_size.y;
                if self.constrain_to_parent {
                    top = top.max(self.chrome_bounds.parent.min.y);
                    bottom = top + self.min_size.y;
                    bottom = bottom.min(self.chrome_bounds.parent.max.y);
                    top = bottom - self.min_size.y;
                }
            } else {
                bottom = top + self.min_size.y;
                if self.constrain_to_parent && edges.bottom && !edges.top {
                    bottom = bottom.min(self.chrome_bounds.parent.max.y);
                    top = bottom - self.min_size.y;
                }
            }
            height = self.min_size.y;
        }

        let new_position = Vec2::new(left, top);
        let new_size = Vec2::new(width, height);

        let moved = (new_position - self.world_position).length_squared() > 1e-4;
        let resized = (new_size - self.size).length_squared() > 1e-4;

        if !moved && !resized {
            return (false, false);
        }

        self.world_position = new_position;
        self.position = self.world_position - self.parent_origin;
        self.size = new_size;
        self.recalculate_bounds();
        self.dirty = true;
        (resized, moved)
    }

    fn recalculate_bounds(&mut self) {
        let actual_height = if self.collapsed {
            self.style.title_bar_height
        } else {
            self.size.y
        };
        self.world_position = self.parent_origin + self.position;
        self.bounds = Rect::from_min_max(
            self.world_position,
            Vec2::new(
                self.world_position.x + self.size.x,
                self.world_position.y + actual_height,
            ),
        );

        if self.title_bar {
            self.chrome_bounds.title_bar = Rect::from_min_max(
                self.bounds.min,
                Vec2::new(
                    self.bounds.max.x,
                    self.bounds.min.y + self.style.title_bar_height,
                ),
            );
        } else {
            self.chrome_bounds.title_bar = Rect::from_min_max(self.bounds.min, self.bounds.min);
        }

        if self.title_bar && self.collapsible {
            let size = self.style.button_size;
            let top_left = Vec2::new(
                self.chrome_bounds.title_bar.min.x + self.style.padding.x,
                self.chrome_bounds.title_bar.min.y + (self.style.title_bar_height - size.y).max(0.0) * 0.5,
            );
            self.chrome_bounds.collapse_button = Rect::from_min_max(top_left, top_left + size);
        } else {
            self.chrome_bounds.collapse_button =
                Rect::from_min_max(self.chrome_bounds.title_bar.min, self.chrome_bounds.title_bar.min);
        }

        if self.title_bar && self.closable {
            let size = self.style.button_size;
            let top_left = Vec2::new(
                self.chrome_bounds.title_bar.max.x - self.style.padding.x - size.x,
                self.chrome_bounds.title_bar.min.y + (self.style.title_bar_height - size.y).max(0.0) * 0.5,
            );
            self.chrome_bounds.close_button = Rect::from_min_max(top_left, top_left + size);
        } else {
            self.chrome_bounds.close_button =
                Rect::from_min_max(self.chrome_bounds.title_bar.max, self.chrome_bounds.title_bar.max);
        }

        if self.resizable && !self.collapsed && !self.maximized {
            let size = Vec2::splat(self.style.resize_handle_size);
            self.chrome_bounds.resize_handle = Rect::from_min_max(self.bounds.max - size, self.bounds.max);
        } else {
            self.chrome_bounds.resize_handle = Rect::from_min_max(self.bounds.max, self.bounds.max);
        }

        if self.title_bar && self.maximizable {
            let size = self.style.button_size;
            let right = if self.closable {
                self.chrome_bounds.close_button.min.x - self.style.button_spacing
            } else {
                self.chrome_bounds.title_bar.max.x - self.style.padding.x
            };
            let min = Vec2::new(
                right - size.x,
                self.chrome_bounds.title_bar.min.y + (self.style.title_bar_height - size.y).max(0.) * 0.5,
            );
            self.chrome_bounds.maximize_button = Rect::from_min_max(min, min + size);
        } else {
            self.chrome_bounds.maximize_button =
                Rect::from_min_max(self.chrome_bounds.title_bar.max, self.chrome_bounds.title_bar.max);
        }

        let mut text_left = if self.title_bar && self.collapsible {
            self.chrome_bounds.collapse_button.max.x + self.style.button_spacing
        } else {
            self.chrome_bounds.title_bar.min.x + self.style.padding.x
        };
        let text_right = if self.title_bar && self.maximizable {
            self.chrome_bounds.maximize_button.min.x - self.style.button_spacing
        } else if self.title_bar && self.closable {
            self.chrome_bounds.close_button.min.x - self.style.button_spacing
        } else {
            self.chrome_bounds.title_bar.max.x - self.style.padding.x
        };
        if self.title_icon.is_some() {
            let min = Vec2::new(
                text_left,
                self.chrome_bounds.title_bar.min.y + (self.style.title_bar_height - 16.) * 0.5,
            );
            self.chrome_bounds.title_icon = if min.x + 16. <= text_right {
                Rect::from_min_max(min, min + Vec2::splat(16.))
            } else {
                Rect::from_min_max(min, min)
            };
            text_left += 24.;
        } else {
            self.chrome_bounds.title_icon =
                Rect::from_min_max(self.chrome_bounds.title_bar.min, self.chrome_bounds.title_bar.min);
        }
        self.chrome_bounds.title_text = Rect::from_min_max(
            Vec2::new(text_left, self.chrome_bounds.title_bar.min.y),
            Vec2::new(text_right.max(text_left), self.chrome_bounds.title_bar.max.y),
        );

        if self.open && !self.collapsed {
            let padding = self.style.content_padding.unwrap_or(self.style.padding);
            let top = if self.title_bar {
                self.chrome_bounds.title_bar.max.y
            } else {
                self.bounds.min.y
            };
            let min = Vec2::new(self.bounds.min.x + padding.x, top + padding.y);
            let max = Vec2::new(self.bounds.max.x - padding.x, self.bounds.max.y - padding.y);
            self.chrome_bounds.content =
                Rect::from_min_max(min, Vec2::new(max.x.max(min.x), max.y.max(min.y)));
        } else {
            self.chrome_bounds.content = Rect::from_min_max(self.bounds.min, self.bounds.min);
        }
    }

    pub fn update_interaction(&mut self, interaction: EventState) -> WindowEvent {
        let mut event = WindowEvent::default();
        let previous_hover = (
            self.chrome_interaction.collapse_hovered,
            self.chrome_interaction.close_hovered,
            self.chrome_interaction.maximize_hovered,
        );
        if !self.open {
            self.gesture = WindowGesture::Idle;
            self.pointer_down = false;
            self.chrome_interaction.collapse_pressed = false;
            self.chrome_interaction.close_pressed = false;
            self.chrome_interaction.maximize_pressed = false;
            self.chrome_interaction.maximize_hovered = false;
            self.chrome_interaction.collapse_hovered = false;
            self.chrome_interaction.close_hovered = false;
            self.chrome_interaction.resize_hovered = false;
            self.chrome_interaction.hover_edges = ResizeEdges::default();
            return event;
        }

        let mut pointer_position = None;
        let mut pointer_pressed = false;
        let mut pointer_released = false;

        if let Some(pointer) = interaction.pointer {
            pointer_position = Some(pointer.position);
            pointer_pressed = pointer.pressed;
            pointer_released = pointer.released;
        }

        let just_pressed = pointer_pressed && !self.pointer_down;
        let just_released = pointer_released
            || (pointer_position.is_some() && !pointer_pressed && self.pointer_down);
        if pointer_position.is_some() {
            self.pointer_down = pointer_pressed;
        }

        self.chrome_interaction.collapse_hovered = false;
        self.chrome_interaction.close_hovered = false;
        self.chrome_interaction.maximize_hovered = false;
        if !self.gesture.is_resizing() {
            self.chrome_interaction.resize_hovered = false;
            self.chrome_interaction.hover_edges = ResizeEdges::default();
        }

        if let Some(position) = pointer_position {
            let in_bounds = rect_contains(self.bounds, position);
            if !in_bounds && !pointer_pressed {
                self.gesture = WindowGesture::Idle;
                if !self.gesture.is_resizing() {
                    self.chrome_interaction.hover_edges = ResizeEdges::default();
                }
            }

            let in_title_bar = self.title_bar && rect_contains(self.chrome_bounds.title_bar, position);
            let in_collapse = self.title_bar
                && self.collapsible
                && rect_contains(self.chrome_bounds.collapse_button, position);
            let in_close = self.title_bar
                && self.closable
                && rect_contains(self.chrome_bounds.close_button, position);
            let in_maximize = self.title_bar
                && self.maximizable
                && rect_contains(self.chrome_bounds.maximize_button, position);
            let mut resize_edges = ResizeEdges::default();
            if self.resizable && !self.collapsed && !self.maximized {
                resize_edges = self.hit_test_resize(position);
                if in_collapse || in_close || in_maximize {
                    resize_edges = ResizeEdges::default();
                }
            }
            let in_resize = resize_edges.any();

            self.chrome_interaction.collapse_hovered = in_collapse;
            self.chrome_interaction.close_hovered = in_close;
            self.chrome_interaction.maximize_hovered = in_maximize;
            self.chrome_interaction.resize_hovered = in_resize;
            if !self.gesture.is_resizing() {
                self.chrome_interaction.hover_edges = if in_resize {
                    resize_edges
                } else {
                    ResizeEdges::default()
                };
            }

            if self.collapsible {
                if just_pressed && in_collapse {
                    self.chrome_interaction.collapse_pressed = true;
                    self.dirty = true;
                }
                if self.chrome_interaction.collapse_pressed && just_released {
                    if in_collapse {
                        self.collapsed = !self.collapsed;
                        self.recalculate_bounds();
                        self.dirty = true;
                        event.collapsed = Some(self.collapsed);
                    }
                    self.chrome_interaction.collapse_pressed = false;
                }
            }

            if self.maximizable {
                if just_pressed && in_maximize {
                    self.chrome_interaction.maximize_pressed = true;
                    self.dirty = true;
                }
                if self.chrome_interaction.maximize_pressed && just_released {
                    if in_maximize {
                        let old_position = self.position;
                        let old_size = self.size;
                        self.set_maximized(!self.maximized);
                        event.maximized = Some(self.maximized);
                        event.moved = old_position != self.position;
                        event.resized = old_size != self.size;
                    }
                    self.chrome_interaction.maximize_pressed = false;
                    self.dirty = true;
                }
            }

            if self.closable {
                if just_pressed && in_close {
                    self.chrome_interaction.close_pressed = true;
                    self.dirty = true;
                }
                if self.chrome_interaction.close_pressed && just_released {
                    if in_close {
                        self.open = false;
                        self.gesture = WindowGesture::Idle;
                        self.dirty = true;
                        event.closed = true;
                    }
                    self.chrome_interaction.close_pressed = false;
                }
            }

            if self.title_bar
                && !self.maximized
                && just_pressed
                && in_title_bar
                && !in_collapse
                && !in_close
                && !in_maximize
                && !in_resize
            {
                self.gesture = WindowGesture::Dragging {
                    offset: position - self.world_position,
                };
            }

            if let WindowGesture::Dragging { offset } = self.gesture
                && pointer_pressed
            {
                let mut new_position = position - offset;
                if self.constrain_to_parent {
                    let parent_min = self.chrome_bounds.parent.min;
                    let parent_max = self.chrome_bounds.parent.max;
                    let actual_height = if self.collapsed {
                        self.style.title_bar_height
                    } else {
                        self.size.y
                    };
                    let max_x = (parent_max.x - self.size.x).max(parent_min.x);
                    let max_y = (parent_max.y - actual_height).max(parent_min.y);
                    new_position.x = new_position.x.clamp(parent_min.x, max_x);
                    new_position.y = new_position.y.clamp(parent_min.y, max_y);
                }
                if (new_position - self.world_position).length_squared() > 1e-4 {
                    self.world_position = new_position;
                    self.position = self.world_position - self.parent_origin;
                    self.recalculate_bounds();
                    self.dirty = true;
                    event.moved = true;
                }
            }

            if self.resizable && !self.maximized {
                if just_pressed && in_resize {
                    self.gesture = WindowGesture::Resizing {
                        edges: resize_edges,
                        start_pointer: position,
                        start_position: self.world_position,
                        start_size: self.size,
                    };
                }
                if self.gesture.is_resizing() && pointer_pressed {
                    let (resized, moved) = self.perform_resize(position);
                    if resized {
                        event.resized = true;
                    }
                    if moved {
                        event.moved = true;
                    }
                }
            }
        }

        if just_released {
            self.chrome_interaction.maximize_pressed = false;
            self.gesture = WindowGesture::Idle;
            if self.chrome_interaction.collapse_pressed {
                self.chrome_interaction.collapse_pressed = false;
                self.dirty = true;
            }
            if self.chrome_interaction.close_pressed {
                self.chrome_interaction.close_pressed = false;
                self.dirty = true;
            }
            if !self.gesture.is_resizing() {
                self.chrome_interaction.hover_edges = ResizeEdges::default();
            }
        }

        if !self.open {
            event.closed = true;
        }

        if event.closed {
            self.gesture = WindowGesture::Idle;
        }

        if event.closed {
            self.chrome_interaction.collapse_hovered = false;
            self.chrome_interaction.close_hovered = false;
            self.chrome_interaction.resize_hovered = false;
            self.chrome_interaction.hover_edges = ResizeEdges::default();
        }

        if !self.collapsed && !self.open {
            self.chrome_bounds.content = Rect::from_min_max(self.bounds.min, self.bounds.min);
        }
        if previous_hover
            != (
                self.chrome_interaction.collapse_hovered,
                self.chrome_interaction.close_hovered,
                self.chrome_interaction.maximize_hovered,
            )
        {
            self.dirty = true;
        }

        event
    }

    pub fn cursor_icon(&self) -> Option<CursorIcon> {
        if !self.open || self.collapsed || !self.resizable || self.maximized {
            return None;
        }

        if let Some(edges) = self.gesture.resize_edges() {
            return edges.to_cursor_icon();
        }

        if self.chrome_interaction.resize_hovered {
            return self.chrome_interaction.hover_edges.to_cursor_icon();
        }

        None
    }

    fn update_from_window_event(&self, event: WindowEvent) -> WidgetUpdate {
        let mut output = WidgetUpdate {
            cursor_icon: self.cursor_icon(),
            // 路由事件必须在本帧绘制及 `mark_clean` 清除保留脏标记之前请求子内容排列。
            // 仅更新 bounds 只能改变窗口装饰，无法更新其中托管的运行视口。
            layout_requested: event.moved
                || event.resized
                || event.collapsed.is_some()
                || event.maximized.is_some()
                || event.closed,
            ..WidgetUpdate::default()
        };
        if event.moved {
            output
                .actions
                .push(UiAction::new(self.id, UiActionKind::Moved));
        }
        if event.resized {
            output
                .actions
                .push(UiAction::new(self.id, UiActionKind::Resized));
        }
        if let Some(collapsed) = event.collapsed {
            output.actions.push(UiAction::new(
                self.id,
                if collapsed {
                    UiActionKind::Collapsed
                } else {
                    UiActionKind::Expanded
                },
            ));
        }
        if event.closed {
            output
                .actions
                .push(UiAction::new(self.id, UiActionKind::Closed));
        }
        output
    }

    fn render_title_bar(&self, renderer: &mut Renderer) {
        let radii = if self.collapsed {
            self.style.corner_radii
        } else {
            self.style.title_bar_corner_radii
        };
        renderer.draw_rounded_rect(
            self.chrome_bounds.title_bar,
            radii,
            Some(self.style.title_bar_color),
            None,
        );

        if self.style.transparent_idle_chrome && self.style.border_width > 0. && !self.collapsed {
            let y = self.chrome_bounds.title_bar.max.y - self.style.border_width * 0.5;
            renderer.draw_polyline(
                &[
                    Vec2::new(self.chrome_bounds.title_bar.min.x, y),
                    Vec2::new(self.chrome_bounds.title_bar.max.x, y),
                ],
                StrokeStyle::new(self.style.border_color, self.style.border_width),
                false,
            );
        }

        if self.collapsible {
            let fill = if self.chrome_interaction.collapse_pressed {
                self.style.button_pressed_color
            } else if self.chrome_interaction.collapse_hovered {
                self.style.button_hover_color
            } else {
                self.style.button_idle_color
            };
            let border = if self.style.border_width > f32::EPSILON {
                Some(StrokeStyle::new(
                    self.style.border_color,
                    self.style.border_width.min(1.0),
                ))
            } else {
                None
            };
            renderer.draw_rounded_rect(
                self.chrome_bounds.collapse_button,
                self.style.button_corner_radii,
                Some(fill),
                border,
            );
            let icon = if self.collapsed { "▶" } else { "▼" };
            let layout =
                renderer.layout_text(icon, self.style.button_icon_font_size, Vec2::ZERO, None);
            let size = layout.bounds.size();
            let origin = Vec2::new(
                self.chrome_bounds.collapse_button.min.x
                    + (self.chrome_bounds.collapse_button.width() - size.x).max(0.0) * 0.5,
                self.chrome_bounds.collapse_button.min.y
                    + (self.chrome_bounds.collapse_button.height() - size.y).max(0.0) * 0.5,
            );
            renderer.draw_text(
                origin,
                icon,
                self.style.button_icon_color,
                self.style.button_icon_font_size,
                None,
            );
        }

        if self.maximizable {
            self.render_chrome_button(
                renderer,
                self.chrome_bounds.maximize_button,
                self.chrome_interaction.maximize_hovered,
                self.chrome_interaction.maximize_pressed,
                &if self.maximized {
                    RESTORE_ICON
                } else {
                    MAXIMIZE_ICON
                },
            );
        }
        if self.closable {
            self.render_chrome_button(
                renderer,
                self.chrome_bounds.close_button,
                self.chrome_interaction.close_hovered,
                self.chrome_interaction.close_pressed,
                &CLOSE_ICON,
            );
        }
        if self.chrome_bounds.title_text.width() > 0. {
            renderer.push_clip(self.chrome_bounds.title_text);
            let center_y = (self.chrome_bounds.title_bar.min.y + self.chrome_bounds.title_bar.max.y) * 0.5;
            let title = renderer.layout_text(
                &self.title,
                self.style.title_font_size,
                Vec2::new(self.chrome_bounds.title_text.min.x, 0.),
                None,
            );
            draw_centered_title(renderer, &title, center_y, self.style.title_text_color);
            if !self.subtitle.is_empty() {
                let x = self.chrome_bounds.title_text.min.x + title.bounds.width() + 8.;
                if x < self.chrome_bounds.title_text.max.x {
                    let subtitle = renderer.layout_text(
                        &self.subtitle,
                        self.style.subtitle_font_size,
                        Vec2::new(x, 0.),
                        None,
                    );
                    draw_centered_title(
                        renderer,
                        &subtitle,
                        center_y,
                        self.style.subtitle_text_color,
                    );
                }
            }
            renderer.pop_clip();
        }
        if let Some(icon) = &self.title_icon {
            renderer.push_clip(self.chrome_bounds.title_bar);
            renderer.draw_icon(icon, self.chrome_bounds.title_icon, self.style.button_icon_color);
            renderer.pop_clip();
        }
    }

    fn render_chrome_button(
        &self,
        renderer: &mut Renderer,
        bounds: Rect,
        hovered: bool,
        pressed: bool,
        icon: &crate::IconRef,
    ) {
        let fill = if pressed {
            self.style.button_pressed_color
        } else if hovered {
            self.style.button_hover_color
        } else {
            self.style.button_idle_color
        };
        if !self.style.transparent_idle_chrome || hovered || pressed {
            let border = (self.style.border_width > f32::EPSILON).then(|| {
                StrokeStyle::new(self.style.border_color, self.style.border_width.min(1.))
            });
            renderer.draw_rounded_rect(bounds, self.style.button_corner_radii, Some(fill), border);
        }
        if *icon == CLOSE_ICON && !self.style.transparent_idle_chrome {
            // 旧窗口不要求图标注册表，保留原有 X 绘制。
            let inset = (bounds.width().min(bounds.height()) * 0.35)
                .max(self.style.button_icon_line_width * 0.5);
            let a = bounds.min + Vec2::splat(inset);
            let b = bounds.max - Vec2::splat(inset);
            let stroke = StrokeStyle::new(
                self.style.button_icon_color,
                self.style.button_icon_line_width,
            );
            renderer.draw_polyline(&[a, b], stroke, false);
            renderer.draw_polyline(&[Vec2::new(b.x, a.y), Vec2::new(a.x, b.y)], stroke, false);
        } else {
            renderer.draw_icon(icon, icon_rect(bounds), self.style.button_icon_color);
        }
    }
}

impl Widget for Window {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Dialog,
            label: Some(self.title.clone()),
            expanded: Some(!self.collapsed),
            ..WidgetSemantics::default()
        }
    }

    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: SemanticsRole::Dialog,
            label: Some(budget.copy_text(&self.title)?),
            expanded: Some(!self.collapsed),
            ..Default::default()
        })
    }

    fn semantics_children(&self) -> Vec<crate::SemanticsNode> {
        if !self.open || !self.title_bar {
            return Vec::new();
        }
        let mut children = Vec::with_capacity(2);
        for (id, bounds, label, enabled) in [
            (
                self.maximize_button_id,
                self.chrome_bounds.maximize_button,
                if self.maximized {
                    "还原"
                } else {
                    "最大化"
                },
                self.maximizable,
            ),
            (
                self.close_button_id,
                self.chrome_bounds.close_button,
                "关闭",
                self.closable,
            ),
        ] {
            if enabled {
                children.push(crate::SemanticsNode {
                    id,
                    owner: self.id,
                    bounds,
                    enabled: true,
                    clips_children: false,
                    focused: false,
                    semantics: WidgetSemantics {
                        role: SemanticsRole::Button,
                        label: Some(label.into()),
                        actions: vec![crate::SemanticsActionKind::Activate],
                        ..Default::default()
                    },
                    children: Vec::new(),
                });
            }
        }
        children
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if !self.open || !self.title_bar || *action != crate::SemanticsAction::Activate {
            return None;
        }
        let mut event = WindowEvent::default();
        if target == self.maximize_button_id && self.maximizable {
            let before_position = self.position;
            let before_size = self.size;
            self.set_maximized(!self.maximized);
            event.maximized = Some(self.maximized);
            event.resized = self.size != before_size;
            event.moved = self.position != before_position;
        } else if target == self.close_button_id && self.closable {
            self.set_open(false);
            self.gesture = WindowGesture::Idle;
            self.chrome_interaction.maximize_pressed = false;
            self.chrome_interaction.close_pressed = false;
            event.closed = true;
        } else {
            return None;
        }
        Some(self.update_from_window_event(event))
    }

    fn collect_icon_requests(&self, collector: &mut crate::IconRequestCollector) {
        if !self.open || !self.title_bar {
            return;
        }
        if let Some(icon) = &self.title_icon {
            collector.request(icon, self.chrome_bounds.title_icon);
        }
        if self.maximizable {
            let icon = if self.maximized {
                RESTORE_ICON
            } else {
                MAXIMIZE_ICON
            };
            collector.request(&icon, icon_rect(self.chrome_bounds.maximize_button));
        }
        if self.closable && self.style.transparent_idle_chrome {
            collector.request(&CLOSE_ICON, icon_rect(self.chrome_bounds.close_button));
        }
    }

    fn handle_event(
        &mut self,
        ctx: &mut super::widget::EventContext<'_>,
        event: &super::widget::UiEvent,
    ) {
        use super::widget::{PointerEventKind, UiEventKind, UiEventPhase};
        // 子控件拥有其事件；冒泡不能使窗口装饰进入待操作状态。
        if ctx.phase() != UiEventPhase::Target || ctx.target() != self.id {
            return;
        }
        if let UiEventKind::Pointer(pointer) = &event.kind {
            if pointer.kind == PointerEventKind::Leave
                && (self.gesture.is_active() || self.chrome_interaction.any_button_pressed())
            {
                return;
            }
            match pointer.kind {
                PointerEventKind::Down => ctx.capture_pointer(),
                PointerEventKind::Up => ctx.release_pointer(),
                PointerEventKind::Cancel => {
                    self.gesture = WindowGesture::Idle;
                    self.pointer_down = false;
                    self.chrome_interaction.clear_all();
                    self.dirty = true;
                    ctx.release_pointer();
                    return;
                }
                PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Leave => {}
            }
        } else {
            return;
        }
        if let Some(interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let update = self.apply_event_state(interaction, 0.0, ctx.motion_theme());
            ctx.apply_widget_update(update);
        }
    }

    fn apply_event_state(
        &mut self,
        interaction: EventState,
        _delta_seconds: f32,
        _motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let event = Window::update_interaction(self, interaction);
        self.update_from_window_event(event)
    }

    fn preferred_size(&self) -> Vec2 {
        if self.collapsed {
            Vec2::new(self.size.x, self.style.title_bar_height)
        } else {
            self.size
        }
    }

    fn layout_participation(&self) -> crate::widgets::widget::LayoutParticipation {
        crate::widgets::widget::LayoutParticipation::Overlay
    }

    fn visibility(&self) -> crate::widgets::widget::WidgetVisibility {
        if self.open {
            crate::widgets::widget::WidgetVisibility::Visible
        } else {
            crate::widgets::widget::WidgetVisibility::Collapsed
        }
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.parent_origin = origin;
        self.chrome_bounds.parent = Rect::from_min_max(
            origin,
            Vec2::new(origin.x + max_size.x, origin.y + max_size.y),
        );

        self.has_parent_layout = true;
        if self.maximized {
            self.position = Vec2::ZERO;
            self.size = nonnegative_size(max_size);
        } else if self.constrain_to_parent {
            // 宿主尺寸小于 min_size 时，仍保持所有窗口装饰可达。
            self.clamp_geometry_to_parent();
        }

        self.recalculate_bounds();

        if self.open && !self.collapsed {
            let content_size = Vec2::new(
                (self.chrome_bounds.content.width()).max(0.0),
                (self.chrome_bounds.content.height()).max(0.0),
            );
            let origin = self.chrome_bounds.content.min;
            self.content
                .arrange(Rect::from_min_max(origin, origin + content_size));
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if !self.open {
            return;
        }

        let border = if self.style.border_width > f32::EPSILON {
            Some(StrokeStyle::new(
                self.style.border_color,
                self.style.border_width,
            ))
        } else {
            None
        };
        renderer.draw_rounded_rect_with_shadow(
            self.bounds,
            self.style.corner_radii,
            Some(self.style.background),
            border,
            self.style.shadow,
        );

        if self.title_bar {
            self.render_title_bar(renderer);
        }

        if !self.collapsed {
            let clip_width = self.chrome_bounds.content.max.x - self.chrome_bounds.content.min.x;
            let clip_height = self.chrome_bounds.content.max.y - self.chrome_bounds.content.min.y;
            let use_clip = clip_width > 0.0 && clip_height > 0.0;
            if use_clip {
                renderer.push_clip(self.chrome_bounds.content);
            }
            renderer.render_widget(&self.content);
            if use_clip {
                renderer.pop_clip();
            }
        }
    }

    fn overlay_descriptor(&self) -> Option<super::overlay::OverlayDescriptor> {
        self.open.then_some(super::overlay::OverlayDescriptor {
            kind: super::overlay::OverlayKind::Window,
            bounds: self.bounds,
            pointer_policy: super::overlay::OverlayPointerPolicy::BlockWithin,
            dismiss_policy: super::overlay::OverlayDismissPolicy::MANUAL,
            focus_scope: false,
            portal: true,
            creates_stacking_context: true,
        })
    }

    fn is_dirty(&self) -> bool {
        if self.dirty {
            return true;
        }
        self.open && !self.collapsed && self.content.is_dirty()
    }

    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if self.dirty {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        if self.open && !self.collapsed {
            self.content.mark_clean();
        }
    }

    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(usize::from(self.open && !self.collapsed))
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        if index == 0 && self.open && !self.collapsed {
            Some(&self.content)
        } else {
            None
        }
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        if index == 0 && self.open && !self.collapsed {
            Some(&mut self.content)
        } else {
            None
        }
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if self.open && !self.collapsed {
            visitor(&self.content);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if self.open && !self.collapsed {
            visitor(&mut self.content);
        }
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.content);
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.content);
    }

    fn hit_test_visible(&self) -> bool {
        self.is_open()
    }

    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.chrome_bounds.content())
    }

    fn captures_pointer_before_children(&self, position: Vec2) -> bool {
        // 紧凑内容留边允许子控件延伸到缩放手柄处。后代命中前只预留真实窗口装饰区域；
        // 内容点击须保留正常 Target，不能启动窗口手势。
        self.open
            && (self.hit_test_resize(position).any()
                || (self.title_bar && rect_contains(self.chrome_bounds.title_bar, position)))
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.style = WindowStyle::from_theme(theme);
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

/// 窗口的样式配置，控制标题栏、背景与阴影等外观参数。
#[derive(Clone, Copy, Debug)]
pub struct WindowStyle {
    pub background: Color32,
    pub border_color: Color32,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub shadow: Option<Shadow>,
    pub title_bar_color: Color32,
    pub title_text_color: Color32,
    pub title_font_size: f32,
    pub subtitle_font_size: f32,
    pub subtitle_text_color: Color32,
    pub title_bar_height: f32,
    pub title_bar_corner_radii: CornerRadii,
    pub padding: Vec2,
    /// None 保留旧的标题／内容共用留边。
    pub content_padding: Option<Vec2>,
    /// 仅在悬停或按压时绘制按钮装饰。
    pub transparent_idle_chrome: bool,
    pub button_size: Vec2,
    pub button_spacing: f32,
    pub button_idle_color: Color32,
    pub button_hover_color: Color32,
    pub button_pressed_color: Color32,
    pub button_icon_color: Color32,
    pub button_icon_font_size: f32,
    pub button_icon_line_width: f32,
    pub button_corner_radii: CornerRadii,
    pub resize_handle_size: f32,
    pub resize_edge_size: f32,
}

impl Default for WindowStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl WindowStyle {
    /// 从当前主题及给定角色生成样式快照；本方法不注册持续主题订阅。
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        Self {
            background: palette.elevated,
            border_color: palette.border,
            border_width: 1.0,
            corner_radii: CornerRadii::same(theme.metrics.overlay_corner_radius),
            shadow: Some(Shadow {
                offset: Vec2::new(0.0, 12.0),
                spread: 0.0,
                blur: 28.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 120),
            }),
            title_bar_color: palette.surface,
            title_text_color: palette.text,
            title_font_size: theme.typography.text.font_size,
            subtitle_font_size: 12.,
            subtitle_text_color: palette.muted,
            title_bar_height: 32.0,
            title_bar_corner_radii: CornerRadii::new(
                theme.metrics.overlay_corner_radius,
                theme.metrics.overlay_corner_radius,
                0.0,
                0.0,
            ),
            padding: Vec2::new(12.0, 10.0),
            content_padding: None,
            transparent_idle_chrome: false,
            button_size: Vec2::new(24.0, 24.0),
            button_spacing: 6.0,
            button_idle_color: palette.surface,
            button_hover_color: palette.elevated,
            button_pressed_color: palette.field,
            button_icon_color: palette.text,
            button_icon_font_size: 16.0,
            button_icon_line_width: 2.0,
            button_corner_radii: CornerRadii::same(6.0),
            resize_handle_size: 14.0,
            resize_edge_size: 6.0,
        }
    }
}

fn nonnegative_size(size: Vec2) -> Vec2 {
    Vec2::new(size.x.max(0.), size.y.max(0.))
}

fn icon_rect(bounds: Rect) -> Rect {
    let size = Vec2::splat(16.0_f32.min(bounds.width()).min(bounds.height()).max(0.));
    let min = (bounds.min + bounds.max - size) * 0.5;
    Rect::from_min_max(min, min + size)
}

fn draw_centered_title(
    renderer: &mut Renderer,
    layout: &crate::font::TextLayout,
    center_y: f32,
    color: Color32,
) {
    let ink = layout
        .glyphs
        .iter()
        .fold(None::<(f32, f32)>, |bounds, glyph| {
            Some(match bounds {
                Some((top, bottom)) => (top.min(glyph.rect.min.y), bottom.max(glyph.rect.max.y)),
                None => (glyph.rect.min.y, glyph.rect.max.y),
            })
        });
    let text_center = ink.map_or(
        (layout.bounds.min.y + layout.bounds.max.y) * 0.5,
        |(top, bottom)| (top + bottom) * 0.5,
    );
    let translated =
        crate::font::translate_text_layout(layout, Vec2::new(0., center_y - text_center));
    let _ = renderer.draw_text_layout(&translated, color);
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constrained_window_shrinks_with_host_and_keeps_close_control_accessible() {
        let mut window = Window::new("viewport constrained");
        window.set_constrain_to_parent(true);
        window.set_size(Vec2::new(900., 700.));
        window.set_position(Vec2::new(500., 500.));
        let origin = Vec2::new(24., 35.);
        for viewport in [Vec2::new(420., 260.), Vec2::new(160., 100.)] {
            window.layout(origin, viewport);
            assert!(window.bounds().min.x >= origin.x && window.bounds().min.y >= origin.y);
            assert!(
                window.bounds().max.x <= origin.x + viewport.x
                    && window.bounds().max.y <= origin.y + viewport.y
            );
            let close = window.close_button_bounds();
            assert!(close.width() > 0. && close.height() > 0.);
            assert!(close.min.x >= origin.x && close.min.y >= origin.y);
            assert!(close.max.x <= origin.x + viewport.x && close.max.y <= origin.y + viewport.y);
            assert!(window.content_bounds().width() > 0. && window.content_bounds().height() > 0.);
        }
        window.layout(origin, Vec2::new(640., 480.));
        window.set_size(Vec2::new(500., 300.));
        window.layout(origin, Vec2::new(640., 480.));
        assert_eq!(window.size(), Vec2::new(500., 300.));
    }

    #[test]
    fn position_remains_relative_to_parent_after_layout() {
        let mut window = Window::new("test");
        let relative = Vec2::new(24.0, 36.0);
        let parent_origin = Vec2::new(100.0, 80.0);
        window.set_position(relative);

        window.layout(parent_origin, Vec2::new(640.0, 480.0));

        assert_eq!(window.position(), relative);
        assert_eq!(window.bounds().min, parent_origin + relative);
    }
    fn pointer(
        scene: &mut crate::UiScene,
        position: Vec2,
        down: bool,
        pressed: bool,
        released: bool,
    ) -> crate::UiFrame {
        scene.update(
            Vec2::new(800., 600.),
            crate::UiInput {
                pointer: Some(super::super::widget::PointerState {
                    position,
                    pressed: down,
                    released,
                }),
                pointer_pressed: pressed,
                ..Default::default()
            },
        )
    }
    fn routed_window() -> (crate::UiScene, WidgetId) {
        let mut window = Window::new("captured resize");
        window.set_position(Vec2::new(40., 30.));
        window.set_size(Vec2::new(260., 180.));
        window.set_min_size(Vec2::new(100., 80.));
        window.set_constrain_to_parent(true);
        let id = window.id();
        let mut scene = crate::UiScene::from_boxed(Box::new(window));
        scene.update(Vec2::new(800., 600.), Default::default());
        (scene, id)
    }
    fn corner(scene: &crate::UiScene, id: WidgetId) -> Vec2 {
        scene
            .with_widget(id, |widget| {
                let bounds = widget
                    .as_any()
                    .downcast_ref::<Window>()
                    .unwrap()
                    .resize_handle_bounds();
                (bounds.min + bounds.max) * 0.5
            })
            .unwrap()
    }
    fn size(scene: &crate::UiScene, id: WidgetId) -> Vec2 {
        scene
            .with_widget(id, |widget| {
                widget.as_any().downcast_ref::<Window>().unwrap().size()
            })
            .unwrap()
    }
    #[test]
    fn routed_shrink_then_outward_expand_keeps_capture_across_pointer_leave() {
        let (mut scene, id) = routed_window();
        let original = size(&scene, id);
        let start = corner(&scene, id);
        assert_eq!(scene.hit_test_widget(start), Some(id));
        pointer(&mut scene, start, true, true, false);
        let end = start - Vec2::new(40., 30.);
        assert!(
            pointer(&mut scene, end, true, false, false)
                .actions
                .iter()
                .any(|action| action.source == id && action.kind == UiActionKind::Resized)
        );
        pointer(&mut scene, end, false, false, true);
        let shrunk = size(&scene, id);
        assert!(shrunk.x < original.x && shrunk.y < original.y);
        let start = corner(&scene, id);
        pointer(&mut scene, start, true, true, false);
        let end = start + Vec2::new(25., 20.);
        // 捕获的 Move 到来前，实际指针已位于原 Window 外。
        assert_ne!(scene.hit_test_widget(end), Some(id));
        assert!(
            pointer(&mut scene, end, true, false, false)
                .actions
                .iter()
                .any(|action| action.source == id && action.kind == UiActionKind::Resized)
        );
        pointer(&mut scene, end, false, false, true);
        let grown = size(&scene, id);
        assert!(grown.x > shrunk.x && grown.y > shrunk.y);
        scene.with_widget(id, |widget| {
            let window = widget.as_any().downcast_ref::<Window>().unwrap();
            assert!(!window.gesture.is_active() && !window.pointer_down);
        });
    }
    #[test]
    fn routed_window_geometry_rearranges_content_immediately_and_idle_stays_clean() {
        let (mut scene, id) = routed_window();
        let assert_content =
            |scene: &crate::UiScene| {
                scene.with_widget(id, |widget| {
                let window = widget.as_any().downcast_ref::<Window>().unwrap();
                assert_eq!(window.content().bounds(), window.content_bounds(),
                    "routed geometry must arrange the actual child viewport in the same frame");
            }).unwrap();
            };
        assert_content(&scene);
        let start = corner(&scene, id);
        pointer(&mut scene, start, true, true, false);
        let end = start - Vec2::new(40., 30.);
        let resized = pointer(&mut scene, end, true, false, false);
        assert!(
            resized
                .actions
                .iter()
                .any(|action| action.source == id && action.kind == UiActionKind::Resized)
        );
        assert!(resized.timings.layout_passes > 0);
        assert_content(&scene);
        pointer(&mut scene, end, false, false, true);
        let title = scene
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Window>()
                    .unwrap()
                    .title_bar_bounds()
            })
            .unwrap();
        let start = title.min + Vec2::new(80., 12.);
        pointer(&mut scene, start, true, true, false);
        let end = start + Vec2::new(25., 20.);
        let moved = pointer(&mut scene, end, true, false, false);
        assert!(
            moved
                .actions
                .iter()
                .any(|action| action.source == id && action.kind == UiActionKind::Moved)
        );
        assert!(moved.timings.layout_passes > 0);
        assert_content(&scene);
        pointer(&mut scene, end, false, false, true);
        scene.update(Vec2::new(800., 600.), Default::default());
        let idle = scene.update(Vec2::new(800., 600.), Default::default());
        assert_eq!(
            idle.timings.layout_passes, 0,
            "an unchanged window must not relayout every frame"
        );
    }
    #[test]
    fn routed_capture_cancellation_ends_resize_and_a_new_gesture_can_start() {
        let (mut scene, id) = routed_window();
        let start = corner(&scene, id);
        pointer(&mut scene, start, true, true, false);
        scene.update(
            Vec2::new(800., 600.),
            crate::UiInput {
                window_focused: Some(false),
                ..Default::default()
            },
        );
        scene.with_widget(id, |widget| {
            let window = widget.as_any().downcast_ref::<Window>().unwrap();
            assert!(!window.gesture.is_active() && !window.pointer_down);
        });
        scene.update(
            Vec2::new(800., 600.),
            crate::UiInput {
                window_focused: Some(true),
                ..Default::default()
            },
        );
        let before = size(&scene, id);
        let start = corner(&scene, id);
        pointer(&mut scene, start, true, true, false);
        let end = start + Vec2::new(15., 10.);
        pointer(&mut scene, end, true, false, false);
        pointer(&mut scene, end, false, false, true);
        let after = size(&scene, id);
        assert!(after.x > before.x && after.y > before.y);
    }
}
