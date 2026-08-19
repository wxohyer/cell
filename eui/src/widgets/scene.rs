//! Widget 树场景与事件分发中心。
//!
//! 场景保存根节点、字体/图片资源和焦点状态；每帧先更新交互，再按需布局、
//! 生成网格，并把各类控件事件汇总到 `UiFrame`。

use std::{
    cell::RefCell,
    collections::HashSet,
    rc::Rc,
    time::{Duration, Instant},
};

use input::UiModifiers;
use math::{Rect, UiMesh, Vec2};

use super::action::UiAction;
use super::button::ButtonEvent;
use super::checkbox::CheckboxEvent;
use super::collapse::CollapseEvent;
use super::color_picker::ColorPickerEvent;
use super::compat_events::append_compat_widget_events;
use super::context_menu::ContextMenuEvent;
use super::cursor::CursorIcon;
use super::date_picker::DatePickerEvent;
use super::dropdown::DropdownEvent;
use super::focus::{FocusManager, FocusOrigin};
use super::input_number::InputNumberEvent;
use super::inspector::InspectorResponse;
use super::list::ListViewEvent;
use super::menu::MenuEvent;
use super::message::MessageEvent;
use super::modal::ModalEvent;
use super::overlay::{OverlayEntry, OverlayManager};
use super::popconfirm::PopconfirmEvent;
use super::popover::PopoverEvent;
use super::radio_button::RadioButtonEvent;
use super::segmented::SegmentedEvent;
use super::select::SelectEvent;
use super::slider::SliderResponse;
use super::switch::SwitchEvent;
use super::tab::TabEvent;
use super::text_input::TextInputEvent;
use super::time_picker::TimePickerEvent;
use super::tree::TreeViewEvent;
use super::widget::event_context::EventOutput;
use super::widget::{
    EventContext, PointerCaptureRequest, PointerEvent, PointerEventKind, PointerState,
    TextEditState, UiCommand, UiCommandEvent, UiEvent, UiEventKind, UiEventPhase, UiFocusEvent,
    UiFocusEventKind, UiImeEvent, UiKey, UiKeyEvent, UiTextEvent, UiWheelEvent, Widget,
    WidgetEventMode, WidgetId, WidgetInteraction, WidgetInvalidation, WidgetRole, WidgetUpdate,
};
use super::window::WindowEvent;
use crate::export::UiMeshSnapshot;
use crate::font::{FontAtlas, SharedFontAtlas};
use crate::image::{SharedImageAtlas, UiTextureAtlas};
use crate::layout::Panel;
use crate::motion::MotionTheme;
use crate::renderer::Renderer;
use crate::style::Theme;

/// UI 场景：保存根节点和共享字体图集，负责驱动布局与绘制
pub struct UiScene {
    root: Panel,
    font: SharedFontAtlas,
    images: SharedImageAtlas,
    focus: FocusManager,
    overlays: OverlayManager,
    cached_mesh: UiMesh,
    dirty: bool,
    last_size: Option<Vec2>,
    last_pointer_position: Option<Vec2>,
    pointer_capture: Option<Vec<WidgetId>>,
    pointer_hover_path: Vec<WidgetId>,
    theme: Theme,
}

/// 输入状态：由外部系统在每一帧构造，包含指针与键盘信息
#[derive(Clone, Debug, Default)]
pub struct UiInput {
    pub pointer: Option<PointerState>,
    pub pointer_pressed: bool,
    pub activate: bool,
    pub text_edit: Option<TextEditState>,
    /// Logical-pixel scroll delta. Positive values move content right/down.
    pub scroll_delta: Vec2,
    /// Normalized frame time used to advance visual interaction transitions.
    pub delta_seconds: f32,
    /// Modifier snapshot attached to semantic key events.
    pub modifiers: UiModifiers,
}

/// 输出结果：封装渲染所需的 Mesh 以及各类控件事件
#[derive(Clone, Debug, Default)]
pub struct UiFrame {
    pub mesh: UiMesh,
    /// Whether `mesh` was rebuilt instead of cloned from the scene cache.
    pub mesh_changed: bool,
    /// True while at least one widget needs another frame to finish a transition.
    pub animations_active: bool,
    /// CPU timings for the main retained-UI phases in this update.
    pub timings: UiFrameTimings,
    /// Widget-independent application output. Legacy typed arrays below remain
    /// available during migration and are the compatibility source for this stream.
    pub actions: Vec<UiAction>,
    pub button_events: Vec<(WidgetId, ButtonEvent)>,
    pub slider_events: Vec<(WidgetId, SliderResponse)>,
    pub checkbox_events: Vec<(WidgetId, CheckboxEvent)>,
    pub radio_button_events: Vec<(WidgetId, RadioButtonEvent)>,
    pub segmented_events: Vec<(WidgetId, SegmentedEvent)>,
    pub switch_events: Vec<(WidgetId, SwitchEvent)>,
    pub input_number_events: Vec<(WidgetId, InputNumberEvent)>,
    pub select_events: Vec<(WidgetId, SelectEvent)>,
    pub popover_events: Vec<(WidgetId, PopoverEvent)>,
    pub popconfirm_events: Vec<(WidgetId, PopconfirmEvent)>,
    pub message_events: Vec<(WidgetId, MessageEvent)>,
    pub color_picker_events: Vec<(WidgetId, ColorPickerEvent)>,
    pub collapse_events: Vec<(WidgetId, CollapseEvent)>,
    pub text_input_events: Vec<(WidgetId, TextInputEvent)>,
    pub time_picker_events: Vec<(WidgetId, TimePickerEvent)>,
    pub date_picker_events: Vec<(WidgetId, DatePickerEvent)>,
    pub context_menu_events: Vec<(WidgetId, ContextMenuEvent)>,
    pub dropdown_events: Vec<(WidgetId, DropdownEvent)>,
    /// 指针命中的最高浮层路径。路径之外的控件不会收到本帧指针，避免事件穿透。
    blocking_overlay_path: Vec<WidgetId>,
    pub window_events: Vec<(WidgetId, WindowEvent)>,
    pub modal_events: Vec<(WidgetId, ModalEvent)>,
    pub list_events: Vec<(WidgetId, ListViewEvent)>,
    pub menu_events: Vec<(WidgetId, MenuEvent)>,
    pub tree_events: Vec<(WidgetId, TreeViewEvent)>,
    pub inspector_events: Vec<(WidgetId, InspectorResponse)>,
    pub tab_events: Vec<(WidgetId, TabEvent)>,
    pub ui_events: Vec<UiEventRecord>,
    pub cursor_icon: Option<CursorIcon>,
    pub ime_position: Option<Vec2>,
    /// Text produced by the focused editor for the platform clipboard.
    pub clipboard_text: Option<String>,
    motion_delta_seconds: f32,
    motion_theme: MotionTheme,
    focused_widget: Option<WidgetId>,
    focus_visible: bool,
    legacy_pointer_updates: HashSet<WidgetId>,
    post_interaction_layout: bool,
    event_focus_request: Option<WidgetId>,
    pointer_capture_request: Option<PointerCaptureRequest>,
    event_paint_requested: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct UiFrameTimings {
    pub layout: Duration,
    pub interaction: Duration,
    pub mesh: Duration,
}

/// 记录一次事件在某个控件上的分发情况。
#[derive(Clone, Debug)]
pub struct UiEventRecord {
    pub widget: WidgetId,
    pub phase: UiEventPhase,
    pub event: UiEvent,
    pub propagation_stopped: bool,
}

impl UiScene {
    /// 使用默认字体创建场景
    pub fn new(root: Panel) -> Self {
        Self::with_shared_resources(
            root,
            FontAtlas::default_shared(),
            UiTextureAtlas::default_shared(),
        )
    }

    /// 传入独立字体实例创建场景
    pub fn with_font(root: Panel, font: FontAtlas) -> Self {
        Self::with_shared_resources(
            root,
            Rc::new(RefCell::new(font)),
            UiTextureAtlas::default_shared(),
        )
    }

    /// 传入共享字体（常用于多场景共用）
    pub fn with_shared_font(root: Panel, font: SharedFontAtlas) -> Self {
        Self::with_shared_resources(root, font, UiTextureAtlas::default_shared())
    }

    /// 同时传入字体与图片图集，实现资源共用。
    pub fn with_shared_resources(
        root: Panel,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
    ) -> Self {
        let theme = Theme::default();
        let mut scene = Self {
            root,
            font,
            images,
            focus: FocusManager::default(),
            overlays: OverlayManager::default(),
            cached_mesh: UiMesh::default(),
            dirty: true,
            last_size: None,
            last_pointer_position: None,
            pointer_capture: None,
            pointer_hover_path: Vec::new(),
            theme,
        };
        apply_theme_to_tree(&mut scene.root, &theme);
        scene
    }

    pub fn root(&self) -> &Panel {
        &self.root
    }

    pub fn root_mut(&mut self) -> &mut Panel {
        &mut self.root
    }

    /// Queues one forward keyboard-focus step for the next scene update.
    pub fn request_focus_next(&mut self) {
        self.focus.request_next();
    }

    /// Queues one reverse keyboard-focus step for the next scene update.
    pub fn request_focus_previous(&mut self) {
        self.focus.request_previous();
    }

    /// Requests focus for one stable widget on the next scene update.
    /// Invalid or non-focusable targets are ignored.
    pub fn request_focus(&mut self, widget: WidgetId) {
        self.focus.request(widget);
    }

    pub fn focused_widget(&self) -> Option<WidgetId> {
        self.focus.current()
    }

    pub fn is_focus_visible(&self) -> bool {
        self.focus.is_visible()
    }

    /// Returns the authoritative back-to-front overlay stack for the last frame.
    pub fn overlay_manager(&self) -> &OverlayManager {
        &self.overlays
    }

    pub fn font_atlas(&self) -> SharedFontAtlas {
        self.font.clone()
    }

    /// 更新字体的设备像素倍率，并使场景缓存失效。
    pub fn set_scale_factor(&mut self, scale_factor: f32) -> bool {
        if !self.font.borrow_mut().set_scale_factor(scale_factor) {
            return false;
        }
        self.dirty = true;
        true
    }

    /// 返回共享的图片图集。
    pub fn image_atlas(&self) -> SharedImageAtlas {
        self.images.clone()
    }

    pub fn motion_theme(&self) -> MotionTheme {
        self.theme.motion
    }

    pub fn set_motion_theme(&mut self, motion_theme: MotionTheme) {
        self.theme.motion = motion_theme;
        self.dirty = true;
    }

    pub fn theme(&self) -> Theme {
        self.theme
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
        apply_theme_to_tree(&mut self.root, &theme);
        self.dirty = true;
    }

    /// Reads one widget without allowing a reference to escape the retained tree.
    ///
    /// Callback-scoped access keeps structural mutation under `UiScene` control
    /// and avoids the raw-pointer traversal used by the previous `widget` API.
    pub fn with_widget<R>(
        &self,
        id: WidgetId,
        visitor: impl FnOnce(&dyn Widget) -> R,
    ) -> Option<R> {
        visit_widget(self.root(), id, visitor)
    }

    /// Mutates one widget through a callback-scoped borrow.
    pub fn with_widget_mut<R>(
        &mut self,
        id: WidgetId,
        visitor: impl FnOnce(&mut dyn Widget) -> R,
    ) -> Option<R> {
        visit_widget_mut(&mut self.root, id, visitor)
    }

    // Unit tests are being migrated to callback-scoped access. Keep this
    // test-only reference helper out of the production API and binary.
    #[cfg(test)]
    pub(crate) fn widget(&self, id: WidgetId) -> Option<&dyn Widget> {
        find_widget_for_test(self.root(), id)
    }

    #[cfg(test)]
    pub(crate) fn widget_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        find_widget_mut_for_test(&mut self.root, id)
    }

    /// 运行一次布局，并返回最终合成好的 Mesh
    pub fn render(&mut self, size: Vec2) -> UiMesh {
        // 先布局根节点，再根据脏标记决定是否重新遍历整棵树生成 Mesh。
        let size_changed = self
            .last_size
            .map(|previous| previous.x != size.x || previous.y != size.y)
            .unwrap_or(true);
        let needs_layout = size_changed || tree_invalidation(&self.root).needs_layout();
        if size_changed {
            self.dirty = true;
            self.last_size = Some(size);
        }
        if needs_layout {
            self.root.arrange(Rect::from_min_max(Vec2::ZERO, size));
            prepare_overlays(&mut self.root, Rect::from_min_max(Vec2::ZERO, size));
            self.dirty = true;
        }
        self.overlays = collect_overlay_manager(&self.root);
        self.render_after_layout()
    }

    /// Captures the current UI as one mesh per painted widget while retaining
    /// the widget parent/child relationships for diagnostics and DCC export.
    pub fn mesh_snapshot(&mut self, size: Vec2) -> UiMeshSnapshot {
        let size_changed = self
            .last_size
            .map(|previous| previous.x != size.x || previous.y != size.y)
            .unwrap_or(true);
        if size_changed || tree_invalidation(&self.root).needs_layout() {
            self.root.arrange(Rect::from_min_max(Vec2::ZERO, size));
            prepare_overlays(&mut self.root, Rect::from_min_max(Vec2::ZERO, size));
            self.last_size = Some(size);
        }
        self.overlays = collect_overlay_manager(&self.root);

        let mut font = self.font.borrow_mut();
        let images = self.images.borrow();
        let mut renderer = Renderer::new_with_widget_capture(&mut font, Some(&*images));
        renderer.set_portal_owners(portal_owners(&self.overlays));
        renderer.push_clip(Rect::from_min_max(Vec2::ZERO, size));
        renderer.render_widget(&self.root);
        renderer.pop_clip();

        for entry in self.overlays.entries() {
            visit_widget(&self.root, entry.owner, |widget| {
                renderer.render_widget_part(widget, |renderer| {
                    render_overlay_entry(&self.root, entry, renderer)
                });
            });
        }

        let (mesh, spans) = renderer.into_mesh_and_widget_spans();
        UiMeshSnapshot::from_capture(
            size,
            mesh,
            spans,
            font.texture_dimensions(),
            font.texture_data().to_vec(),
            images.texture_dimensions(),
            images.texture_data().to_vec(),
        )
    }

    /// 根据输入状态驱动控件交互并输出渲染结果
    pub fn update(&mut self, size: Vec2, input: UiInput) -> UiFrame {
        let layout_started = Instant::now();
        // 每帧先同步窗口尺寸和布局，保证命中测试使用的是最新矩形。
        let size_changed = self
            .last_size
            .map(|previous| previous.x != size.x || previous.y != size.y)
            .unwrap_or(true);
        let needs_layout = size_changed || tree_invalidation(&self.root).needs_layout();
        if size_changed {
            self.dirty = true;
            self.last_size = Some(size);
        }
        if needs_layout {
            self.root.arrange(Rect::from_min_max(Vec2::ZERO, size));
            prepare_overlays(&mut self.root, Rect::from_min_max(Vec2::ZERO, size));
            self.dirty = true;
        }
        self.overlays = collect_overlay_manager(&self.root);
        let mut layout_elapsed = layout_started.elapsed();
        let interaction_started = Instant::now();

        let mut announced_focus = self.focus.current();
        let visible_modals = self.overlays.focus_scopes().collect::<Vec<_>>();
        if self.focus.sync_modal_scopes(&visible_modals) {
            self.dirty = true;
        }
        if self.focus.validate(&self.root) {
            self.dirty = true;
        }

        let blocking_overlay_path = input
            .pointer
            .and_then(|pointer| {
                blocking_overlay_path_from_manager(self.root(), &self.overlays, pointer.position)
            })
            .unwrap_or_default();

        if input.pointer_pressed {
            if !blocking_overlay_path.is_empty() {
                let candidate = blocking_overlay_path
                    .iter()
                    .rev()
                    .copied()
                    .find(|id| widget_accepts_pointer_focus(self.root(), *id));
                if self.focus.accepts_path(&blocking_overlay_path)
                    && (candidate.is_some() || self.focus.active_scope().is_none())
                    && self.focus.set_pointer_focus(candidate)
                {
                    self.dirty = true;
                }
            } else {
                let hit_path = input
                    .pointer
                    .and_then(|pointer| hit_test_path(self.root(), pointer.position))
                    .unwrap_or_default();
                let candidate = hit_path
                    .iter()
                    .rev()
                    .copied()
                    .find(|id| widget_accepts_pointer_focus(self.root(), *id));
                if self.focus.accepts_path(&hit_path)
                    && (candidate.is_some() || self.focus.active_scope().is_none())
                    && self.focus.set_pointer_focus(candidate)
                {
                    self.dirty = true;
                }
            }
        }

        let pending_focus_traversal = self.focus.take_traversal();
        if pending_focus_traversal != 0 {
            let direction = pending_focus_traversal.signum();
            for _ in 0..pending_focus_traversal.unsigned_abs() {
                let next = navigate_focus(
                    self.root(),
                    self.focus.current(),
                    direction,
                    self.focus.active_scope(),
                );
                self.focus.set_keyboard_focus(next);
            }
            self.dirty = true;
        }

        if let Some(requested) = self.focus.take_request()
            && self.with_widget(requested, |widget| {
                widget.widget_state().accepts_programmatic_focus()
            }) == Some(true)
            && widget_path(self.root(), requested)
                .is_some_and(|path| self.focus.accepts_path(&path))
        {
            self.dirty |= self.focus.set_programmatic_focus(Some(requested));
        }

        let mut frame = UiFrame {
            blocking_overlay_path,
            motion_delta_seconds: input.delta_seconds,
            motion_theme: self.theme.motion,
            focused_widget: self.focus.current(),
            focus_visible: self.focus.is_visible(),
            ..UiFrame::default()
        };
        let current_focus = self.focus.current();
        let focus_origin = self.focus.origin();
        dispatch_focus_transition(
            self.root_mut(),
            announced_focus,
            current_focus,
            focus_origin,
            &mut frame,
        );
        announced_focus = current_focus;

        if let Some(pointer) = input.pointer {
            let hover_path = if frame.blocking_overlay_path.is_empty() {
                pointer_event_path(self.root(), pointer.position)
            } else {
                frame.blocking_overlay_path.clone()
            };
            let previous_hover_path = std::mem::take(&mut self.pointer_hover_path);
            dispatch_pointer_boundary_events(
                self.root_mut(),
                &previous_hover_path,
                &hover_path,
                pointer,
                &mut frame,
            );
            self.pointer_hover_path = hover_path.clone();

            if input.pointer_pressed {
                // 按下时记录命中路径；抬起和移动优先复用该路径，实现指针捕获。
                let path = hover_path.clone();
                dispatch_pointer_event_on_path(
                    self.root_mut(),
                    pointer,
                    PointerEventKind::Down,
                    &path,
                    &mut frame,
                );
                self.pointer_capture = match frame.pointer_capture_request.take() {
                    Some(request) => pointer_capture_path(&path, request),
                    // Legacy widgets cannot request capture through EventContext yet.
                    None if path_has_legacy_widget(self.root(), &path) => Some(path),
                    None => None,
                };
            }
            if pointer.released {
                let path = self
                    .pointer_capture
                    .take()
                    .unwrap_or_else(|| hover_path.clone());
                dispatch_pointer_event_on_path(
                    self.root_mut(),
                    pointer,
                    PointerEventKind::Up,
                    &path,
                    &mut frame,
                );
                // Pointer capture never survives the matching pointer-up.
                frame.pointer_capture_request = None;
                self.pointer_capture = None;
            }

            let moved = self
                .last_pointer_position
                .map(|last| last.x != pointer.position.x || last.y != pointer.position.y)
                .unwrap_or(true);
            if moved {
                let path = self
                    .pointer_capture
                    .clone()
                    .unwrap_or_else(|| hover_path.clone());
                dispatch_pointer_event_on_path(
                    self.root_mut(),
                    pointer,
                    PointerEventKind::Move,
                    &path,
                    &mut frame,
                );
                if let Some(request) = frame.pointer_capture_request.take() {
                    self.pointer_capture = pointer_capture_path(&path, request);
                }
            }
            self.last_pointer_position = Some(pointer.position);
        } else {
            if !input.pointer_pressed
                && let Some(path) = self.pointer_capture.take()
            {
                let position = self.last_pointer_position.unwrap_or(Vec2::ZERO);
                dispatch_pointer_event_on_path(
                    self.root_mut(),
                    PointerState {
                        position,
                        pressed: false,
                        released: false,
                    },
                    PointerEventKind::Cancel,
                    &path,
                    &mut frame,
                );
                frame.pointer_capture_request = None;
            }
            let previous_hover_path = std::mem::take(&mut self.pointer_hover_path);
            if !previous_hover_path.is_empty() {
                let pointer = PointerState {
                    position: self.last_pointer_position.unwrap_or(Vec2::ZERO),
                    pressed: false,
                    released: false,
                };
                dispatch_pointer_boundary_events(
                    self.root_mut(),
                    &previous_hover_path,
                    &[],
                    pointer,
                    &mut frame,
                );
            }
            self.last_pointer_position = None;
        }

        if input.scroll_delta.length_squared() > f32::EPSILON {
            let position = input
                .pointer
                .map(|pointer| pointer.position)
                .or(self.last_pointer_position);
            if let Some(position) = position {
                let path = if frame.blocking_overlay_path.is_empty() {
                    pointer_event_path(self.root(), position)
                } else {
                    frame.blocking_overlay_path.clone()
                };
                let target = *path.last().expect("wheel path always contains the root");
                let event = UiEvent {
                    kind: UiEventKind::Wheel(UiWheelEvent {
                        position,
                        delta: input.scroll_delta,
                    }),
                    target,
                };
                let stopped = dispatch_event_along_path(self.root_mut(), &path, &event, &mut frame);
                if !stopped {
                    scroll_along_path(self.root_mut(), &path, input.scroll_delta);
                }
            }
        }

        self.dirty |= commit_event_focus_request(
            &mut self.root,
            &mut self.focus,
            &mut announced_focus,
            &mut frame,
        );

        let focused_id = self.focus.current();
        dispatch_semantic_input_events(
            self.root_mut(),
            focused_id,
            input.activate,
            input.text_edit.as_ref(),
            input.modifiers,
            &mut frame,
        );

        self.dirty |= commit_event_focus_request(
            &mut self.root,
            &mut self.focus,
            &mut announced_focus,
            &mut frame,
        );

        advance_widget_frames(self.root_mut(), &mut frame);
        frame.animations_active = tree_needs_frame(self.root());
        self.dirty |= commit_event_focus_request(
            &mut self.root,
            &mut self.focus,
            &mut announced_focus,
            &mut frame,
        );

        // 交互或动画可能改变首选尺寸。必须在清除失效标记之前提交这次布局，
        // 否则会出现视觉状态已结束、子树仍停留在上一帧矩形的情况。
        let post_interaction_layout_started = Instant::now();
        if frame.post_interaction_layout {
            self.root.arrange(Rect::from_min_max(Vec2::ZERO, size));
            prepare_overlays(&mut self.root, Rect::from_min_max(Vec2::ZERO, size));
            self.dirty = true;
        }
        if frame.event_paint_requested {
            self.dirty = true;
        }
        layout_elapsed += post_interaction_layout_started.elapsed();
        self.overlays = collect_overlay_manager(&self.root);
        let visible_modals_after_interaction = self.overlays.focus_scopes().collect::<Vec<_>>();
        if self
            .focus
            .sync_modal_scopes(&visible_modals_after_interaction)
        {
            self.dirty = true;
        }
        frame.mesh_changed = self.dirty || tree_invalidation(&self.root).needs_paint();
        frame.timings.layout = layout_elapsed;
        frame.timings.interaction = interaction_started.elapsed();
        let mesh_started = Instant::now();
        frame.mesh = self.render_after_layout();
        frame.timings.mesh = mesh_started.elapsed();
        frame.ime_position = self.focused_text_input_caret_position();
        frame
    }

    fn render_after_layout(&mut self) -> UiMesh {
        let mut font = self.font.borrow_mut();
        if tree_invalidation(&self.root).needs_paint() {
            self.dirty = true;
        }
        if !self.dirty {
            return self.cached_mesh.clone();
        }

        let images = self.images.borrow();
        let mut renderer = Renderer::new(&mut font, Some(&*images));
        renderer.set_portal_owners(portal_owners(&self.overlays));
        let viewport_clipped = self.last_size.is_some();
        if let Some(size) = self.last_size {
            renderer.push_clip(Rect::from_min_max(Vec2::ZERO, size));
        }
        renderer.render_widget(&self.root);
        if viewport_clipped {
            renderer.pop_clip();
        }
        for entry in self.overlays.entries() {
            render_overlay_entry(&self.root, entry, &mut renderer);
        }

        let mesh = renderer.into_mesh();
        self.root.mark_clean();
        self.cached_mesh = mesh.clone();
        self.dirty = false;
        mesh
    }

    fn focused_text_input_caret_position(&self) -> Option<Vec2> {
        let focused = self.focus.current()?;
        self.with_widget(focused, |widget| widget.ime_cursor_rect())?
            .map(|rect| Vec2::new(rect.min.x, rect.max.y))
    }
}

/// Supplies the authoritative scene viewport to every active overlay owner.
fn prepare_overlays(widget: &mut dyn Widget, viewport: Rect) {
    widget.prepare_overlay(viewport);
    widget.visit_children_mut(&mut |child| prepare_overlays(child, viewport));
}

fn collect_overlay_manager(root: &dyn Widget) -> OverlayManager {
    fn collect(widget: &dyn Widget, context: &[u32], overlays: &mut OverlayManager) {
        let mut child_context = context.to_vec();

        if let Some(descriptor) = widget.overlay_descriptor() {
            let path = overlays.register_descriptor(widget.id(), descriptor, context);
            if descriptor.creates_stacking_context {
                child_context = path;
            }
        }

        widget.visit_children(&mut |child| collect(child, &child_context, overlays));
    }

    let mut overlays = OverlayManager::default();
    collect(root, &[], &mut overlays);
    overlays.finish();
    overlays
}

fn render_overlay_entry(root: &dyn Widget, entry: &OverlayEntry, renderer: &mut Renderer<'_>) {
    visit_widget(root, entry.owner, |widget| {
        if entry.portal {
            renderer.render_portal_widget(widget);
        } else {
            widget.render_overlay(renderer);
        }
    });
}

fn portal_owners(overlays: &OverlayManager) -> impl Iterator<Item = WidgetId> + '_ {
    overlays
        .entries()
        .iter()
        .filter(|entry| entry.portal)
        .map(|entry| entry.owner)
}

fn blocking_overlay_path_from_manager(
    root: &dyn Widget,
    overlays: &OverlayManager,
    position: Vec2,
) -> Option<Vec<WidgetId>> {
    let owner = overlays.topmost_blocking(position)?.owner;
    let hit_path = pointer_event_path(root, position);
    if hit_path.contains(&owner) {
        Some(hit_path)
    } else {
        widget_path(root, owner)
    }
}

fn widget_path(widget: &dyn Widget, target: WidgetId) -> Option<Vec<WidgetId>> {
    if widget.id() == target {
        return Some(vec![target]);
    }
    let mut found = None;
    widget.visit_children(&mut |child| {
        if found.is_none()
            && let Some(mut path) = widget_path(child, target)
        {
            path.insert(0, widget.id());
            found = Some(path);
        }
    });
    found
}

fn tree_invalidation(widget: &dyn Widget) -> WidgetInvalidation {
    let mut invalidation = widget.invalidation();
    widget.visit_children(&mut |child| {
        invalidation = invalidation.max(tree_invalidation(child));
    });
    invalidation
}

fn tree_needs_frame(widget: &dyn Widget) -> bool {
    if widget.needs_frame() {
        return true;
    }
    let mut needs_frame = false;
    widget.visit_children(&mut |child| {
        needs_frame |= tree_needs_frame(child);
    });
    needs_frame
}

fn apply_theme_to_tree(widget: &mut dyn Widget, theme: &Theme) {
    widget.apply_theme(theme);
    widget.visit_children_mut(&mut |child| apply_theme_to_tree(child, theme));
}

#[cfg(test)]
fn append_overlay_layer(base: &mut UiMesh, layer: UiMesh, _bounds: &[Rect]) {
    if layer.is_empty() {
        return;
    }
    let mut compositor = math::UiMeshBuilder::new();
    compositor.append_mesh(base);
    compositor.append_mesh(&layer);
    *base = compositor.finish();
}

#[cfg(test)]
fn blocking_overlay_path(widget: &dyn Widget, position: Vec2) -> Option<Vec<WidgetId>> {
    let overlays = collect_overlay_manager(widget);
    blocking_overlay_path_from_manager(widget, &overlays, position)
}

/// Advances animation/timer state independently from routed input delivery.
fn advance_widget_frames(widget: &mut dyn Widget, frame: &mut UiFrame) {
    let widget_id = widget.id();
    let role = widget.role();
    let output = widget.update_frame(frame.motion_delta_seconds, frame.motion_theme);

    merge_widget_update(frame, output, role, widget_id);

    widget.visit_children_mut(&mut |child| advance_widget_frames(child, frame));
}

fn visit_widget<R>(
    widget: &dyn Widget,
    id: WidgetId,
    visitor: impl FnOnce(&dyn Widget) -> R,
) -> Option<R> {
    let mut visitor = Some(visitor);
    let mut result = None;
    visit_widget_inner(widget, id, &mut visitor, &mut result);
    result
}

fn visit_widget_inner<R, F>(
    widget: &dyn Widget,
    id: WidgetId,
    visitor: &mut Option<F>,
    result: &mut Option<R>,
) where
    F: FnOnce(&dyn Widget) -> R,
{
    if widget.id() == id {
        if let Some(visitor) = visitor.take() {
            *result = Some(visitor(widget));
        }
        return;
    }
    widget.visit_all_children(&mut |child| {
        if result.is_none() {
            visit_widget_inner(child, id, visitor, result);
        }
    });
}

fn visit_widget_mut<R>(
    widget: &mut dyn Widget,
    id: WidgetId,
    visitor: impl FnOnce(&mut dyn Widget) -> R,
) -> Option<R> {
    let mut visitor = Some(visitor);
    let mut result = None;
    visit_widget_mut_inner(widget, id, &mut visitor, &mut result);
    result
}

fn visit_widget_mut_inner<R, F>(
    widget: &mut dyn Widget,
    id: WidgetId,
    visitor: &mut Option<F>,
    result: &mut Option<R>,
) where
    F: FnOnce(&mut dyn Widget) -> R,
{
    if widget.id() == id {
        if let Some(visitor) = visitor.take() {
            *result = Some(visitor(widget));
        }
        return;
    }
    widget.visit_all_children_mut(&mut |child| {
        if result.is_none() {
            visit_widget_mut_inner(child, id, visitor, result);
        }
    });
}

#[cfg(test)]
fn find_widget_for_test(widget: &dyn Widget, id: WidgetId) -> Option<&dyn Widget> {
    if widget.id() == id {
        return Some(widget);
    }
    let mut found = None;
    widget.visit_all_children(&mut |child| {
        if found.is_none() {
            found = find_widget_for_test(child, id).map(|widget| widget as *const dyn Widget);
        }
    });
    found.map(|widget| {
        // SAFETY: test-only compatibility helper; the visitor is synchronous and
        // no mutation occurs before the borrowed reference is used by the test.
        unsafe { &*widget }
    })
}

#[cfg(test)]
fn find_widget(widget: &dyn Widget, id: WidgetId) -> Option<&dyn Widget> {
    find_widget_for_test(widget, id)
}

#[cfg(test)]
fn find_widget_mut_for_test(widget: &mut dyn Widget, id: WidgetId) -> Option<&mut dyn Widget> {
    if widget.id() == id {
        return Some(widget);
    }
    let mut found = None;
    widget.visit_all_children_mut(&mut |child| {
        if found.is_none() {
            found =
                find_widget_mut_for_test(child, id).map(|widget| widget as *mut dyn Widget);
        }
    });
    found.map(|widget| {
        // SAFETY: test-only compatibility helper; the mutable visitor owns the
        // unique tree borrow and the search stops after the first stable ID.
        unsafe { &mut *widget }
    })
}

fn widget_is_focusable(widget: &dyn Widget, id: WidgetId) -> bool {
    if widget.id() == id {
        return widget.widget_state().accepts_programmatic_focus();
    }
    let mut focusable = false;
    widget.visit_children(&mut |child| {
        if !focusable {
            focusable = widget_is_focusable(child, id);
        }
    });
    focusable
}

fn widget_accepts_pointer_focus(widget: &dyn Widget, id: WidgetId) -> bool {
    if widget.id() == id {
        return widget.widget_state().accepts_pointer_focus();
    }
    let mut focusable = false;
    widget.visit_children(&mut |child| {
        if !focusable {
            focusable = widget_accepts_pointer_focus(child, id);
        }
    });
    focusable
}

fn commit_event_focus_request(
    root: &mut dyn Widget,
    focus: &mut FocusManager,
    announced_focus: &mut Option<WidgetId>,
    frame: &mut UiFrame,
) -> bool {
    let changed = frame.event_focus_request.take().is_some_and(|requested| {
        let accepted = widget_path(root, requested).is_some_and(|path| focus.accepts_path(&path));
        accepted
            && widget_is_focusable(root, requested)
            && focus.set_programmatic_focus(Some(requested))
    });
    let current_focus = focus.current();
    dispatch_focus_transition(root, *announced_focus, current_focus, focus.origin(), frame);
    *announced_focus = current_focus;
    frame.focused_widget = current_focus;
    frame.focus_visible = focus.is_visible();
    changed
}

fn navigate_focus(
    root: &dyn Widget,
    current: Option<WidgetId>,
    direction: i8,
    scope: Option<WidgetId>,
) -> Option<WidgetId> {
    let mut focusable = Vec::new();
    let mut document_order = 0usize;
    if let Some(scope) = scope {
        visit_widget(root, scope, |navigation_root| {
            collect_focusable_widgets(navigation_root, &mut document_order, &mut focusable)
        });
    } else {
        collect_focusable_widgets(root, &mut document_order, &mut focusable);
    }
    focusable.sort_by_key(|(tab_index, order, _)| {
        let group = usize::from(*tab_index == 0);
        (group, *tab_index, *order)
    });
    let focusable = focusable
        .into_iter()
        .map(|(_, _, id)| id)
        .collect::<Vec<_>>();
    if focusable.is_empty() {
        return None;
    }

    let current_index =
        current.and_then(|id| focusable.iter().position(|candidate| *candidate == id));
    let next_index = match (direction.is_positive(), current_index) {
        (true, Some(index)) => (index + 1) % focusable.len(),
        (false, Some(0)) => focusable.len() - 1,
        (false, Some(index)) => index - 1,
        (true, None) => 0,
        (false, None) => focusable.len() - 1,
    };
    Some(focusable[next_index])
}

fn collect_focusable_widgets(
    widget: &dyn Widget,
    document_order: &mut usize,
    output: &mut Vec<(i32, usize, WidgetId)>,
) {
    let state = widget.widget_state();
    if state.accepts_tab_focus() && state.tab_index >= 0 {
        output.push((state.tab_index, *document_order, state.id));
    }
    *document_order = document_order.saturating_add(1);
    widget.visit_children(&mut |child| {
        collect_focusable_widgets(child, document_order, output)
    });
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

fn pointer_event_path(root: &dyn Widget, position: Vec2) -> Vec<WidgetId> {
    let mut path = hit_test_path(root, position).unwrap_or_else(|| vec![root.id()]);
    if path.is_empty() {
        path.push(root.id());
    }
    path
}

fn dispatch_pointer_event_on_path(
    root: &mut dyn Widget,
    pointer: PointerState,
    kind: PointerEventKind,
    path: &[WidgetId],
    frame: &mut UiFrame,
) {
    let event = UiEvent {
        kind: UiEventKind::Pointer(PointerEvent {
            kind,
            position: pointer.position,
            pressed: pointer.pressed,
        }),
        target: *path.last().expect("pointer path always contains the root"),
    };

    dispatch_event_along_path(root, path, &event, frame);
}

fn dispatch_pointer_boundary_events(
    root: &mut dyn Widget,
    previous: &[WidgetId],
    current: &[WidgetId],
    pointer: PointerState,
    frame: &mut UiFrame,
) {
    let shared = previous
        .iter()
        .zip(current)
        .take_while(|(left, right)| left == right)
        .count();

    for depth in (shared..previous.len()).rev() {
        dispatch_pointer_event_on_path(
            root,
            pointer,
            PointerEventKind::Leave,
            &previous[..=depth],
            frame,
        );
    }
    for depth in shared..current.len() {
        dispatch_pointer_event_on_path(
            root,
            pointer,
            PointerEventKind::Enter,
            &current[..=depth],
            frame,
        );
    }
}

fn scroll_along_path(root: &mut dyn Widget, path: &[WidgetId], delta: Vec2) -> bool {
    for id in path.iter().rev().copied() {
        if visit_widget_mut(root, id, |widget| widget.handle_scroll(delta)) == Some(true) {
            return true;
        }
    }
    false
}

fn dispatch_focus_transition(
    root: &mut dyn Widget,
    previous: Option<WidgetId>,
    current: Option<WidgetId>,
    origin: FocusOrigin,
    frame: &mut UiFrame,
) {
    if previous == current {
        return;
    }
    if let Some(previous) = previous
        && let Some(path) = widget_path(root, previous)
    {
        let event = UiEvent {
            kind: UiEventKind::Focus(UiFocusEvent {
                kind: UiFocusEventKind::Out,
                origin,
            }),
            target: previous,
        };
        dispatch_event_along_path(root, &path, &event, frame);
    }
    if let Some(current) = current
        && let Some(path) = widget_path(root, current)
    {
        let event = UiEvent {
            kind: UiEventKind::Focus(UiFocusEvent {
                kind: UiFocusEventKind::In,
                origin,
            }),
            target: current,
        };
        dispatch_event_along_path(root, &path, &event, frame);
    }
}

fn dispatch_semantic_input_events(
    root: &mut dyn Widget,
    focused: Option<WidgetId>,
    activate: bool,
    text_edit: Option<&TextEditState>,
    modifiers: UiModifiers,
    frame: &mut UiFrame,
) {
    let target = focused.unwrap_or_else(|| root.id());
    let path = widget_path(root, target).unwrap_or_else(|| vec![root.id()]);
    for kind in semantic_input_events(activate, text_edit, modifiers) {
        let event = UiEvent { kind, target };
        dispatch_event_along_path(root, &path, &event, frame);
    }
}

fn semantic_input_events(
    activate: bool,
    text_edit: Option<&TextEditState>,
    modifiers: UiModifiers,
) -> Vec<UiEventKind> {
    let mut events = Vec::new();
    let submit = text_edit.is_some_and(|edit| edit.submit);
    if submit {
        events.push(key_event(UiKey::Enter, 1, modifiers));
    } else if activate {
        events.push(key_event(UiKey::Space, 1, modifiers));
    }
    let Some(edit) = text_edit else {
        return events;
    };
    for (key, repeat_count) in [
        (UiKey::Backspace, edit.backspace as u32),
        (UiKey::Delete, edit.delete as u32),
        (UiKey::ArrowLeft, edit.move_left as u32),
        (UiKey::ArrowRight, edit.move_right as u32),
        (UiKey::Home, u32::from(edit.move_to_start)),
        (UiKey::End, u32::from(edit.move_to_end)),
    ] {
        if repeat_count != 0 {
            events.push(key_event(key, repeat_count, modifiers));
        }
    }
    for (requested, command, text) in [
        (edit.select_all, UiCommand::SelectAll, None),
        (edit.copy, UiCommand::Copy, None),
        (edit.cut, UiCommand::Cut, None),
        (edit.paste.is_some(), UiCommand::Paste, edit.paste.clone()),
    ] {
        if requested {
            events.push(UiEventKind::Command(UiCommandEvent { command, text }));
        }
    }
    if let Some(text) = &edit.insert {
        events.push(UiEventKind::Text(UiTextEvent { text: text.clone() }));
    }
    if let Some(preedit) = &edit.preedit {
        events.push(UiEventKind::Ime(UiImeEvent {
            preedit: preedit.clone(),
            cursor: edit.preedit_cursor,
        }));
    }
    events
}

fn key_event(key: UiKey, repeat_count: u32, modifiers: UiModifiers) -> UiEventKind {
    UiEventKind::Key(UiKeyEvent {
        key,
        repeat_count,
        modifiers,
    })
}

fn dispatch_event_along_path(
    root: &mut dyn Widget,
    path: &[WidgetId],
    event: &UiEvent,
    frame: &mut UiFrame,
) -> bool {
    if path.is_empty() {
        return false;
    }

    // 事件顺序固定为 Capture -> Target -> Bubble，与 Web UI 的传播模型一致。
    if dispatch_capture_phase(root, path, 0, event, frame) {
        return true;
    }
    if dispatch_target_phase(root, path, 0, event, frame) {
        return true;
    }
    dispatch_bubble_phase(root, path, 0, event, frame)
}

fn dispatch_capture_phase(
    widget: &mut dyn Widget,
    path: &[WidgetId],
    depth: usize,
    event: &UiEvent,
    frame: &mut UiFrame,
) -> bool {
    if depth + 1 >= path.len() {
        return false;
    }

    if widget.id() != path[depth] {
        return false;
    }

    let mut ctx = EventContext::new(UiEventPhase::Capture, event.target, widget.id(), path);
    widget.handle_event(&mut ctx, event);
    let (propagation_stopped, output) = ctx.finish();
    merge_event_output(frame, output, widget.role(), widget.id());
    frame.ui_events.push(UiEventRecord {
        widget: widget.id(),
        phase: UiEventPhase::Capture,
        event: event.clone(),
        propagation_stopped,
    });
    if propagation_stopped {
        return true;
    }

    if let Some(stopped) = with_child_mut(widget, path[depth + 1], |child| {
        dispatch_capture_phase(child, path, depth + 1, event, frame)
    }) {
        return stopped;
    }

    false
}

fn dispatch_target_phase(
    widget: &mut dyn Widget,
    path: &[WidgetId],
    depth: usize,
    event: &UiEvent,
    frame: &mut UiFrame,
) -> bool {
    if widget.id() != path[depth] {
        return false;
    }

    if depth + 1 < path.len() {
        if let Some(halted) = with_child_mut(widget, path[depth + 1], |child| {
            dispatch_target_phase(child, path, depth + 1, event, frame)
        }) && halted
        {
            return true;
        }
        return false;
    }

    let mut ctx = EventContext::new(UiEventPhase::Target, event.target, widget.id(), path);
    widget.handle_event(&mut ctx, event);
    let (propagation_stopped, output) = ctx.finish();
    merge_event_output(frame, output, widget.role(), widget.id());
    dispatch_legacy_event(widget, event, frame);
    frame.ui_events.push(UiEventRecord {
        widget: widget.id(),
        phase: UiEventPhase::Target,
        event: event.clone(),
        propagation_stopped,
    });
    propagation_stopped
}

fn dispatch_bubble_phase(
    widget: &mut dyn Widget,
    path: &[WidgetId],
    depth: usize,
    event: &UiEvent,
    frame: &mut UiFrame,
) -> bool {
    if widget.id() != path[depth] {
        return false;
    }

    let mut halted = false;
    if depth + 1 < path.len() {
        halted = with_child_mut(widget, path[depth + 1], |child| {
            dispatch_bubble_phase(child, path, depth + 1, event, frame)
        })
        .unwrap_or(false);
    }

    if halted || depth + 1 == path.len() {
        return halted;
    }

    let mut ctx = EventContext::new(UiEventPhase::Bubble, event.target, widget.id(), path);
    widget.handle_event(&mut ctx, event);
    let (propagation_stopped, output) = ctx.finish();
    merge_event_output(frame, output, widget.role(), widget.id());
    dispatch_legacy_event(widget, event, frame);
    frame.ui_events.push(UiEventRecord {
        widget: widget.id(),
        phase: UiEventPhase::Bubble,
        event: event.clone(),
        propagation_stopped,
    });
    propagation_stopped
}

fn merge_event_output(
    frame: &mut UiFrame,
    output: EventOutput,
    role: WidgetRole,
    widget_id: WidgetId,
) {
    let compatibility = super::widget::WidgetUpdate {
        actions: output.actions.clone(),
        focus_requested: output.focus_request == Some(widget_id),
        clipboard_text: output.clipboard_text.clone(),
        layout_requested: output.invalidation.needs_layout(),
        cursor_icon: output.cursor_icon,
    };
    append_compat_widget_events(role, widget_id, &compatibility, frame);
    frame.actions.extend(output.actions);
    if let Some(requested) = output.focus_request {
        frame.event_focus_request = Some(requested);
    }
    if let Some(request) = output.pointer_capture {
        frame.pointer_capture_request = Some(request);
    }
    match output.invalidation {
        WidgetInvalidation::Clean => {}
        WidgetInvalidation::Paint => frame.event_paint_requested = true,
        WidgetInvalidation::Layout => frame.post_interaction_layout = true,
    }
    if let Some(cursor_icon) = output.cursor_icon {
        frame.cursor_icon = Some(cursor_icon);
    }
    if let Some(text) = output.clipboard_text {
        frame.clipboard_text = Some(text);
    }
}

fn dispatch_legacy_event(widget: &mut dyn Widget, event: &UiEvent, frame: &mut UiFrame) {
    if widget.event_mode() != WidgetEventMode::LegacyInteraction {
        return;
    }
    if let UiEventKind::Pointer(pointer) = &event.kind {
        match pointer.kind {
            PointerEventKind::Enter => return,
            PointerEventKind::Down | PointerEventKind::Up | PointerEventKind::Cancel => {
                frame.legacy_pointer_updates.insert(widget.id());
            }
            PointerEventKind::Move if !frame.legacy_pointer_updates.insert(widget.id()) => return,
            PointerEventKind::Move | PointerEventKind::Leave => {}
        }
    }
    let interaction = legacy_interaction_for_event(widget.id(), event, frame);
    let output = widget.update_runtime(interaction, 0.0, frame.motion_theme);
    merge_widget_update(frame, output, widget.role(), widget.id());
}

fn legacy_interaction_for_event(
    widget_id: WidgetId,
    event: &UiEvent,
    frame: &UiFrame,
) -> WidgetInteraction {
    let mut interaction = WidgetInteraction {
        focus: frame.focused_widget == Some(widget_id),
        focus_visible: frame.focused_widget == Some(widget_id) && frame.focus_visible,
        ..WidgetInteraction::default()
    };
    match &event.kind {
        UiEventKind::Pointer(pointer) => match pointer.kind {
            PointerEventKind::Enter | PointerEventKind::Down | PointerEventKind::Move => {
                interaction.pointer = Some(PointerState {
                    position: pointer.position,
                    pressed: pointer.pressed || pointer.kind == PointerEventKind::Down,
                    released: false,
                });
            }
            PointerEventKind::Up => {
                interaction.pointer = Some(PointerState {
                    position: pointer.position,
                    pressed: false,
                    released: true,
                });
            }
            PointerEventKind::Leave | PointerEventKind::Cancel => {}
        },
        UiEventKind::Key(key) => match key.key {
            UiKey::Enter => {
                interaction.text_edit = Some(TextEditState {
                    submit: true,
                    ..TextEditState::default()
                });
            }
            UiKey::Space => interaction.activate = true,
            UiKey::Backspace => {
                interaction.text_edit = Some(TextEditState {
                    backspace: key.repeat_count as usize,
                    ..TextEditState::default()
                });
            }
            UiKey::Delete => {
                interaction.text_edit = Some(TextEditState {
                    delete: key.repeat_count as usize,
                    ..TextEditState::default()
                });
            }
            UiKey::ArrowLeft => {
                interaction.text_edit = Some(TextEditState {
                    move_left: key.repeat_count as usize,
                    ..TextEditState::default()
                });
            }
            UiKey::ArrowRight => {
                interaction.text_edit = Some(TextEditState {
                    move_right: key.repeat_count as usize,
                    ..TextEditState::default()
                });
            }
            UiKey::Home => {
                interaction.text_edit = Some(TextEditState {
                    move_to_start: true,
                    ..TextEditState::default()
                });
            }
            UiKey::End => {
                interaction.text_edit = Some(TextEditState {
                    move_to_end: true,
                    ..TextEditState::default()
                });
            }
        },
        UiEventKind::Text(text) => {
            interaction.text_edit = Some(TextEditState {
                insert: Some(text.text.clone()),
                ..TextEditState::default()
            });
        }
        UiEventKind::Ime(ime) => {
            interaction.text_edit = Some(TextEditState {
                preedit: Some(ime.preedit.clone()),
                preedit_cursor: ime.cursor,
                ..TextEditState::default()
            });
        }
        UiEventKind::Command(command) => {
            interaction.text_edit = Some(match command.command {
                UiCommand::SelectAll => TextEditState {
                    select_all: true,
                    ..TextEditState::default()
                },
                UiCommand::Copy => TextEditState {
                    copy: true,
                    ..TextEditState::default()
                },
                UiCommand::Cut => TextEditState {
                    cut: true,
                    ..TextEditState::default()
                },
                UiCommand::Paste => TextEditState {
                    paste: command.text.clone(),
                    ..TextEditState::default()
                },
            });
        }
        UiEventKind::Focus(focus) => {
            interaction.focus = focus.kind == UiFocusEventKind::In;
            interaction.focus_visible = interaction.focus && focus.origin == FocusOrigin::Keyboard;
        }
        UiEventKind::Wheel(_) => {}
    }
    interaction
}

fn merge_widget_update(
    frame: &mut UiFrame,
    output: WidgetUpdate,
    role: WidgetRole,
    widget_id: WidgetId,
) {
    append_compat_widget_events(role, widget_id, &output, frame);
    frame.post_interaction_layout |= output.layout_requested;
    if let Some(icon) = output.cursor_icon {
        frame.cursor_icon = Some(icon);
    }
    if output.focus_requested {
        frame.event_focus_request = Some(widget_id);
    }
    if let Some(text) = output.clipboard_text {
        frame.clipboard_text = Some(text);
    }
    frame.actions.extend(output.actions);
}

fn path_has_legacy_widget(root: &dyn Widget, path: &[WidgetId]) -> bool {
    path.iter().copied().any(|id| {
        visit_widget(root, id, |widget| {
            widget.event_mode() == WidgetEventMode::LegacyInteraction
        }) == Some(true)
    })
}

fn pointer_capture_path(
    event_path: &[WidgetId],
    request: PointerCaptureRequest,
) -> Option<Vec<WidgetId>> {
    match request {
        PointerCaptureRequest::Capture(widget) => event_path
            .iter()
            .position(|candidate| *candidate == widget)
            .map(|index| event_path[..=index].to_vec()),
        PointerCaptureRequest::Release => None,
    }
}

fn with_child_mut<F, R>(widget: &mut dyn Widget, child_id: WidgetId, f: F) -> Option<R>
where
    F: FnOnce(&mut dyn Widget) -> R,
{
    let mut callback = Some(f);
    let mut result = None;
    widget.visit_children_mut(&mut |child| {
        if result.is_none()
            && child.id() == child_id
            && let Some(callback) = callback.take()
        {
            result = Some(callback(child));
        }
    });
    result
}

fn hit_test_path(widget: &dyn Widget, position: Vec2) -> Option<Vec<WidgetId>> {
    let state = widget.widget_state();
    if !state.accepts_pointer() || !rect_contains(state.bounds, position) {
        return None;
    }
    if widget.captures_pointer_before_children(position) {
        return Some(vec![widget.id()]);
    }

    let mut child_path = None;
    if widget
        .hit_test_children_clip()
        .is_none_or(|clip| rect_contains(clip, position))
    {
        widget.visit_children(&mut |child| {
            if let Some(mut path) = hit_test_path(child, position) {
                path.insert(0, widget.id());
                // Children are visited in paint order, so the last hit is topmost.
                child_path = Some(path);
            }
        });
    }
    if child_path.is_some() {
        return child_path;
    }

    Some(vec![widget.id()])
}

#[cfg(test)]
mod tests {
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    use super::*;
    use crate::renderer::Renderer;
    use crate::{
        style::ThemeMode,
        widgets::{
            Button, ButtonStyle, Checkbox, ColorPicker, ColorPickerPart, DateValue, Dropdown,
            DropdownOpenSource, DropdownTrigger, InspectorEvent, InspectorValue, MenuEntry,
            MessageCloseReason, MessageEvent, MessageId, Modal, Popover, RetainerPanel, ScrollView,
            SegmentId, Select, SizeBox, TabId, TabPage, TabView, TextInput, TimeValue,
            UiActionKind, UiActionValue, UiCloseReason, UiColorSource, UiOpenSource,
            UiPropertyValue, UiSelectionKey, VBox, WidgetUpdate, widget::WidgetRef,
        },
    };
    use math::{Color32, Rect, Vec2};
    use uuid::Uuid;

    #[test]
    fn overlay_composition_preserves_geometry_and_text_paint_order() {
        use math::{GlyphQuad, UiDrawKind, UiMeshBuilder};

        let glyph = |x| GlyphQuad {
            min: Vec2::new(x, 12.0),
            max: Vec2::new(x + 12.0, 24.0),
            uv_min: Vec2::ZERO,
            uv_max: Vec2::new(1.0, 1.0),
            color: Color32::from_rgb(255, 255, 255),
            clip_min: Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY),
            clip_max: Vec2::new(f32::INFINITY, f32::INFINITY),
        };
        let mut base_builder = UiMeshBuilder::new();
        base_builder.add_text_quad(glyph(12.0));
        let mut base = base_builder.finish();

        let mut overlay_builder = UiMeshBuilder::new();
        overlay_builder.add_rect(
            Rect::from_min_max(Vec2::new(10.0, 10.0), Vec2::new(50.0, 50.0)),
            Some(Color32::from_rgb(20, 20, 20)),
            None,
        );
        overlay_builder.add_text_quad(glyph(18.0));
        append_overlay_layer(&mut base, overlay_builder.finish(), &[]);

        let kinds = base
            .draw_ranges()
            .iter()
            .map(|range| range.kind)
            .collect::<Vec<_>>();
        assert_eq!(
            kinds,
            vec![UiDrawKind::Glyph, UiDrawKind::Geometry, UiDrawKind::Glyph]
        );
        assert_eq!(base.glyphs.len(), 2);
    }

    #[test]
    fn unified_output_reconstructs_migrated_typed_events() {
        let source = Uuid::new_v4();
        let segment_id = SegmentId::new();
        let mut frame = UiFrame::default();

        append_compat_widget_events(
            WidgetRole::Switch,
            source,
            &WidgetUpdate::default().with_action(
                UiAction::new(source, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Bool(true)),
            ),
            &mut frame,
        );
        append_compat_widget_events(
            WidgetRole::Slider,
            source,
            &WidgetUpdate {
                actions: vec![
                    UiAction::new(source, UiActionKind::Pressed)
                        .with_value(UiActionValue::Number(0.25)),
                    UiAction::new(source, UiActionKind::ValueChanged)
                        .with_value(UiActionValue::Number(0.75)),
                    UiAction::new(source, UiActionKind::Released)
                        .with_value(UiActionValue::Number(0.75)),
                ],
                ..WidgetUpdate::default()
            },
            &mut frame,
        );
        append_compat_widget_events(
            WidgetRole::InputNumber,
            source,
            &WidgetUpdate::default().with_action(
                UiAction::new(source, UiActionKind::Incremented)
                    .with_value(UiActionValue::Number(8.0)),
            ),
            &mut frame,
        );
        append_compat_widget_events(
            WidgetRole::Select,
            source,
            &WidgetUpdate::default().with_action(
                UiAction::new(source, UiActionKind::SelectionChanged).with_value(
                    UiActionValue::Selection {
                        index: 3,
                        key: Some(UiSelectionKey::Text("stable-option".to_owned())),
                    },
                ),
            ),
            &mut frame,
        );
        append_compat_widget_events(
            WidgetRole::SegmentedControl,
            source,
            &WidgetUpdate::default().with_action(
                UiAction::new(source, UiActionKind::SelectionChanged).with_value(
                    UiActionValue::Selection {
                        index: 1,
                        key: Some(UiSelectionKey::StableId(segment_id.as_uuid())),
                    },
                ),
            ),
            &mut frame,
        );
        append_compat_widget_events(
            WidgetRole::Collapse,
            source,
            &WidgetUpdate::default().with_action(
                UiAction::new(source, UiActionKind::Expanded).with_value(
                    UiActionValue::Expansion {
                        key: "advanced".to_owned(),
                        active_keys: vec!["advanced".to_owned()],
                    },
                ),
            ),
            &mut frame,
        );
        append_compat_widget_events(
            WidgetRole::Window,
            source,
            &WidgetUpdate {
                actions: vec![
                    UiAction::new(source, UiActionKind::Moved),
                    UiAction::new(source, UiActionKind::Resized),
                    UiAction::new(source, UiActionKind::Collapsed),
                ],
                ..WidgetUpdate::default()
            },
            &mut frame,
        );
        append_compat_widget_events(
            WidgetRole::Modal,
            source,
            &WidgetUpdate::default().with_action(UiAction::new(source, UiActionKind::Dismissed)),
            &mut frame,
        );

        assert_eq!(
            frame.switch_events,
            vec![(source, SwitchEvent::Toggled(true))]
        );
        assert_eq!(frame.slider_events.len(), 1);
        let response = frame.slider_events[0].1;
        assert!(response.drag_started && response.changed && response.drag_ended);
        assert!((response.value - 0.75).abs() <= f32::EPSILON);
        assert_eq!(
            frame.input_number_events,
            vec![(source, InputNumberEvent::Incremented(8.0))]
        );
        assert_eq!(frame.select_events, vec![(source, SelectEvent::Changed(3))]);
        assert_eq!(
            frame.segmented_events,
            vec![(
                source,
                SegmentedEvent::SelectionChanged {
                    id: segment_id,
                    index: 1,
                }
            )]
        );
        assert_eq!(
            frame.collapse_events,
            vec![(
                source,
                CollapseEvent {
                    key: "advanced".to_owned(),
                    expanded: true,
                    active_keys: vec!["advanced".to_owned()],
                },
            )]
        );
        assert_eq!(frame.window_events.len(), 1);
        let window = &frame.window_events[0].1;
        assert!(window.moved && window.resized);
        assert_eq!(window.collapsed, Some(true));
        assert!(!window.closed);
        assert_eq!(frame.modal_events, vec![(source, ModalEvent::Dismissed)]);
    }

    #[test]
    fn structured_picker_and_popup_actions_reconstruct_typed_events() {
        let source = Uuid::new_v4();
        let menu_item = Uuid::new_v4();
        let mut frame = UiFrame::default();

        append_compat_widget_events(
            WidgetRole::TimePicker,
            source,
            &WidgetUpdate::default().with_action(
                UiAction::new(source, UiActionKind::ValueChanged).with_value(UiActionValue::Time {
                    hour: 13,
                    minute: 30,
                    second: 56,
                }),
            ),
            &mut frame,
        );
        append_compat_widget_events(
            WidgetRole::DatePicker,
            source,
            &WidgetUpdate {
                actions: vec![
                    UiAction::new(source, UiActionKind::ValueChanged).with_value(
                        UiActionValue::Date {
                            year: 2026,
                            month: 8,
                            day: 19,
                        },
                    ),
                    UiAction::new(source, UiActionKind::ViewChanged).with_value(
                        UiActionValue::CalendarPanel {
                            year: 2026,
                            month: 9,
                        },
                    ),
                ],
                ..WidgetUpdate::default()
            },
            &mut frame,
        );
        append_compat_widget_events(
            WidgetRole::Dropdown,
            source,
            &WidgetUpdate {
                actions: vec![
                    UiAction::new(source, UiActionKind::Opened)
                        .with_value(UiActionValue::OpenSource(UiOpenSource::Trigger)),
                    UiAction::new(source, UiActionKind::Activated)
                        .with_value(UiActionValue::Text("open".to_owned())),
                    UiAction::new(source, UiActionKind::SelectionChanged)
                        .with_value(UiActionValue::Text("open".to_owned())),
                    UiAction::new(source, UiActionKind::Expanded)
                        .with_value(UiActionValue::Text("more".to_owned())),
                ],
                ..WidgetUpdate::default()
            },
            &mut frame,
        );
        append_compat_widget_events(
            WidgetRole::ContextMenu,
            source,
            &WidgetUpdate {
                actions: vec![
                    UiAction::new(source, UiActionKind::Highlighted).with_value(
                        UiActionValue::Selection {
                            index: 0,
                            key: Some(UiSelectionKey::StableId(menu_item)),
                        },
                    ),
                    UiAction::new(source, UiActionKind::SelectionChanged).with_value(
                        UiActionValue::Selection {
                            index: 0,
                            key: Some(UiSelectionKey::StableId(menu_item)),
                        },
                    ),
                ],
                ..WidgetUpdate::default()
            },
            &mut frame,
        );
        append_compat_widget_events(
            WidgetRole::ColorPicker,
            source,
            &WidgetUpdate {
                actions: vec![
                    UiAction::new(source, UiActionKind::ValueChanged).with_value(
                        UiActionValue::Color {
                            rgba: [12, 34, 56, 78],
                            source: Some(UiColorSource::Preset(2)),
                        },
                    ),
                    UiAction::new(source, UiActionKind::Completed).with_value(
                        UiActionValue::Color {
                            rgba: [12, 34, 56, 78],
                            source: None,
                        },
                    ),
                ],
                ..WidgetUpdate::default()
            },
            &mut frame,
        );

        assert_eq!(
            frame.time_picker_events,
            vec![(
                source,
                TimePickerEvent::Changed(TimeValue::from_hms(13, 30, 56).unwrap()),
            )]
        );
        assert_eq!(
            frame.date_picker_events,
            vec![
                (
                    source,
                    DatePickerEvent::Changed(DateValue::from_ymd(2026, 8, 19).unwrap()),
                ),
                (
                    source,
                    DatePickerEvent::PanelChanged {
                        year: 2026,
                        month: 9,
                    },
                ),
            ]
        );
        assert_eq!(frame.dropdown_events.len(), 1);
        let dropdown = &frame.dropdown_events[0].1;
        assert_eq!(
            dropdown.open_changed,
            Some((true, DropdownOpenSource::Trigger))
        );
        assert_eq!(dropdown.menu.clicked.as_deref(), Some("open"));
        assert_eq!(dropdown.menu.selected.as_deref(), Some("open"));
        assert!(dropdown.menu.selection_changed);
        assert_eq!(dropdown.menu.open_changed, Some(("more".to_owned(), true)));
        assert_eq!(frame.context_menu_events.len(), 1);
        let context = &frame.context_menu_events[0].1;
        assert_eq!(context.highlighted, Some(menu_item));
        assert_eq!(context.selected, Some(menu_item));
        assert_eq!(frame.color_picker_events.len(), 2);
        assert_eq!(
            frame.color_picker_events[0].1,
            ColorPickerEvent::Changed {
                color: Color32::from_rgba_unmultiplied(12, 34, 56, 78),
                part: ColorPickerPart::Preset(2),
            }
        );
        assert_eq!(
            frame.color_picker_events[1].1,
            ColorPickerEvent::Completed(Color32::from_rgba_unmultiplied(12, 34, 56, 78))
        );
    }

    #[test]
    fn structured_navigation_actions_reconstruct_typed_events() {
        let source = Uuid::new_v4();
        let tab = TabId::new();
        let list_item = Uuid::new_v4();
        let tree_node = Uuid::new_v4();
        let mut frame = UiFrame::default();

        append_compat_widget_events(
            WidgetRole::Menu,
            source,
            &WidgetUpdate {
                actions: vec![
                    UiAction::new(source, UiActionKind::Activated)
                        .with_value(UiActionValue::Text("open".to_owned())),
                    UiAction::new(source, UiActionKind::SelectionChanged)
                        .with_value(UiActionValue::Text("open".to_owned())),
                    UiAction::new(source, UiActionKind::Expanded)
                        .with_value(UiActionValue::Text("more".to_owned())),
                ],
                ..WidgetUpdate::default()
            },
            &mut frame,
        );
        append_compat_widget_events(
            WidgetRole::TabView,
            source,
            &WidgetUpdate::default().with_action(
                UiAction::new(source, UiActionKind::SelectionChanged).with_value(
                    UiActionValue::Selection {
                        index: 1,
                        key: Some(UiSelectionKey::StableId(tab.as_uuid())),
                    },
                ),
            ),
            &mut frame,
        );
        append_compat_widget_events(
            WidgetRole::ListView,
            source,
            &WidgetUpdate {
                actions: vec![
                    UiAction::new(source, UiActionKind::Highlighted).with_value(
                        UiActionValue::Item {
                            index: 2,
                            id: list_item,
                            key: Some("inspector".to_owned()),
                        },
                    ),
                    UiAction::new(source, UiActionKind::SelectionChanged).with_value(
                        UiActionValue::Item {
                            index: 2,
                            id: list_item,
                            key: Some("inspector".to_owned()),
                        },
                    ),
                ],
                ..WidgetUpdate::default()
            },
            &mut frame,
        );
        append_compat_widget_events(
            WidgetRole::TreeView,
            source,
            &WidgetUpdate {
                actions: vec![
                    UiAction::new(source, UiActionKind::SelectionChanged).with_value(
                        UiActionValue::Selection {
                            index: 0,
                            key: Some(UiSelectionKey::StableId(tree_node)),
                        },
                    ),
                    UiAction::new(source, UiActionKind::Collapsed).with_value(
                        UiActionValue::Selection {
                            index: 0,
                            key: Some(UiSelectionKey::StableId(tree_node)),
                        },
                    ),
                ],
                ..WidgetUpdate::default()
            },
            &mut frame,
        );

        assert_eq!(frame.menu_events.len(), 1);
        let menu = &frame.menu_events[0].1;
        assert_eq!(menu.clicked.as_deref(), Some("open"));
        assert_eq!(menu.selected.as_deref(), Some("open"));
        assert!(menu.selection_changed);
        assert_eq!(menu.open_changed, Some(("more".to_owned(), true)));
        assert_eq!(frame.tab_events, vec![(source, TabEvent::Selected(tab))]);
        assert_eq!(
            frame.list_events,
            vec![(
                source,
                ListViewEvent {
                    selected: Some(list_item),
                    hovered: Some(list_item),
                    selection_changed: true,
                    hover_changed: true,
                },
            )]
        );
        assert_eq!(
            frame.tree_events,
            vec![(
                source,
                TreeViewEvent {
                    selected: Some(tree_node),
                    toggled: Some((tree_node, false)),
                    selection_changed: true,
                    ..TreeViewEvent::default()
                },
            )]
        );
    }

    #[test]
    fn structured_service_actions_reconstruct_typed_events_without_data_loss() {
        let source = Uuid::new_v4();
        let mut frame = UiFrame::default();

        append_compat_widget_events(
            WidgetRole::Message,
            source,
            &WidgetUpdate {
                actions: vec![
                    UiAction::new(source, UiActionKind::Opened).with_value(
                        UiActionValue::Message {
                            id: 41,
                            key: Some("save".to_owned()),
                            reason: None,
                        },
                    ),
                    UiAction::new(source, UiActionKind::Closed).with_value(
                        UiActionValue::Message {
                            id: 41,
                            key: Some("save".to_owned()),
                            reason: Some(UiCloseReason::Expired),
                        },
                    ),
                ],
                ..WidgetUpdate::default()
            },
            &mut frame,
        );
        append_compat_widget_events(
            WidgetRole::Inspector,
            source,
            &WidgetUpdate {
                actions: vec![
                    UiAction::new(source, UiActionKind::ValueChanged).with_value(
                        UiActionValue::Property {
                            key: "transform.position".to_owned(),
                            value: UiPropertyValue::Vector3([1.0, 2.0, 3.0]),
                        },
                    ),
                    UiAction::new(source, UiActionKind::Collapsed).with_value(
                        UiActionValue::Expansion {
                            key: "transform".to_owned(),
                            active_keys: Vec::new(),
                        },
                    ),
                    UiAction::new(source, UiActionKind::Submitted)
                        .with_value(UiActionValue::Text("transform.position".to_owned())),
                ],
                ..WidgetUpdate::default()
            },
            &mut frame,
        );

        assert_eq!(
            frame.message_events,
            vec![
                (
                    source,
                    MessageEvent::Opened {
                        id: MessageId::from_raw(41),
                        key: Some("save".to_owned()),
                    },
                ),
                (
                    source,
                    MessageEvent::Closed {
                        id: MessageId::from_raw(41),
                        key: Some("save".to_owned()),
                        reason: MessageCloseReason::Expired,
                    },
                ),
            ]
        );
        assert_eq!(frame.inspector_events.len(), 1);
        assert_eq!(
            frame.inspector_events[0].1.events,
            vec![
                InspectorEvent::ValueChanged {
                    key: "transform.position".to_owned(),
                    value: InspectorValue::Vector3([1.0, 2.0, 3.0]),
                },
                InspectorEvent::CategoryToggled {
                    key: "transform".to_owned(),
                    expanded: false,
                },
                InspectorEvent::Submitted {
                    key: "transform.position".to_owned(),
                },
            ]
        );
    }

    #[test]
    fn checkbox_scene_emits_one_action_and_one_compatibility_event() {
        let mut root = Panel::new();
        root.set_padding(0.0);
        let checkbox_id = root.push(Checkbox::new("Protocol"));
        let mut scene = UiScene::new(root);
        scene.update(Vec2::new(200.0, 80.0), UiInput::default());
        let position = Vec2::new(12.0, 12.0);

        scene.update(
            Vec2::new(200.0, 80.0),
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
            Vec2::new(200.0, 80.0),
            UiInput {
                pointer: Some(PointerState {
                    position,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );

        assert_eq!(
            frame.checkbox_events,
            vec![(checkbox_id, CheckboxEvent::Changed(true))]
        );
        assert_eq!(
            frame.actions,
            vec![
                UiAction::new(checkbox_id, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Bool(true))
            ]
        );
    }

    #[test]
    fn visible_transient_overlay_owns_outside_click_path() {
        let mut root = Panel::new();
        let button_id = root.push(Button::new("Underlying action"));
        let mut popover = Popover::new("Temporary overlay");
        let popover_id = popover.id();
        popover.set_visible(true);
        root.push(popover);
        root.layout(Vec2::ZERO, Vec2::new(320.0, 220.0));

        let button_bounds = find_widget(&root, button_id).unwrap().bounds();
        let point = Vec2::new(button_bounds.min.x + 4.0, button_bounds.min.y + 4.0);
        let path = blocking_overlay_path(&root, point).unwrap();

        assert!(path.contains(&popover_id));
        assert!(!path.contains(&button_id));
    }

    #[test]
    fn tab_navigation_wraps_and_pointer_focus_stays_invisible() {
        let mut root = Panel::new();
        let first = root.push(Button::new("First"));
        let second = root.push(Button::new("Second"));
        let mut scene = UiScene::new(root);
        scene.update(Vec2::new(240.0, 160.0), UiInput::default());

        scene.request_focus_next();
        scene.update(Vec2::new(240.0, 160.0), UiInput::default());
        assert_eq!(scene.focused_widget(), Some(first));
        assert!(scene.is_focus_visible());
        let first_button = scene
            .widget(first)
            .and_then(|widget| widget.as_any().downcast_ref::<Button>())
            .unwrap();
        assert!(first_button.is_focused());
        assert!(first_button.is_focus_visible());

        scene.request_focus_previous();
        scene.update(Vec2::new(240.0, 160.0), UiInput::default());
        assert_eq!(scene.focused_widget(), Some(second));

        let first_bounds = scene.widget(first).unwrap().bounds();
        let pointer_position = Vec2::new(
            (first_bounds.min.x + first_bounds.max.x) * 0.5,
            (first_bounds.min.y + first_bounds.max.y) * 0.5,
        );
        scene.update(
            Vec2::new(240.0, 160.0),
            UiInput {
                pointer: Some(PointerState {
                    position: pointer_position,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        assert_eq!(scene.focused_widget(), Some(first));
        assert!(!scene.is_focus_visible());
        let first_button = scene
            .widget(first)
            .and_then(|widget| widget.as_any().downcast_ref::<Button>())
            .unwrap();
        assert!(first_button.is_focused());
        assert!(!first_button.is_focus_visible());
    }

    #[test]
    fn modal_focus_scope_traps_navigation_and_restores_previous_focus() {
        let mut root = Panel::new();
        let outside = root.push(Button::new("Outside"));

        let mut modal_content = VBox::new();
        modal_content.set_spacing(8.0);
        let first_inside = modal_content.push(Button::new("First inside"));
        let second_inside = modal_content.push(Button::new("Second inside"));
        let mut modal = Modal::new(Box::new(modal_content));
        modal.set_visible(false);
        let modal_id = root.push(modal);

        let mut scene = UiScene::new(root);
        scene.update(Vec2::new(320.0, 240.0), UiInput::default());
        scene.request_focus(outside);
        scene.update(Vec2::new(320.0, 240.0), UiInput::default());
        assert_eq!(scene.focused_widget(), Some(outside));

        scene
            .widget_mut(modal_id)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<Modal>())
            .unwrap()
            .set_visible(true);
        scene.update(Vec2::new(320.0, 240.0), UiInput::default());
        assert_eq!(scene.focused_widget(), None);

        scene.request_focus_next();
        scene.update(Vec2::new(320.0, 240.0), UiInput::default());
        assert_eq!(scene.focused_widget(), Some(first_inside));

        scene.request_focus_previous();
        scene.update(Vec2::new(320.0, 240.0), UiInput::default());
        assert_eq!(scene.focused_widget(), Some(second_inside));

        scene.request_focus(outside);
        scene.update(Vec2::new(320.0, 240.0), UiInput::default());
        assert_eq!(scene.focused_widget(), Some(second_inside));

        scene
            .widget_mut(modal_id)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<Modal>())
            .unwrap()
            .set_visible(false);
        scene.update(Vec2::new(320.0, 240.0), UiInput::default());
        assert_eq!(scene.focused_widget(), Some(outside));
        assert!(!scene.is_focus_visible());
    }

    #[test]
    fn pointer_focused_text_input_edits_without_showing_keyboard_focus() {
        let mut root = Panel::new();
        let input_id = root.push(TextInput::new());
        let mut scene = UiScene::new(root);
        scene.update(Vec2::new(240.0, 100.0), UiInput::default());
        let bounds = scene.widget(input_id).unwrap().bounds();
        let position = Vec2::new(
            (bounds.min.x + bounds.max.x) * 0.5,
            (bounds.min.y + bounds.max.y) * 0.5,
        );

        scene.update(
            Vec2::new(240.0, 100.0),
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
        scene.update(
            Vec2::new(240.0, 100.0),
            UiInput {
                text_edit: Some(TextEditState {
                    insert: Some("abc".into()),
                    ..TextEditState::default()
                }),
                ..UiInput::default()
            },
        );

        let input = scene
            .widget(input_id)
            .and_then(|widget| widget.as_any().downcast_ref::<TextInput>())
            .unwrap();
        assert_eq!(input.text(), "abc");
        assert!(input.is_focused());
        assert!(!input.is_focus_visible());
    }

    #[test]
    fn pointer_down_event_captures_target_and_bubbles() {
        let mut root = Panel::new();
        let leaf = TestLeaf::default();
        let leaf_id = leaf.id();
        root.add_child(Box::new(leaf));
        let root_id = root.id();

        let mut scene = UiScene::new(root);
        let frame = scene.update(
            Vec2::new(200.0, 200.0),
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(20.0, 20.0),
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                activate: false,
                text_edit: None,
                scroll_delta: Vec2::ZERO,
                delta_seconds: 0.0,
                modifiers: UiModifiers::default(),
            },
        );

        let phases = frame
            .ui_events
            .iter()
            .filter(|record| {
                matches!(
                    record.event.kind,
                    UiEventKind::Pointer(PointerEvent {
                        kind: PointerEventKind::Down,
                        ..
                    })
                )
            })
            .map(|record| (record.phase, record.widget))
            .collect::<Vec<_>>();

        assert_eq!(phases.len(), 3);
        assert_eq!(phases[0], (UiEventPhase::Capture, root_id));
        assert_eq!(phases[1], (UiEventPhase::Target, leaf_id));
        assert_eq!(phases[2], (UiEventPhase::Bubble, root_id));
    }

    #[test]
    fn capture_stop_prevents_target_and_bubble() {
        let mut root = Panel::new();
        let root_id = root.id();
        let mut interceptor = Interceptor::new(Some(UiEventPhase::Capture));
        let leaf_id = interceptor.push_child(Box::new(TestLeaf::default()));
        let interceptor_id = interceptor.id();
        root.add_child(Box::new(interceptor));

        let mut scene = UiScene::new(root);
        let frame = scene.update(
            Vec2::new(200.0, 200.0),
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(20.0, 20.0),
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                activate: false,
                text_edit: None,
                scroll_delta: Vec2::ZERO,
                delta_seconds: 0.0,
                modifiers: UiModifiers::default(),
            },
        );

        let down_events: Vec<_> = frame
            .ui_events
            .iter()
            .filter(|record| {
                matches!(
                    record.event.kind,
                    UiEventKind::Pointer(PointerEvent {
                        kind: PointerEventKind::Down,
                        ..
                    })
                )
            })
            .collect();
        assert_eq!(down_events.len(), 2);
        assert_eq!(down_events[0].phase, UiEventPhase::Capture);
        assert_eq!(down_events[0].widget, root_id);
        assert_eq!(down_events[1].phase, UiEventPhase::Capture);
        assert_eq!(down_events[1].widget, interceptor_id);
        assert!(down_events[1].propagation_stopped);
        assert_eq!(down_events[1].event.target, leaf_id);
    }

    #[test]
    fn bubble_stop_prevents_ancestors_from_receiving_event() {
        let mut root = Panel::new();
        let root_id = root.id();
        let mut interceptor = Interceptor::new(Some(UiEventPhase::Bubble));
        let leaf_id = interceptor.push_child(Box::new(TestLeaf::default()));
        let interceptor_id = interceptor.id();
        root.add_child(Box::new(interceptor));

        let mut scene = UiScene::new(root);
        let frame = scene.update(
            Vec2::new(200.0, 200.0),
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(20.0, 20.0),
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                activate: false,
                text_edit: None,
                scroll_delta: Vec2::ZERO,
                delta_seconds: 0.0,
                modifiers: UiModifiers::default(),
            },
        );

        let down_events = frame
            .ui_events
            .iter()
            .filter(|record| {
                matches!(
                    record.event.kind,
                    UiEventKind::Pointer(PointerEvent {
                        kind: PointerEventKind::Down,
                        ..
                    })
                )
            })
            .collect::<Vec<_>>();
        // Expect capture at root, target at leaf, bubble at interceptor only
        assert_eq!(down_events.len(), 4);
        assert_eq!(down_events[0].phase, UiEventPhase::Capture);
        assert_eq!(down_events[0].widget, root_id);
        assert_eq!(down_events[1].phase, UiEventPhase::Capture);
        assert_eq!(down_events[1].widget, interceptor_id);
        assert_eq!(down_events[2].phase, UiEventPhase::Target);
        assert_eq!(down_events[2].widget, leaf_id);
        assert_eq!(down_events[3].phase, UiEventPhase::Bubble);
        assert_eq!(down_events[3].widget, interceptor_id);
        assert!(down_events[3].propagation_stopped);
    }

    #[test]
    fn pointer_capture_keeps_drag_target_until_release() {
        let mut root = Panel::new();
        let leaf = TestLeaf::default();
        let leaf_id = leaf.id();
        root.add_child(Box::new(leaf));
        let mut scene = UiScene::new(root);

        scene.update(
            Vec2::new(200.0, 200.0),
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(20.0, 20.0),
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..Default::default()
            },
        );
        let moved = scene.update(
            Vec2::new(200.0, 200.0),
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(180.0, 180.0),
                    pressed: true,
                    released: false,
                }),
                ..Default::default()
            },
        );
        assert!(moved.ui_events.iter().any(|record| {
            record.event.target == leaf_id
                && matches!(
                    record.event.kind,
                    UiEventKind::Pointer(PointerEvent {
                        kind: PointerEventKind::Move,
                        ..
                    })
                )
        }));

        let released = scene.update(
            Vec2::new(200.0, 200.0),
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(180.0, 180.0),
                    pressed: false,
                    released: true,
                }),
                ..Default::default()
            },
        );
        assert!(released.ui_events.iter().any(|record| {
            record.event.target == leaf_id
                && matches!(
                    record.event.kind,
                    UiEventKind::Pointer(PointerEvent {
                        kind: PointerEventKind::Up,
                        ..
                    })
                )
        }));
    }

    #[test]
    fn wheel_scrolls_the_panel_below_the_pointer() {
        let mut root = Panel::new();
        for index in 0..20 {
            root.push(crate::widgets::Label::new(format!("row {index}")));
        }
        let mut scene = UiScene::new(root);
        scene.update(Vec2::new(160.0, 100.0), UiInput::default());
        assert_eq!(scene.root().vertical_scroll_offset(), 0.0);

        scene.update(
            Vec2::new(160.0, 100.0),
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(20.0, 20.0),
                    pressed: false,
                    released: false,
                }),
                scroll_delta: Vec2::new(0.0, 48.0),
                ..Default::default()
            },
        );
        assert!(scene.root().vertical_scroll_offset() > 0.0);
    }

    #[test]
    fn wheel_scrolls_a_scroll_view_inside_a_custom_container() {
        let mut content = SizeBox::new().with_child(crate::widgets::Label::new("tall content"));
        content.set_height(Some(640.0));
        let scroll = ScrollView::with_content(Box::new(content));
        let scroll_id = scroll.id();
        let custom = CountingContainer::new(Box::new(scroll), Rc::new(Cell::new(0)));
        let mut viewport = SizeBox::new().with_child(custom);
        viewport.set_width(Some(160.0));
        viewport.set_height(Some(100.0));
        let mut root = Panel::new();
        root.push(viewport);
        let mut scene = UiScene::new(root);

        scene.update(Vec2::new(160.0, 100.0), UiInput::default());
        let scroll = scene
            .widget(scroll_id)
            .and_then(|widget| widget.as_any().downcast_ref::<ScrollView>())
            .unwrap();
        assert!(scroll.vertical_scroll_range() > 0.0);
        assert_eq!(scroll.scroll_offset().y, 0.0);

        scene.update(
            Vec2::new(160.0, 100.0),
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(20.0, 20.0),
                    pressed: false,
                    released: false,
                }),
                scroll_delta: Vec2::new(0.0, 48.0),
                ..Default::default()
            },
        );

        let scroll = scene
            .widget(scroll_id)
            .and_then(|widget| widget.as_any().downcast_ref::<ScrollView>())
            .unwrap();
        assert!(scroll.scroll_offset().y > 0.0);
    }

    #[test]
    fn button_hover_motion_requests_frames_until_it_finishes() {
        let mut root = Panel::new();
        root.push(Button::new("Hover"));
        let mut scene = UiScene::new(root);
        scene.update(Vec2::new(200.0, 100.0), UiInput::default());

        let hovering = |delta_seconds| UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(20.0, 20.0),
                ..Default::default()
            }),
            delta_seconds,
            ..Default::default()
        };

        let entered = scene.update(Vec2::new(200.0, 100.0), hovering(0.016));
        assert!(entered.animations_active);
        assert!(entered.mesh_changed);

        let settled = scene.update(Vec2::new(200.0, 100.0), hovering(0.2));
        assert!(!settled.animations_active);
        assert!(settled.mesh_changed);

        let idle = scene.update(Vec2::new(200.0, 100.0), hovering(0.016));
        assert!(!idle.animations_active);
        assert!(!idle.mesh_changed);
    }

    #[test]
    fn paint_only_hover_motion_does_not_repeat_layout() {
        let layout_count = Rc::new(Cell::new(0));
        let mut root = Panel::new();
        root.add_child(Box::new(CountingContainer::new(
            Box::new(Button::new("Hover")),
            Rc::clone(&layout_count),
        )));
        let mut scene = UiScene::new(root);

        scene.update(Vec2::new(200.0, 100.0), UiInput::default());
        assert_eq!(layout_count.get(), 1);

        let frame = scene.update(
            Vec2::new(200.0, 100.0),
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(20.0, 20.0),
                    ..Default::default()
                }),
                delta_seconds: 0.016,
                ..Default::default()
            },
        );

        assert!(frame.animations_active);
        assert!(frame.mesh_changed);
        assert_eq!(layout_count.get(), 1);
    }

    #[test]
    fn composite_protocol_reaches_retainer_and_scroll_children() {
        let button = Button::new("Nested");
        let button_id = button.id();
        let scroll = ScrollView::with_content(Box::new(button));
        let retainer = RetainerPanel::new(Box::new(scroll));
        let mut root = Panel::new();
        root.add_child(Box::new(retainer));
        let mut scene = UiScene::new(root);

        scene.update(Vec2::new(240.0, 140.0), UiInput::default());
        assert!(scene.widget(button_id).is_some());

        let frame = scene.update(
            Vec2::new(240.0, 140.0),
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(24.0, 24.0),
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..Default::default()
            },
        );

        assert!(
            frame
                .button_events
                .contains(&(button_id, ButtonEvent::Pressed))
        );
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|action| action.source == button_id)
                .collect::<Vec<_>>(),
            vec![&UiAction::new(button_id, UiActionKind::Pressed)]
        );
        assert!(
            frame.ui_events.iter().any(|record| {
                record.widget == button_id && record.phase == UiEventPhase::Target
            })
        );
    }

    #[test]
    fn retainer_continuous_modes_keep_the_frame_scheduler_awake() {
        let mut retainer = RetainerPanel::new(Box::new(TestLeaf::default()));
        retainer.set_update_mode(crate::widgets::RetainerUpdateMode::Always);
        let mut root = Panel::new();
        root.add_child(Box::new(retainer));
        let mut scene = UiScene::new(root);

        scene.update(Vec2::new(160.0, 100.0), UiInput::default());
        let next = scene.update(Vec2::new(160.0, 100.0), UiInput::default());

        assert!(next.animations_active);
        assert!(next.mesh_changed);
    }

    #[test]
    fn runtime_theme_switch_updates_managed_widgets_only() {
        let managed = Button::new("Managed");
        let managed_id = managed.id();
        let mut custom_style = ButtonStyle::default();
        custom_style.normal.background = Color32::from_rgb(255, 0, 255);
        let custom = Button::new("Custom").with_style(custom_style);
        let custom_id = custom.id();
        let mut root = Panel::new();
        root.add_child(Box::new(managed));
        root.add_child(Box::new(custom));
        let mut scene = UiScene::new(root);

        let light = Theme::light().with_reduced_motion(true);
        scene.set_theme(light);

        let managed = scene
            .widget(managed_id)
            .unwrap()
            .as_any()
            .downcast_ref::<Button>()
            .unwrap();
        let custom = scene
            .widget(custom_id)
            .unwrap()
            .as_any()
            .downcast_ref::<Button>()
            .unwrap();
        assert_eq!(managed.style().normal.background, light.palette.surface);
        assert_eq!(
            custom.style().normal.background,
            Color32::from_rgb(255, 0, 255)
        );
        assert_eq!(scene.theme().mode, ThemeMode::Light);
        assert!(scene.motion_theme().reduced_motion);
    }

    #[test]
    fn open_dropdown_overlay_blocks_hover_dropdown_below_it() {
        let mut first = Dropdown::new("一级菜单");
        first.push(MenuEntry::item("one", "菜单项一")).unwrap();
        first.push(MenuEntry::item("two", "菜单项二")).unwrap();
        first.set_open(true);
        let first_id = first.id();

        let mut below = Dropdown::new("下方菜单");
        below.set_trigger(DropdownTrigger::Hover);
        below.style_mut().text_color = Color32::from_rgb(255, 0, 0);
        let below_id = below.id();

        let mut root = Panel::new();
        root.set_padding(0.0);
        root.set_spacing(0.0);
        root.add_child(Box::new(first));
        root.add_child(Box::new(below));
        let mut scene = UiScene::new(root);
        let initial = scene.render(Vec2::new(320.0, 240.0));
        let popup = scene
            .widget(first_id)
            .and_then(|widget| widget.as_any().downcast_ref::<Dropdown>())
            .and_then(Dropdown::popup_bounds)
            .unwrap();
        let below_bounds = scene.widget(below_id).unwrap().bounds();
        let overlap = Vec2::new(
            popup.min.x + 12.0,
            (popup.min.y.max(below_bounds.min.y) + popup.max.y.min(below_bounds.max.y)) * 0.5,
        );
        assert!(rect_contains(popup, overlap));
        assert!(rect_contains(below_bounds, overlap));
        let red_glyph = initial
            .glyphs
            .iter()
            .position(|glyph| glyph.color == Color32::from_rgb(255, 0, 0))
            .expect("lower dropdown label is retained");
        let red_paint = initial
            .draw_ranges()
            .iter()
            .position(|range| {
                range.kind == math::UiDrawKind::Glyph
                    && (red_glyph as u32) >= range.start
                    && (red_glyph as u32) < range.start + range.count
            })
            .expect("lower label participates in ordered painting");
        assert!(
            initial.draw_ranges()[red_paint + 1..]
                .iter()
                .any(|range| range.kind == math::UiDrawKind::Geometry),
            "popup geometry must paint after the lower label"
        );

        scene.update(
            Vec2::new(320.0, 240.0),
            UiInput {
                pointer: Some(PointerState {
                    position: overlap,
                    ..Default::default()
                }),
                ..Default::default()
            },
        );

        let below = scene
            .widget(below_id)
            .and_then(|widget| widget.as_any().downcast_ref::<Dropdown>())
            .unwrap();
        assert!(!below.is_open());
    }

    struct TestLeaf {
        id: WidgetId,
        bounds: Rect,
    }

    impl TestLeaf {
        fn new() -> Self {
            Self {
                id: Uuid::new_v4(),
                bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            }
        }
    }

    impl Widget for TestLeaf {
        fn id(&self) -> WidgetId {
            self.id
        }

        fn preferred_size(&self) -> Vec2 {
            Vec2::new(40.0, 40.0)
        }

        fn layout(&mut self, origin: Vec2, _max_size: Vec2) {
            self.bounds = Rect::from_min_max(origin, Vec2::new(origin.x + 40.0, origin.y + 40.0));
        }

        fn bounds(&self) -> Rect {
            self.bounds
        }

        fn render(&self, _renderer: &mut Renderer) {}

        fn is_dirty(&self) -> bool {
            false
        }

        fn mark_clean(&mut self) {}

        fn as_any(&self) -> &dyn std::any::Any {
            self
        }

        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
    }

    impl Default for TestLeaf {
        fn default() -> Self {
            Self::new()
        }
    }

    struct ProtocolLeaf(TestLeaf);

    impl Widget for ProtocolLeaf {
        fn id(&self) -> WidgetId {
            self.0.id()
        }

        fn preferred_size(&self) -> Vec2 {
            self.0.preferred_size()
        }

        fn layout(&mut self, origin: Vec2, max_size: Vec2) {
            self.0.layout(origin, max_size);
        }

        fn bounds(&self) -> Rect {
            self.0.bounds()
        }

        fn render(&self, renderer: &mut Renderer) {
            self.0.render(renderer);
        }

        fn is_dirty(&self) -> bool {
            self.0.is_dirty()
        }

        fn mark_clean(&mut self) {
            self.0.mark_clean();
        }

        fn update_runtime(
            &mut self,
            interaction: WidgetInteraction,
            _delta_seconds: f32,
            _motion_theme: MotionTheme,
        ) -> super::super::widget::WidgetUpdate {
            if interaction.pointer.is_some_and(|pointer| pointer.pressed) {
                super::super::widget::WidgetUpdate::default()
                    .with_action(UiAction::new(self.id(), UiActionKind::Custom))
            } else {
                super::super::widget::WidgetUpdate::default()
            }
        }

        fn as_any(&self) -> &dyn std::any::Any {
            self
        }

        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
    }

    #[test]
    fn custom_widget_emits_actions_without_scene_type_registration() {
        let leaf = ProtocolLeaf(TestLeaf::new());
        let leaf_id = leaf.id();
        let mut root = Panel::new();
        root.push(leaf);
        let mut scene = UiScene::new(root);
        scene.update(Vec2::new(120.0, 80.0), UiInput::default());

        let frame = scene.update(
            Vec2::new(120.0, 80.0),
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(20.0, 20.0),
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );

        assert_eq!(
            frame.actions,
            vec![UiAction::new(leaf_id, UiActionKind::Custom)]
        );
    }

    struct EventOutputProbe {
        leaf: TestLeaf,
        pointer_events: Rc<RefCell<Vec<PointerEventKind>>>,
        layout_count: Rc<Cell<usize>>,
    }

    impl Widget for EventOutputProbe {
        fn id(&self) -> WidgetId {
            self.leaf.id()
        }

        fn preferred_size(&self) -> Vec2 {
            self.leaf.preferred_size()
        }

        fn layout(&mut self, origin: Vec2, max_size: Vec2) {
            self.layout_count.set(self.layout_count.get() + 1);
            self.leaf.layout(origin, max_size);
        }

        fn bounds(&self) -> Rect {
            self.leaf.bounds()
        }

        fn render(&self, renderer: &mut Renderer) {
            self.leaf.render(renderer);
        }

        fn is_dirty(&self) -> bool {
            self.leaf.is_dirty()
        }

        fn mark_clean(&mut self) {
            self.leaf.mark_clean();
        }

        fn is_focusable(&self) -> bool {
            true
        }

        fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
            if ctx.phase() != UiEventPhase::Target {
                return;
            }
            let UiEventKind::Pointer(pointer) = &event.kind else {
                return;
            };
            self.pointer_events.borrow_mut().push(pointer.kind);
            match pointer.kind {
                PointerEventKind::Enter | PointerEventKind::Leave => ctx.request_paint(),
                PointerEventKind::Down => {
                    ctx.emit_action_value(
                        UiActionKind::Custom,
                        UiActionValue::Text("pointer-down".into()),
                    );
                    ctx.request_focus();
                    ctx.capture_pointer();
                    ctx.request_layout();
                    ctx.set_cursor_icon(CursorIcon::Default);
                    ctx.set_clipboard_text("copied");
                }
                PointerEventKind::Move => ctx.request_paint(),
                PointerEventKind::Up => ctx.release_pointer(),
                PointerEventKind::Cancel => ctx.release_pointer(),
            }
        }

        fn as_any(&self) -> &dyn std::any::Any {
            self
        }

        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
    }

    #[test]
    fn routed_event_outputs_drive_scene_services_and_pointer_capture() {
        let pointer_events = Rc::new(RefCell::new(Vec::new()));
        let layout_count = Rc::new(Cell::new(0));
        let probe = EventOutputProbe {
            leaf: TestLeaf::new(),
            pointer_events: pointer_events.clone(),
            layout_count: layout_count.clone(),
        };
        let probe_id = probe.id();
        let mut root = Panel::new();
        root.set_padding(0.0);
        root.push(probe);
        let mut scene = UiScene::new(root);
        scene.update(Vec2::new(120.0, 80.0), UiInput::default());
        assert_eq!(layout_count.get(), 1);

        let down = scene.update(
            Vec2::new(120.0, 80.0),
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(20.0, 20.0),
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        assert_eq!(scene.focused_widget(), Some(probe_id));
        assert_eq!(down.cursor_icon, Some(CursorIcon::Default));
        assert_eq!(down.clipboard_text.as_deref(), Some("copied"));
        assert_eq!(layout_count.get(), 2);
        assert_eq!(
            down.actions,
            vec![
                UiAction::new(probe_id, UiActionKind::Custom)
                    .with_value(UiActionValue::Text("pointer-down".into()))
            ]
        );

        let moved = scene.update(
            Vec2::new(120.0, 80.0),
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(100.0, 70.0),
                    pressed: true,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        assert!(moved.mesh_changed);

        scene.update(
            Vec2::new(120.0, 80.0),
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(100.0, 70.0),
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );
        assert_eq!(
            *pointer_events.borrow(),
            vec![
                PointerEventKind::Enter,
                PointerEventKind::Down,
                PointerEventKind::Move,
                PointerEventKind::Leave,
                PointerEventKind::Move,
                PointerEventKind::Up,
            ]
        );
        assert!(scene.pointer_capture.is_none());
    }

    #[test]
    fn missing_pointer_cancels_capture_before_clearing_the_path() {
        let pointer_events = Rc::new(RefCell::new(Vec::new()));
        let probe = EventOutputProbe {
            leaf: TestLeaf::new(),
            pointer_events: pointer_events.clone(),
            layout_count: Rc::new(Cell::new(0)),
        };
        let mut root = Panel::new();
        root.set_padding(0.0);
        root.push(probe);
        let mut scene = UiScene::new(root);
        scene.update(Vec2::new(120.0, 80.0), UiInput::default());

        scene.update(
            Vec2::new(120.0, 80.0),
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(20.0, 20.0),
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        scene.update(Vec2::new(120.0, 80.0), UiInput::default());

        assert!(pointer_events.borrow().contains(&PointerEventKind::Cancel));
        assert!(scene.pointer_capture.is_none());
    }

    struct CountingContainer {
        id: WidgetId,
        child: WidgetRef,
        bounds: Rect,
        layout_count: Rc<Cell<usize>>,
        dirty: bool,
    }

    impl CountingContainer {
        fn new(child: WidgetRef, layout_count: Rc<Cell<usize>>) -> Self {
            Self {
                id: Uuid::new_v4(),
                child,
                bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
                layout_count,
                dirty: true,
            }
        }
    }

    impl Widget for CountingContainer {
        fn id(&self) -> WidgetId {
            self.id
        }

        fn preferred_size(&self) -> Vec2 {
            self.child.preferred_size()
        }

        fn layout(&mut self, origin: Vec2, max_size: Vec2) {
            self.layout_count.set(self.layout_count.get() + 1);
            self.bounds = Rect::from_min_max(origin, origin + max_size);
            self.child.layout(origin, max_size);
            self.dirty = false;
        }

        fn bounds(&self) -> Rect {
            self.bounds
        }

        fn render(&self, renderer: &mut Renderer) {
            self.child.render(renderer);
        }

        fn is_dirty(&self) -> bool {
            self.dirty || self.child.is_dirty()
        }

        fn invalidation(&self) -> WidgetInvalidation {
            if self.dirty {
                WidgetInvalidation::Layout
            } else {
                WidgetInvalidation::Clean
            }
        }

        fn mark_clean(&mut self) {
            self.dirty = false;
            self.child.mark_clean();
        }

        fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
            visitor(self.child.as_ref());
        }

        fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
            visitor(self.child.as_mut());
        }

        fn as_any(&self) -> &dyn std::any::Any {
            self
        }

        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
    }

    #[test]
    fn select_popup_uses_scene_overlay_hit_path() {
        let mut select = Select::new(vec!["Desktop".into(), "Web".into()]);
        select.set_open(true);
        let id = select.id();
        let mut root = Panel::new();
        root.push(select);
        let mut scene = UiScene::new(root);
        scene.render(Vec2::new(320.0, 240.0));
        let popup = scene
            .widget(id)
            .and_then(|widget| widget.as_any().downcast_ref::<Select>())
            .and_then(Select::popup_bounds)
            .unwrap();
        let point = (popup.min + popup.max) * 0.5;
        let path = blocking_overlay_path(scene.root(), point).unwrap();
        assert!(path.contains(&id));
        let outside_path = blocking_overlay_path(scene.root(), Vec2::new(300.0, 20.0)).unwrap();
        assert!(outside_path.contains(&id));
    }

    #[test]
    fn color_picker_popup_uses_scene_overlay_hit_path() {
        let mut picker = ColorPicker::new();
        picker.set_open(true);
        let id = picker.id();
        let mut root = Panel::new();
        root.push(picker);
        let mut scene = UiScene::new(root);
        scene.render(Vec2::new(420.0, 420.0));
        let popup = scene
            .widget(id)
            .and_then(|widget| widget.as_any().downcast_ref::<ColorPicker>())
            .and_then(ColorPicker::popup_bounds)
            .unwrap();
        let point = (popup.min + popup.max) * 0.5;
        let path = blocking_overlay_path(scene.root(), point).unwrap();
        assert!(path.contains(&id));
        let outside_path = blocking_overlay_path(scene.root(), Vec2::new(400.0, 20.0)).unwrap();
        assert!(outside_path.contains(&id));
    }

    #[test]
    fn semantic_input_events_follow_focus_path_with_lossless_payloads() {
        let events = Rc::new(RefCell::new(Vec::new()));
        let prepared_viewport = Rc::new(RefCell::new(None));
        let probe = EventProbe::new(events.clone(), prepared_viewport.clone());
        let probe_id = probe.id();
        let mut root = Panel::new();
        root.push(probe);
        let mut scene = UiScene::new(root);
        scene.request_focus(probe_id);

        scene.update(
            Vec2::new(320.0, 180.0),
            UiInput {
                activate: true,
                text_edit: Some(TextEditState {
                    insert: Some("文".to_owned()),
                    backspace: 2,
                    select_all: true,
                    submit: true,
                    preedit: Some("拼".to_owned()),
                    preedit_cursor: Some((0, 1)),
                    paste: Some("贴".to_owned()),
                    ..TextEditState::default()
                }),
                modifiers: UiModifiers {
                    command: true,
                    ..UiModifiers::default()
                },
                ..UiInput::default()
            },
        );

        let events = events.borrow();
        assert!(events.iter().any(|event| matches!(
            &event.kind,
            UiEventKind::Focus(UiFocusEvent {
                kind: UiFocusEventKind::In,
                origin: FocusOrigin::Programmatic,
            })
        )));
        assert!(events.iter().any(|event| matches!(
            &event.kind,
            UiEventKind::Key(UiKeyEvent {
                key: UiKey::Enter,
                repeat_count: 1,
                modifiers: UiModifiers { command: true, .. },
            })
        )));
        assert!(events.iter().any(|event| matches!(
            &event.kind,
            UiEventKind::Key(UiKeyEvent {
                key: UiKey::Backspace,
                repeat_count: 2,
                ..
            })
        )));
        assert!(events.iter().any(|event| matches!(
            &event.kind,
            UiEventKind::Command(UiCommandEvent {
                command: UiCommand::Paste,
                text: Some(text),
            }) if text == "贴"
        )));
        assert!(events.iter().any(|event| matches!(
            &event.kind,
            UiEventKind::Text(UiTextEvent { text }) if text == "文"
        )));
        assert!(events.iter().any(|event| matches!(
            &event.kind,
            UiEventKind::Ime(UiImeEvent {
                preedit,
                cursor: Some((0, 1)),
            }) if preedit == "拼"
        )));
        assert_eq!(
            *prepared_viewport.borrow(),
            Some(Rect::from_min_max(Vec2::ZERO, Vec2::new(320.0, 180.0)))
        );
    }

    #[test]
    fn scene_lookup_reaches_inactive_tab_pages_without_exposing_them_to_focus() {
        let visible = TestLeaf::new();
        let hidden = TestLeaf::new();
        let hidden_id = hidden.id();
        let mut tabs = TabView::new();
        tabs.push_page(TabPage::new("Visible", visible));
        tabs.push_page(TabPage::new("Hidden", hidden));
        let mut root = Panel::new();
        root.push(tabs);
        let mut scene = UiScene::new(root);

        assert_eq!(scene.widget(hidden_id).map(Widget::id), Some(hidden_id));
        assert_eq!(
            scene.widget_mut(hidden_id).map(|widget| widget.id()),
            Some(hidden_id)
        );
        scene.request_focus(hidden_id);
        scene.update(Vec2::new(320.0, 180.0), UiInput::default());
        assert_ne!(scene.focused_widget(), Some(hidden_id));
    }

    #[test]
    fn stopped_wheel_event_prevents_widget_scroll_fallback() {
        let scroll_calls = Rc::new(Cell::new(0));
        let blocker = WheelBlocker {
            leaf: TestLeaf::new(),
            scroll_calls: scroll_calls.clone(),
        };
        let blocker_id = blocker.id();
        let mut root = Panel::new();
        root.set_padding(0.0);
        root.push(blocker);
        let mut scene = UiScene::new(root);

        let frame = scene.update(
            Vec2::new(160.0, 100.0),
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(20.0, 20.0),
                    ..PointerState::default()
                }),
                scroll_delta: Vec2::new(0.0, 24.0),
                ..UiInput::default()
            },
        );

        assert_eq!(scroll_calls.get(), 0);
        assert!(frame.ui_events.iter().any(|record| {
            record.widget == blocker_id
                && record.phase == UiEventPhase::Target
                && record.propagation_stopped
                && matches!(&record.event.kind, UiEventKind::Wheel(_))
        }));
    }

    struct EventProbe {
        leaf: TestLeaf,
        events: Rc<RefCell<Vec<UiEvent>>>,
        prepared_viewport: Rc<RefCell<Option<Rect>>>,
    }

    impl EventProbe {
        fn new(
            events: Rc<RefCell<Vec<UiEvent>>>,
            prepared_viewport: Rc<RefCell<Option<Rect>>>,
        ) -> Self {
            Self {
                leaf: TestLeaf::new(),
                events,
                prepared_viewport,
            }
        }
    }

    impl Widget for EventProbe {
        fn id(&self) -> WidgetId {
            self.leaf.id()
        }

        fn preferred_size(&self) -> Vec2 {
            self.leaf.preferred_size()
        }

        fn layout(&mut self, origin: Vec2, max_size: Vec2) {
            self.leaf.layout(origin, max_size);
        }

        fn bounds(&self) -> Rect {
            self.leaf.bounds()
        }

        fn render(&self, renderer: &mut Renderer) {
            self.leaf.render(renderer);
        }

        fn is_dirty(&self) -> bool {
            self.leaf.is_dirty()
        }

        fn mark_clean(&mut self) {
            self.leaf.mark_clean();
        }

        fn is_focusable(&self) -> bool {
            true
        }

        fn prepare_overlay(&mut self, viewport: Rect) {
            *self.prepared_viewport.borrow_mut() = Some(viewport);
        }

        fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
            if ctx.phase() == UiEventPhase::Target {
                self.events.borrow_mut().push(event.clone());
            }
        }

        fn as_any(&self) -> &dyn std::any::Any {
            self
        }

        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
    }

    struct WheelBlocker {
        leaf: TestLeaf,
        scroll_calls: Rc<Cell<usize>>,
    }

    impl Widget for WheelBlocker {
        fn id(&self) -> WidgetId {
            self.leaf.id()
        }

        fn preferred_size(&self) -> Vec2 {
            self.leaf.preferred_size()
        }

        fn layout(&mut self, origin: Vec2, max_size: Vec2) {
            self.leaf.layout(origin, max_size);
        }

        fn bounds(&self) -> Rect {
            self.leaf.bounds()
        }

        fn render(&self, renderer: &mut Renderer) {
            self.leaf.render(renderer);
        }

        fn is_dirty(&self) -> bool {
            self.leaf.is_dirty()
        }

        fn mark_clean(&mut self) {
            self.leaf.mark_clean();
        }

        fn handle_scroll(&mut self, _delta: Vec2) -> bool {
            self.scroll_calls.set(self.scroll_calls.get() + 1);
            true
        }

        fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
            if ctx.phase() == UiEventPhase::Target && matches!(&event.kind, UiEventKind::Wheel(_)) {
                ctx.stop_propagation();
            }
        }

        fn as_any(&self) -> &dyn std::any::Any {
            self
        }

        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
    }

    struct Interceptor {
        panel: Panel,
        stop_phase: Option<UiEventPhase>,
    }

    impl Interceptor {
        fn new(stop_phase: Option<UiEventPhase>) -> Self {
            let mut panel = Panel::new();
            panel.set_padding(0.0);
            panel.set_spacing(0.0);
            Self { panel, stop_phase }
        }

        fn id(&self) -> WidgetId {
            self.panel.id()
        }

        fn push_child(&mut self, child: WidgetRef) -> WidgetId {
            self.panel.add_child(child)
        }
    }

    impl Widget for Interceptor {
        fn id(&self) -> WidgetId {
            self.panel.id()
        }

        fn preferred_size(&self) -> Vec2 {
            self.panel.preferred_size()
        }

        fn layout(&mut self, origin: Vec2, max_size: Vec2) {
            self.panel.layout(origin, max_size);
        }

        fn bounds(&self) -> Rect {
            self.panel.bounds()
        }

        fn render(&self, renderer: &mut Renderer) {
            self.panel.render(renderer);
        }

        fn is_dirty(&self) -> bool {
            self.panel.is_dirty()
        }

        fn mark_clean(&mut self) {
            self.panel.mark_clean();
        }

        fn invalidation(&self) -> WidgetInvalidation {
            self.panel.invalidation()
        }

        fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
            self.panel.visit_children(visitor);
        }

        fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
            self.panel.visit_children_mut(visitor);
        }

        fn as_any(&self) -> &dyn std::any::Any {
            self.panel.as_any()
        }

        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self.panel.as_any_mut()
        }

        fn handle_event(&mut self, ctx: &mut EventContext<'_>, _event: &UiEvent) {
            if Some(ctx.phase()) == self.stop_phase {
                ctx.stop_propagation();
            }
        }
    }
}
