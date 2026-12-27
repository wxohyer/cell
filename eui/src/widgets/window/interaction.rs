//! `Window` 的指针拖拽、边缘缩放、标题栏按钮与语义事件处理。

use math::Rect;

use super::Window;
use super::layout::rect_contains;
use super::state::{GestureState, ResizeEdges, WindowEvent};
use super::super::{
    UiAction, UiActionKind,
    cursor::CursorIcon,
    widget::{EventState, WidgetUpdate},
};

impl Window {
    pub fn update_interaction(&mut self, interaction: EventState) -> WindowEvent {
        let mut event = WindowEvent::default();
        let previous_hover = (
            self.chrome_interaction.collapse_hovered,
            self.chrome_interaction.close_hovered,
            self.chrome_interaction.maximize_hovered,
        );
        if !self.model.open {
            self.gesture = GestureState::Idle;
            self.pointer_down = false;
            self.chrome_interaction.collapse_pressed = false;
            self.chrome_interaction.close_pressed = false;
            self.chrome_interaction.maximize_pressed = false;
            self.chrome_interaction.maximize_hovered = false;
            self.chrome_interaction.collapse_hovered = false;
            self.chrome_interaction.close_hovered = false;
            self.chrome_interaction.resize_hovered = false;
            self.chrome_interaction.hover_edges = ResizeEdges::default();
            self.chrome_interaction.surface_hovered = false;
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
            let in_bounds = rect_contains(self.geometry.bounds, position);
            if !in_bounds && !pointer_pressed {
                self.gesture = GestureState::Idle;
                if !self.gesture.is_resizing() {
                    self.chrome_interaction.hover_edges = ResizeEdges::default();
                }
            }

            let in_title_bar = self.model.title_bar && rect_contains(self.geometry.chrome_bounds.title_bar, position);
            let in_collapse = self.model.title_bar
                && self.model.collapsible
                && rect_contains(self.geometry.chrome_bounds.collapse_button, position);
            let in_close = self.model.title_bar
                && self.model.closable
                && rect_contains(self.geometry.chrome_bounds.close_button, position);
            let in_maximize = self.model.title_bar
                && self.model.maximizable
                && rect_contains(self.geometry.chrome_bounds.maximize_button, position);
            let mut resize_edges = ResizeEdges::default();
            if self.model.resizable && !self.model.collapsed && !self.model.maximized {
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

            if self.model.collapsible {
                if just_pressed && in_collapse {
                    self.chrome_interaction.collapse_pressed = true;
                    self.model.dirty = true;
                }
                if self.chrome_interaction.collapse_pressed && just_released {
                    if in_collapse {
                        self.model.collapsed = !self.model.collapsed;
                        self.recalculate_bounds();
                        self.model.dirty = true;
                        event.collapsed = Some(self.model.collapsed);
                    }
                    self.chrome_interaction.collapse_pressed = false;
                }
            }

            if self.model.maximizable {
                if just_pressed && in_maximize {
                    self.chrome_interaction.maximize_pressed = true;
                    self.model.dirty = true;
                }
                if self.chrome_interaction.maximize_pressed && just_released {
                    if in_maximize {
                        let old_position = self.geometry.position;
                        let old_size = self.geometry.size;
                        self.set_maximized(!self.model.maximized);
                        event.maximized = Some(self.model.maximized);
                        event.moved = old_position != self.geometry.position;
                        event.resized = old_size != self.geometry.size;
                    }
                    self.chrome_interaction.maximize_pressed = false;
                    self.model.dirty = true;
                }
            }

            if self.model.closable {
                if just_pressed && in_close {
                    self.chrome_interaction.close_pressed = true;
                    self.model.dirty = true;
                }
                if self.chrome_interaction.close_pressed && just_released {
                    if in_close {
                        self.model.open = false;
                        self.gesture = GestureState::Idle;
                        self.model.dirty = true;
                        event.closed = true;
                    }
                    self.chrome_interaction.close_pressed = false;
                }
            }

            if self.model.title_bar
                && !self.model.maximized
                && just_pressed
                && in_title_bar
                && !in_collapse
                && !in_close
                && !in_maximize
                && !in_resize
            {
                self.gesture = GestureState::Dragging {
                    offset: position - self.geometry.world_position,
                };
            }

            if let GestureState::Dragging { offset } = self.gesture
                && pointer_pressed
            {
                let mut new_position = position - offset;
                if self.model.constrain_to_parent {
                    let parent_min = self.geometry.chrome_bounds.parent.min;
                    let parent_max = self.geometry.chrome_bounds.parent.max;
                    let actual_height = if self.model.collapsed {
                        self.style.title_bar_height
                    } else {
                        self.geometry.size.y
                    };
                    let max_x = (parent_max.x - self.geometry.size.x).max(parent_min.x);
                    let max_y = (parent_max.y - actual_height).max(parent_min.y);
                    new_position.x = new_position.x.clamp(parent_min.x, max_x);
                    new_position.y = new_position.y.clamp(parent_min.y, max_y);
                }
                if (new_position - self.geometry.world_position).length_squared() > 1e-4 {
                    self.geometry.world_position = new_position;
                    self.geometry.position = self.geometry.world_position - self.geometry.parent_origin;
                    self.recalculate_bounds();
                    self.model.dirty = true;
                    event.moved = true;
                }
            }

            if self.model.resizable && !self.model.maximized {
                if just_pressed && in_resize {
                    self.gesture = GestureState::Resizing {
                        edges: resize_edges,
                        start_pointer: position,
                        start_position: self.geometry.world_position,
                        start_size: self.geometry.size,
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
            self.gesture = GestureState::Idle;
            if self.chrome_interaction.collapse_pressed {
                self.chrome_interaction.collapse_pressed = false;
                self.model.dirty = true;
            }
            if self.chrome_interaction.close_pressed {
                self.chrome_interaction.close_pressed = false;
                self.model.dirty = true;
            }
            if !self.gesture.is_resizing() {
                self.chrome_interaction.hover_edges = ResizeEdges::default();
            }
        }

        if !self.model.open {
            event.closed = true;
        }

        if event.closed {
            self.gesture = GestureState::Idle;
        }

        if event.closed {
            self.chrome_interaction.collapse_hovered = false;
            self.chrome_interaction.close_hovered = false;
            self.chrome_interaction.resize_hovered = false;
            self.chrome_interaction.hover_edges = ResizeEdges::default();
        }

        if !self.model.collapsed && !self.model.open {
            self.geometry.chrome_bounds.content = Rect::from_min_max(self.geometry.bounds.min, self.geometry.bounds.min);
        }
        if previous_hover
            != (
                self.chrome_interaction.collapse_hovered,
                self.chrome_interaction.close_hovered,
                self.chrome_interaction.maximize_hovered,
            )
        {
            self.model.dirty = true;
        }

        event
    }

    pub fn cursor_icon(&self) -> Option<CursorIcon> {
        if !self.model.open || self.model.collapsed || !self.model.resizable || self.model.maximized {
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

    pub(super) fn update_from_window_event(&self, event: WindowEvent) -> WidgetUpdate {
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

    pub(super) fn handle_window_event(
        &mut self,
        ctx: &mut super::super::widget::EventContext<'_>,
        event: &super::super::widget::UiEvent,
    ) {
        use super::super::widget::{PointerEventKind, UiEventKind, UiEventPhase};
        // 统一接入全局 MotionTheme：按当前预设（利落/弹簧/减弱）推进阻尼弹簧，静止后 0% 空转。
        if let UiEventKind::Frame { delta_seconds } = event.kind {
            if !self.model.open {
                return;
            }
            self.motion_theme = ctx.motion_theme();
            let dragging = matches!(self.gesture, GestureState::Dragging { .. });
            let resizing = self.gesture.is_resizing();
            if self.surface_motion.step(
                self.model.maximized,
                dragging,
                resizing,
                self.chrome_interaction.surface_hovered,
                self.style.surface.shadow.is_light_theme,
                delta_seconds,
                self.motion_theme,
            ) {
                ctx.request_paint();
            }
            return;
        }
        // 被动同步指针相对窗口中心的坐标，驱动 Surface 顶部微光随动，
        // 不拦截、不影响子控件的事件所有权。
        if self.model.open {
            if let UiEventKind::Pointer(pointer) = &event.kind {
                let in_bounds = rect_contains(self.geometry.bounds, pointer.position);
                match pointer.kind {
                    PointerEventKind::Enter | PointerEventKind::Move => {
                        let center = (self.geometry.bounds.min + self.geometry.bounds.max) * 0.5;
                        let next_local = pointer.position - center;
                        let next_hovered = in_bounds || self.gesture.is_active();
                        let hover_changed = self.chrome_interaction.surface_hovered != next_hovered;
                        if hover_changed
                            || (self.chrome_interaction.surface_pointer_local - next_local)
                                .length_squared()
                                > 0.25
                        {
                            self.chrome_interaction.surface_hovered = next_hovered;
                            self.chrome_interaction.surface_pointer_local = next_local;
                            if hover_changed {
                                self.surface_motion.wake();
                                ctx.request_paint();
                            }
                        }
                    }
                    PointerEventKind::Leave
                        if ctx.phase() == UiEventPhase::Target && ctx.target() == self.id =>
                    {
                        if !self.gesture.is_active() && self.chrome_interaction.surface_hovered {
                            self.chrome_interaction.surface_hovered = false;
                            self.surface_motion.wake();
                            ctx.request_paint();
                        }
                    }
                    PointerEventKind::Down | PointerEventKind::Up | PointerEventKind::Cancel => {
                        self.surface_motion.wake();
                    }
                    _ => {}
                }
            }
        }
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
                    self.gesture = GestureState::Idle;
                    self.pointer_down = false;
                    self.chrome_interaction.clear_all();
                    self.model.dirty = true;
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
            let event = self.update_interaction(interaction);
            let update = self.update_from_window_event(event);
            ctx.apply_widget_update(update);
        }
    }
}
