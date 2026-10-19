//! 可拖动、可调整大小的窗口控件。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind,
    cursor::CursorIcon,
    widget::{
        EventState, SemanticsRole, Widget, WidgetId, WidgetSemantics, WidgetUpdate,
        estimate_text_size,
    },
};
use crate::frame::Shadow;
use crate::layout::Panel;
use crate::motion::MotionTheme;
use crate::renderer::{Renderer, StrokeStyle};
use crate::style::Theme;

/// 窗口交互事件：描述一次更新中状态是否发生变化。
#[derive(Clone, Debug, Default)]
pub struct WindowEvent {
    pub moved: bool,
    pub resized: bool,
    pub collapsed: Option<bool>,
    pub closed: bool,
}

impl WindowEvent {
    pub fn is_empty(&self) -> bool {
        !self.moved && !self.resized && self.collapsed.is_none() && !self.closed
    }
}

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

/// 可拖拽、可折叠的浮动窗口控件，内置标题栏与内容容器。
pub struct Window {
    id: WidgetId,
    title: String,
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
    collapsible: bool,
    resizable: bool,
    constrain_to_parent: bool,
    allow_hscroll: bool,
    allow_vscroll: bool,
    bounds: Rect,
    title_bar_bounds: Rect,
    collapse_button_bounds: Rect,
    close_button_bounds: Rect,
    resize_handle_bounds: Rect,
    content_bounds: Rect,
    title_text_origin: Vec2,
    parent_origin: Vec2,
    parent_bounds: Rect,
    collapse_hovered: bool,
    collapse_pressed: bool,
    close_hovered: bool,
    close_pressed: bool,
    resize_hovered: bool,
    hover_edges: ResizeEdges,
    dragging: bool,
    drag_offset: Vec2,
    resizing: bool,
    resize_edges: ResizeEdges,
    resize_start_pointer: Vec2,
    resize_start_position: Vec2,
    resize_start_size: Vec2,
    pointer_down: bool,
    theme_managed: bool,
    dirty: bool,
}

impl Window {
    pub fn new(title: impl Into<String>) -> Self {
        Self::themed(
            title.into(),
            WindowStyle::from_theme(&Theme::default()),
            true,
        )
    }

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
            collapsible: true,
            resizable: true,
            constrain_to_parent: false,
            allow_hscroll: false,
            allow_vscroll: true,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            title_bar_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            collapse_button_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            close_button_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            resize_handle_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            content_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            title_text_origin: Vec2::ZERO,
            parent_origin: Vec2::ZERO,
            parent_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            collapse_hovered: false,
            collapse_pressed: false,
            close_hovered: false,
            close_pressed: false,
            resize_hovered: false,
            hover_edges: ResizeEdges::default(),
            dragging: false,
            drag_offset: Vec2::ZERO,
            resizing: false,
            resize_edges: ResizeEdges::default(),
            resize_start_pointer: Vec2::ZERO,
            resize_start_position: Vec2::ZERO,
            resize_start_size: Vec2::ZERO,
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

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn set_title(&mut self, title: impl Into<String>) {
        let new_title = title.into();
        if self.title != new_title {
            self.title = new_title;
            self.dirty = true;
        }
    }

    pub fn style(&self) -> &WindowStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut WindowStyle {
        self.theme_managed = false;
        self.dirty = true;
        &mut self.style
    }

    pub fn set_position(&mut self, position: Vec2) {
        if (self.position - position).length_squared() > f32::EPSILON {
            self.position = position;
            self.world_position = self.parent_origin + self.position;
            self.recalculate_bounds();
            self.dirty = true;
        }
    }

    pub fn position(&self) -> Vec2 {
        self.position
    }

    pub fn set_size(&mut self, size: Vec2) {
        let mut new_size = Vec2::new(size.x.max(self.min_size.x), size.y.max(self.min_size.y));
        if (self.size - new_size).length_squared() > f32::EPSILON {
            if self.constrain_to_parent {
                let available = self.parent_bounds.max - self.world_position;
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

    pub fn set_min_size(&mut self, min_size: Vec2) {
        self.min_size = min_size;
        self.set_size(self.size);
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn set_open(&mut self, open: bool) {
        if self.open != open {
            self.open = open;
            self.dirty = true;
        }
    }

    pub fn is_collapsed(&self) -> bool {
        self.collapsed
    }

    pub fn set_collapsed(&mut self, collapsed: bool) {
        if self.collapsed != collapsed {
            self.collapsed = collapsed;
            self.recalculate_bounds();
            self.dirty = true;
        }
    }

    pub fn set_title_bar(&mut self, enabled: bool) {
        if self.title_bar != enabled {
            self.title_bar = enabled;
            if !enabled {
                self.dragging = false;
            }
            self.recalculate_bounds();
            self.dirty = true;
        }
    }

    pub fn set_closable(&mut self, closable: bool) {
        if self.closable != closable {
            self.closable = closable;
            self.dirty = true;
        }
    }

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

    pub fn set_resizable(&mut self, resizable: bool) {
        if self.resizable != resizable {
            self.resizable = resizable;
            if !resizable {
                self.resizing = false;
                self.resize_edges = ResizeEdges::default();
            }
            self.recalculate_bounds();
            self.dirty = true;
        }
    }

    pub fn set_constrain_to_parent(&mut self, constrain: bool) {
        if self.constrain_to_parent != constrain {
            self.constrain_to_parent = constrain;
            self.dirty = true;
        }
    }

    pub fn set_horizontal_scroll(&mut self, enabled: bool) {
        if self.allow_hscroll != enabled {
            self.allow_hscroll = enabled;
            self.dirty = true;
        }
    }

    pub fn set_vertical_scroll(&mut self, enabled: bool) {
        if self.allow_vscroll != enabled {
            self.allow_vscroll = enabled;
            self.dirty = true;
        }
    }

    pub fn content(&self) -> &Panel {
        &self.content
    }

    pub fn content_mut(&mut self) -> &mut Panel {
        &mut self.content
    }

    pub fn title_bar_bounds(&self) -> Rect {
        self.title_bar_bounds
    }

    pub fn collapse_button_bounds(&self) -> Rect {
        self.collapse_button_bounds
    }

    pub fn close_button_bounds(&self) -> Rect {
        self.close_button_bounds
    }

    pub fn content_bounds(&self) -> Rect {
        self.content_bounds
    }

    pub fn resize_handle_bounds(&self) -> Rect {
        self.resize_handle_bounds
    }

    fn hit_test_resize(&self, position: Vec2) -> ResizeEdges {
        if !self.resizable || self.collapsed {
            return ResizeEdges::default();
        }
        if !rect_contains(self.bounds, position) {
            return ResizeEdges::default();
        }

        // 优先使用右下角的尺寸拖拽手柄。
        if rect_contains(self.resize_handle_bounds, position) {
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
        if !self.resizing || !self.resize_edges.any() {
            return (false, false);
        }

        let mut left = self.resize_start_position.x;
        let mut right = self.resize_start_position.x + self.resize_start_size.x;
        let mut top = self.resize_start_position.y;
        let mut bottom = self.resize_start_position.y + self.resize_start_size.y;

        let delta = pointer - self.resize_start_pointer;

        if self.resize_edges.left {
            left += delta.x;
        }
        if self.resize_edges.right {
            right += delta.x;
        }
        if self.resize_edges.top {
            top += delta.y;
        }
        if self.resize_edges.bottom {
            bottom += delta.y;
        }

        if self.constrain_to_parent {
            let parent_min = self.parent_bounds.min;
            let parent_max = self.parent_bounds.max;
            if self.resize_edges.left {
                left = left.max(parent_min.x);
            }
            if self.resize_edges.right {
                right = right.min(parent_max.x);
            }
            if self.resize_edges.top {
                top = top.max(parent_min.y);
            }
            if self.resize_edges.bottom {
                bottom = bottom.min(parent_max.y);
            }
        }

        let mut width = right - left;
        if width < self.min_size.x {
            if self.resize_edges.left && !self.resize_edges.right {
                left = right - self.min_size.x;
                if self.constrain_to_parent {
                    left = left.max(self.parent_bounds.min.x);
                    right = left + self.min_size.x;
                    right = right.min(self.parent_bounds.max.x);
                    left = right - self.min_size.x;
                }
            } else {
                right = left + self.min_size.x;
                if self.constrain_to_parent && self.resize_edges.right && !self.resize_edges.left {
                    right = right.min(self.parent_bounds.max.x);
                    left = right - self.min_size.x;
                }
            }
            width = self.min_size.x;
        }

        let mut height = bottom - top;
        if height < self.min_size.y {
            if self.resize_edges.top && !self.resize_edges.bottom {
                top = bottom - self.min_size.y;
                if self.constrain_to_parent {
                    top = top.max(self.parent_bounds.min.y);
                    bottom = top + self.min_size.y;
                    bottom = bottom.min(self.parent_bounds.max.y);
                    top = bottom - self.min_size.y;
                }
            } else {
                bottom = top + self.min_size.y;
                if self.constrain_to_parent && self.resize_edges.bottom && !self.resize_edges.top {
                    bottom = bottom.min(self.parent_bounds.max.y);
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
            self.title_bar_bounds = Rect::from_min_max(
                self.bounds.min,
                Vec2::new(
                    self.bounds.max.x,
                    self.bounds.min.y + self.style.title_bar_height,
                ),
            );
        } else {
            self.title_bar_bounds = Rect::from_min_max(self.bounds.min, self.bounds.min);
        }

        if self.title_bar && self.collapsible {
            let size = self.style.button_size;
            let top_left = Vec2::new(
                self.title_bar_bounds.min.x + self.style.padding.x,
                self.title_bar_bounds.min.y + (self.style.title_bar_height - size.y).max(0.0) * 0.5,
            );
            self.collapse_button_bounds = Rect::from_min_max(top_left, top_left + size);
        } else {
            self.collapse_button_bounds =
                Rect::from_min_max(self.title_bar_bounds.min, self.title_bar_bounds.min);
        }

        if self.title_bar && self.closable {
            let size = self.style.button_size;
            let top_left = Vec2::new(
                self.title_bar_bounds.max.x - self.style.padding.x - size.x,
                self.title_bar_bounds.min.y + (self.style.title_bar_height - size.y).max(0.0) * 0.5,
            );
            self.close_button_bounds = Rect::from_min_max(top_left, top_left + size);
        } else {
            self.close_button_bounds =
                Rect::from_min_max(self.title_bar_bounds.max, self.title_bar_bounds.max);
        }

        if self.resizable && !self.collapsed {
            let size = Vec2::splat(self.style.resize_handle_size);
            self.resize_handle_bounds = Rect::from_min_max(self.bounds.max - size, self.bounds.max);
        } else {
            self.resize_handle_bounds = Rect::from_min_max(self.bounds.max, self.bounds.max);
        }

        let text_left = if self.title_bar && self.collapsible {
            self.collapse_button_bounds.max.x + self.style.button_spacing
        } else {
            self.title_bar_bounds.min.x + self.style.padding.x
        };
        let text_right = if self.title_bar && self.closable {
            self.close_button_bounds.min.x - self.style.button_spacing
        } else {
            self.title_bar_bounds.max.x - self.style.padding.x
        };
        let text_width = (text_right - text_left).max(0.0);
        let text_height = estimate_text_size(&self.title, self.style.title_font_size).y;
        self.title_text_origin = Vec2::new(
            text_left,
            self.title_bar_bounds.min.y
                + (self.style.title_bar_height - text_height).max(0.0) * 0.5,
        );
        if text_width <= 0.0 {
            self.title_text_origin.x = self.title_bar_bounds.min.x + self.style.padding.x;
        }

        if self.open && !self.collapsed {
            let padding = self.style.padding;
            let top = if self.title_bar {
                self.title_bar_bounds.max.y
            } else {
                self.bounds.min.y
            };
            let min = Vec2::new(self.bounds.min.x + padding.x, top + padding.y);
            let max = Vec2::new(self.bounds.max.x - padding.x, self.bounds.max.y - padding.y);
            self.content_bounds = Rect::from_min_max(min, max);
        } else {
            self.content_bounds = Rect::from_min_max(self.bounds.min, self.bounds.min);
        }
    }

    pub fn update_interaction(&mut self, interaction: EventState) -> WindowEvent {
        let mut event = WindowEvent::default();
        if !self.open {
            self.dragging = false;
            self.resizing = false;
            self.pointer_down = false;
            self.collapse_pressed = false;
            self.close_pressed = false;
            self.collapse_hovered = false;
            self.close_hovered = false;
            self.resize_hovered = false;
            self.hover_edges = ResizeEdges::default();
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
        let just_released = pointer_released || (!pointer_pressed && self.pointer_down);
        self.pointer_down = pointer_pressed;

        self.collapse_hovered = false;
        self.close_hovered = false;
        if !self.resizing {
            self.resize_hovered = false;
            self.hover_edges = ResizeEdges::default();
        }

        if let Some(position) = pointer_position {
            let in_bounds = rect_contains(self.bounds, position);
            if !in_bounds && !pointer_pressed {
                self.dragging = false;
                self.resizing = false;
                self.resize_edges = ResizeEdges::default();
                if !self.resizing {
                    self.hover_edges = ResizeEdges::default();
                }
            }

            let in_title_bar = self.title_bar && rect_contains(self.title_bar_bounds, position);
            let in_collapse = self.title_bar
                && self.collapsible
                && rect_contains(self.collapse_button_bounds, position);
            let in_close = self.title_bar
                && self.closable
                && rect_contains(self.close_button_bounds, position);
            let mut resize_edges = ResizeEdges::default();
            if self.resizable && !self.collapsed {
                resize_edges = self.hit_test_resize(position);
                if in_collapse || in_close {
                    resize_edges = ResizeEdges::default();
                }
            }
            let in_resize = resize_edges.any();

            self.collapse_hovered = in_collapse;
            self.close_hovered = in_close;
            self.resize_hovered = in_resize;
            if !self.resizing {
                self.hover_edges = if in_resize {
                    resize_edges
                } else {
                    ResizeEdges::default()
                };
            }

            if self.collapsible {
                if just_pressed && in_collapse {
                    self.collapse_pressed = true;
                    self.dirty = true;
                }
                if self.collapse_pressed && just_released {
                    if in_collapse {
                        self.collapsed = !self.collapsed;
                        self.recalculate_bounds();
                        self.dirty = true;
                        event.collapsed = Some(self.collapsed);
                    }
                    self.collapse_pressed = false;
                }
            }

            if self.closable {
                if just_pressed && in_close {
                    self.close_pressed = true;
                    self.dirty = true;
                }
                if self.close_pressed && just_released {
                    if in_close {
                        self.open = false;
                        self.dragging = false;
                        self.resizing = false;
                        self.dirty = true;
                        event.closed = true;
                    }
                    self.close_pressed = false;
                }
            }

            if self.title_bar
                && just_pressed
                && in_title_bar
                && !in_collapse
                && !in_close
                && !in_resize
            {
                self.dragging = true;
                self.drag_offset = position - self.world_position;
            }

            if self.dragging && pointer_pressed {
                let mut new_position = position - self.drag_offset;
                if self.constrain_to_parent {
                    let parent_min = self.parent_bounds.min;
                    let parent_max = self.parent_bounds.max;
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

            if self.resizable {
                if just_pressed && in_resize {
                    self.resizing = true;
                    self.resize_edges = resize_edges;
                    self.resize_start_pointer = position;
                    self.resize_start_position = self.world_position;
                    self.resize_start_size = self.size;
                }
                if self.resizing && pointer_pressed {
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
            self.dragging = false;
            self.resizing = false;
            self.resize_edges = ResizeEdges::default();
            if self.collapse_pressed {
                self.collapse_pressed = false;
                self.dirty = true;
            }
            if self.close_pressed {
                self.close_pressed = false;
                self.dirty = true;
            }
            if !self.resizing {
                self.hover_edges = ResizeEdges::default();
            }
        }

        if !self.open {
            event.closed = true;
        }

        if event.closed {
            self.dragging = false;
            self.resizing = false;
            self.resize_edges = ResizeEdges::default();
        }

        if event.closed {
            self.collapse_hovered = false;
            self.close_hovered = false;
            self.resize_hovered = false;
            self.hover_edges = ResizeEdges::default();
        }

        if !self.collapsed && !self.open {
            self.content_bounds = Rect::from_min_max(self.bounds.min, self.bounds.min);
        }

        event
    }

    pub fn cursor_icon(&self) -> Option<CursorIcon> {
        if !self.open || self.collapsed || !self.resizable {
            return None;
        }

        if self.resizing {
            return self.resize_edges.to_cursor_icon();
        }

        if self.resize_hovered {
            return self.hover_edges.to_cursor_icon();
        }

        None
    }

    fn render_title_bar(&self, renderer: &mut Renderer) {
        let radii = if self.collapsed {
            self.style.corner_radii
        } else {
            self.style.title_bar_corner_radii
        };
        renderer.draw_rounded_rect(
            self.title_bar_bounds,
            radii,
            Some(self.style.title_bar_color),
            None,
        );

        if self.collapsible {
            let fill = if self.collapse_pressed {
                self.style.button_pressed_color
            } else if self.collapse_hovered {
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
                self.collapse_button_bounds,
                self.style.button_corner_radii,
                Some(fill),
                border,
            );
            let icon = if self.collapsed { "▶" } else { "▼" };
            let layout =
                renderer.layout_text(icon, self.style.button_icon_font_size, Vec2::ZERO, None);
            let size = layout.bounds.size();
            let origin = Vec2::new(
                self.collapse_button_bounds.min.x
                    + (self.collapse_button_bounds.width() - size.x).max(0.0) * 0.5,
                self.collapse_button_bounds.min.y
                    + (self.collapse_button_bounds.height() - size.y).max(0.0) * 0.5,
            );
            renderer.draw_text(
                origin,
                icon,
                self.style.button_icon_color,
                self.style.button_icon_font_size,
                None,
            );
        }

        if self.closable {
            let fill = if self.close_pressed {
                self.style.button_pressed_color
            } else if self.close_hovered {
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
                self.close_button_bounds,
                self.style.button_corner_radii,
                Some(fill),
                border,
            );
            let inset = {
                let min_side = self
                    .close_button_bounds
                    .width()
                    .min(self.close_button_bounds.height());
                (min_side * 0.35).max(self.style.button_icon_line_width * 0.5)
            };
            let stroke = StrokeStyle::new(
                self.style.button_icon_color,
                self.style.button_icon_line_width,
            );
            let top_left = Vec2::new(
                self.close_button_bounds.min.x + inset,
                self.close_button_bounds.min.y + inset,
            );
            let bottom_right = Vec2::new(
                self.close_button_bounds.max.x - inset,
                self.close_button_bounds.max.y - inset,
            );
            let top_right = Vec2::new(bottom_right.x, top_left.y);
            let bottom_left = Vec2::new(top_left.x, bottom_right.y);
            renderer.draw_polyline(&[top_left, bottom_right], stroke, false);
            renderer.draw_polyline(&[top_right, bottom_left], stroke, false);
        }

        renderer.draw_text(
            self.title_text_origin,
            &self.title,
            self.style.title_text_color,
            self.style.title_font_size,
            Some(self.title_bar_bounds.width()),
        );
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

    fn handle_event(
        &mut self,
        ctx: &mut super::widget::EventContext<'_>,
        event: &super::widget::UiEvent,
    ) {
        use super::widget::{PointerEventKind, UiEventKind, UiEventPhase};
        if let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.kind == PointerEventKind::Leave
            && (self.dragging || self.resizing || self.close_pressed || self.collapse_pressed)
        {
            // Leave updates the hover path; it does not retire pointer capture.
            // An outward resize leaves the old bounds before the captured Move
            // updates them. Normalizing Leave to pointer=None would infer a
            // release and silently end this still-held gesture.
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
        let mut output = WidgetUpdate {
            cursor_icon: self.cursor_icon(),
            // Routed events must request the child arrangement before this frame
            // is painted and mark_clean retires the retained dirty bit. Bounds
            // alone update the window chrome, not its hosted runtime viewport.
            layout_requested: event.moved
                || event.resized
                || event.collapsed.is_some()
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
        self.parent_bounds = Rect::from_min_max(
            origin,
            Vec2::new(origin.x + max_size.x, origin.y + max_size.y),
        );

        if self.constrain_to_parent {
            // A smaller host must keep the title bar and close affordance reachable,
            // even when its viewport is smaller than this window's normal minimum.
            self.size = Vec2::new(
                self.size.x.min(max_size.x.max(0.)),
                self.size.y.min(max_size.y.max(0.)),
            );
            let parent_min = self.parent_bounds.min;
            let parent_max = self.parent_bounds.max;
            let actual_height = if self.collapsed {
                self.style.title_bar_height
            } else {
                self.size.y
            };
            let mut world = self.parent_origin + self.position;
            let max_x = (parent_max.x - self.size.x).max(parent_min.x);
            let max_y = (parent_max.y - actual_height).max(parent_min.y);
            world.x = world.x.clamp(parent_min.x, max_x);
            world.y = world.y.clamp(parent_min.y, max_y);
            self.world_position = world;
            self.position = self.world_position - self.parent_origin;
        } else {
            self.world_position = self.parent_origin + self.position;
        }

        self.recalculate_bounds();

        if self.open && !self.collapsed {
            let content_size = Vec2::new(
                (self.content_bounds.width()).max(0.0),
                (self.content_bounds.height()).max(0.0),
            );
            let origin = self.content_bounds.min;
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
            let clip_width = self.content_bounds.max.x - self.content_bounds.min.x;
            let clip_height = self.content_bounds.max.y - self.content_bounds.min.y;
            let use_clip = clip_width > 0.0 && clip_height > 0.0;
            if use_clip {
                renderer.push_clip(self.content_bounds);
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
        Some(self.content_bounds())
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
    pub title_bar_height: f32,
    pub title_bar_corner_radii: CornerRadii,
    pub padding: Vec2,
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
            title_bar_height: 32.0,
            title_bar_corner_radii: CornerRadii::new(
                theme.metrics.overlay_corner_radius,
                theme.metrics.overlay_corner_radius,
                0.0,
                0.0,
            ),
            padding: Vec2::new(12.0, 10.0),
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
        // The actual pointer is outside the old Window before its captured Move.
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
            assert!(!window.resizing && !window.dragging && !window.pointer_down);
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
            assert!(!window.resizing && !window.dragging && !window.pointer_down);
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
