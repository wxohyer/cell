//! `Window` 的状态模型、几何边界、样式与互斥手势枚举。

use math::{Color32, CornerRadii, Rect, Vec2};

use super::super::cursor::CursorIcon;
use crate::frame::Shadow;
use crate::layout::Panel;
use crate::style::Theme;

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
pub(super) struct ResizeEdges {
    pub(super) left: bool,
    pub(super) right: bool,
    pub(super) top: bool,
    pub(super) bottom: bool,
}

impl ResizeEdges {
    pub(super) fn any(&self) -> bool {
        self.left || self.right || self.top || self.bottom
    }

    pub(super) fn to_cursor_icon(self) -> Option<CursorIcon> {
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
pub(super) enum GestureState {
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

impl GestureState {
    pub(super) fn is_active(self) -> bool {
        !matches!(self, Self::Idle)
    }

    pub(super) fn is_resizing(self) -> bool {
        matches!(self, Self::Resizing { .. })
    }

    pub(super) fn resize_edges(self) -> Option<ResizeEdges> {
        match self {
            Self::Resizing { edges, .. } => Some(edges),
            _ => None,
        }
    }
}

/// 窗口装饰按钮与交互热区的悬停/按压状态。

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct WindowChromeInteraction {
    pub(super) collapse_hovered: bool,
    pub(super) collapse_pressed: bool,
    pub(super) close_hovered: bool,
    pub(super) close_pressed: bool,
    pub(super) maximize_hovered: bool,
    pub(super) maximize_pressed: bool,
    pub(super) resize_hovered: bool,
    pub(super) hover_edges: ResizeEdges,
}

impl WindowChromeInteraction {
    pub(super) fn any_button_pressed(self) -> bool {
        self.close_pressed || self.collapse_pressed || self.maximize_pressed
    }

    pub(super) fn clear_all(&mut self) {
        *self = Self::default();
    }
}

/// 窗口内部标题栏、按钮、内容区与父容器几何边界。

#[derive(Clone, Copy, Debug)]
pub(super) struct WindowChromeBounds {
    pub(super) title_bar: Rect,
    pub(super) collapse_button: Rect,
    pub(super) close_button: Rect,
    pub(super) maximize_button: Rect,
    pub(super) resize_handle: Rect,
    pub(super) content: Rect,
    pub(super) title_text: Rect,
    pub(super) title_icon: Rect,
    pub(super) parent: Rect,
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

/// 窗口配置与可变状态模型。
pub(super) struct WindowModel {
    pub(super) title: String,
    pub(super) subtitle: String,
    pub(super) title_icon: Option<crate::IconRef>,
    pub(super) content: Panel,
    pub(super) open: bool,
    pub(super) collapsed: bool,
    pub(super) title_bar: bool,
    pub(super) closable: bool,
    pub(super) maximizable: bool,
    pub(super) maximized: bool,
    pub(super) collapsible: bool,
    pub(super) resizable: bool,
    pub(super) constrain_to_parent: bool,
    pub(super) allow_hscroll: bool,
    pub(super) allow_vscroll: bool,
    pub(super) theme_managed: bool,
    pub(super) dirty: bool,
}

/// 窗口位置、尺寸与派生装饰边界集合。
pub(super) struct WindowGeometry {
    pub(super) position: Vec2,
    pub(super) world_position: Vec2,
    pub(super) size: Vec2,
    pub(super) min_size: Vec2,
    pub(super) normal_geometry: Option<(Vec2, Vec2)>,
    pub(super) has_parent_layout: bool,
    pub(super) bounds: Rect,
    pub(super) parent_origin: Vec2,
    pub(super) chrome_bounds: WindowChromeBounds,
}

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
