//! Widget 树场景与事件分发中心。
//!
//! 场景保存根节点、字体/图片资源和焦点状态；每帧先更新交互，再按需布局、
//! 生成网格，并把各类控件事件汇总到 `UiFrame`。

use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use math::{GlyphQuad, Rect, UiMesh, UiMeshBuilder, Vec2};

use super::button::{Button, ButtonEvent};
use super::checkbox::{Checkbox, CheckboxEvent};
use super::collapse::{Collapse, CollapseEvent};
use super::color_picker::{ColorPicker, ColorPickerEvent, render_color_picker_popup};
use super::context_menu::{ContextMenu, ContextMenuEvent};
use super::cursor::CursorIcon;
use super::date_picker::{DatePicker, DatePickerEvent, render_date_picker_popup};
use super::dropdown::{Dropdown, DropdownEvent};
use super::frame_container::FrameContainer;
use super::input_number::{InputNumber, InputNumberEvent};
use super::inspector::{Inspector, InspectorResponse};
use super::list::{ListView, ListViewEvent};
use super::menu::{Menu, MenuEvent};
use super::message::{Message, MessageEvent};
use super::modal::{Modal, ModalEvent};
use super::popconfirm::{Popconfirm, PopconfirmEvent};
use super::popover::{Popover, PopoverEvent};
use super::radio_button::{RadioButton, RadioButtonEvent};
use super::retainer::RetainerPanel;
use super::scroll_view::ScrollView;
use super::segmented::{SegmentedControl, SegmentedEvent};
use super::select::{Select, SelectEvent, render_select_popup};
use super::slider::{Slider, SliderResponse};
use super::switch::{Switch, SwitchEvent};
use super::tab::{TabEvent, TabView};
use super::text_input::{TextInput, TextInputEvent};
use super::time_picker::{TimePicker, TimePickerEvent, render_time_picker_popup};
use super::tree::{TreeView, TreeViewEvent};
use super::widget::{
    EventContext, PointerEvent, PointerEventKind, PointerState, TextEditState, UiEvent,
    UiEventKind, UiEventPhase, Widget, WidgetId, WidgetInteraction, WidgetInvalidation,
};
use super::window::{Window, WindowEvent};
use crate::export::UiMeshSnapshot;
use crate::font::{FontAtlas, SharedFontAtlas};
use crate::image::{SharedImageAtlas, UiTextureAtlas};
use crate::layout::{
    Canvas, DockPanel, GridPanel, HBox, Panel, SizeBox, UniformGridPanel, VBox, WrapBox,
};
use crate::motion::MotionTheme;
use crate::renderer::Renderer;
use crate::style::Theme;

/// UI 场景：保存根节点和共享字体图集，负责驱动布局与绘制
pub struct UiScene {
    root: Panel,
    font: SharedFontAtlas,
    images: SharedImageAtlas,
    focused: Option<WidgetId>,
    focus_visible: bool,
    pending_focus_traversal: i8,
    pending_focus_request: Option<WidgetId>,
    cached_mesh: UiMesh,
    dirty: bool,
    last_size: Option<Vec2>,
    last_pointer_position: Option<Vec2>,
    pointer_capture: Option<Vec<WidgetId>>,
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
    /// 当前指针所在的最上层 Dropdown，仅供场景内部阻止事件穿透。
    dropdown_overlay_owner: Option<WidgetId>,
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
    motion_delta_seconds: f32,
    motion_theme: MotionTheme,
    post_interaction_layout: bool,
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
            focused: None,
            focus_visible: false,
            pending_focus_traversal: 0,
            pending_focus_request: None,
            cached_mesh: UiMesh::default(),
            dirty: true,
            last_size: None,
            last_pointer_position: None,
            pointer_capture: None,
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
        self.pending_focus_traversal = self.pending_focus_traversal.saturating_add(1);
    }

    /// Queues one reverse keyboard-focus step for the next scene update.
    pub fn request_focus_previous(&mut self) {
        self.pending_focus_traversal = self.pending_focus_traversal.saturating_sub(1);
    }

    /// Requests focus for one stable widget on the next scene update.
    /// Invalid or non-focusable targets are ignored.
    pub fn request_focus(&mut self, widget: WidgetId) {
        self.pending_focus_request = Some(widget);
    }

    pub fn focused_widget(&self) -> Option<WidgetId> {
        self.focused
    }

    pub fn is_focus_visible(&self) -> bool {
        self.focus_visible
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

    /// 根据控件 ID 查找不可变引用。
    pub fn widget(&self, id: WidgetId) -> Option<&dyn Widget> {
        let root: &dyn Widget = self.root();
        find_widget(root, id)
    }

    /// 根据控件 ID 查找可变引用。
    pub fn widget_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        let root: &mut dyn Widget = &mut self.root;
        find_widget_mut(root, id)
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
            self.root.layout(Vec2::new(0.0, 0.0), size);
            prepare_dropdown_overlays(&mut self.root, Rect::from_min_max(Vec2::ZERO, size));
            self.dirty = true;
        }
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
            self.root.layout(Vec2::ZERO, size);
            prepare_dropdown_overlays(&mut self.root, Rect::from_min_max(Vec2::ZERO, size));
            self.last_size = Some(size);
        }

        let mut font = self.font.borrow_mut();
        let images = self.images.borrow();
        let mut renderer = Renderer::new_with_widget_capture(&mut font, Some(&*images));
        renderer.push_clip(Rect::from_min_max(Vec2::ZERO, size));
        renderer.render_widget(&self.root);
        renderer.pop_clip();

        visit_dropdowns(&self.root, &mut |dropdown| {
            renderer.render_widget_part(dropdown, |renderer| dropdown.render_popup(renderer));
        });
        visit_selects(&self.root, &mut |select| {
            renderer.render_widget_part(select, |renderer| render_select_popup(select, renderer));
        });
        visit_color_pickers(&self.root, &mut |picker| {
            renderer.render_widget_part(picker, |renderer| {
                render_color_picker_popup(picker, renderer)
            });
        });
        visit_time_pickers(&self.root, &mut |picker| {
            renderer.render_widget_part(picker, |renderer| {
                render_time_picker_popup(picker, renderer)
            });
        });
        visit_date_pickers(&self.root, &mut |picker| {
            renderer.render_widget_part(picker, |renderer| {
                render_date_picker_popup(picker, renderer)
            });
        });
        visit_windows(&self.root, &mut |window| {
            renderer.render_widget_part(window, |renderer| renderer.render_widget(window));
        });
        visit_popovers(&self.root, &mut |popover| {
            renderer.render_widget_part(popover, |renderer| renderer.render_widget(popover));
        });
        visit_popconfirms(&self.root, &mut |popconfirm| {
            renderer.render_widget_part(popconfirm, |renderer| renderer.render_widget(popconfirm));
        });
        visit_context_menus(&self.root, &mut |menu| {
            renderer.render_widget_part(menu, |renderer| renderer.render_widget(menu));
        });
        visit_modals(&self.root, &mut |modal| {
            renderer.render_widget_part(modal, |renderer| renderer.render_widget(modal));
        });
        visit_messages(&self.root, &mut |message| {
            renderer.render_widget_part(message, |renderer| message.render_overlay(renderer));
        });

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
            self.root.layout(Vec2::new(0.0, 0.0), size);
            prepare_dropdown_overlays(&mut self.root, Rect::from_min_max(Vec2::ZERO, size));
            self.dirty = true;
        }
        let mut layout_elapsed = layout_started.elapsed();
        let interaction_started = Instant::now();

        if let Some(focused) = self.focused
            && !widget_exists(self.root(), focused)
        {
            self.focused = None;
            self.focus_visible = false;
            self.dirty = true;
        }

        let blocking_overlay_path = input
            .pointer
            .and_then(|pointer| blocking_overlay_path(self.root(), pointer.position))
            .unwrap_or_default();

        if input.pointer_pressed {
            if !blocking_overlay_path.is_empty() {
                self.focused = blocking_overlay_path
                    .iter()
                    .rev()
                    .copied()
                    .find(|id| widget_is_focusable(self.root(), *id));
            } else {
                if let Some(pointer) = input.pointer {
                    self.focused = hit_test_focusable_widget(self.root(), pointer.position);
                } else {
                    self.focused = None;
                }
                self.focus_visible = false;
                self.dirty = true;
            }
        }

        if self.pending_focus_traversal != 0 {
            let direction = self.pending_focus_traversal.signum();
            for _ in 0..self.pending_focus_traversal.unsigned_abs() {
                self.focused = navigate_focus(self.root(), self.focused, direction);
            }
            self.pending_focus_traversal = 0;
            self.focus_visible = self.focused.is_some();
            self.dirty = true;
        }

        if let Some(requested) = self.pending_focus_request.take()
            && self
                .widget(requested)
                .is_some_and(|widget| widget.is_focusable())
        {
            self.focused = Some(requested);
            self.focus_visible = false;
            self.dirty = true;
        }

        let mut frame = UiFrame {
            dropdown_overlay_owner: input
                .pointer
                .and_then(|pointer| dropdown_overlay_at(self.root(), pointer.position)),
            blocking_overlay_path,
            motion_delta_seconds: input.delta_seconds,
            motion_theme: self.theme.motion,
            ..UiFrame::default()
        };
        let mut focus_request = None;
        let focused_id = self.focused;
        let focus_visible = self.focus_visible;

        if let Some(pointer) = input.pointer {
            if input.pointer_pressed {
                // 按下时记录命中路径；抬起和移动优先复用该路径，实现指针捕获。
                let path = if frame.blocking_overlay_path.is_empty() {
                    pointer_event_path(self.root(), pointer.position)
                } else {
                    frame.blocking_overlay_path.clone()
                };
                dispatch_pointer_event_on_path(
                    self.root_mut(),
                    pointer,
                    PointerEventKind::Down,
                    &path,
                    &mut frame,
                );
                self.pointer_capture = Some(path);
            }
            if pointer.released {
                let path = self
                    .pointer_capture
                    .take()
                    .unwrap_or_else(|| pointer_event_path(self.root(), pointer.position));
                dispatch_pointer_event_on_path(
                    self.root_mut(),
                    pointer,
                    PointerEventKind::Up,
                    &path,
                    &mut frame,
                );
            }

            let moved = self
                .last_pointer_position
                .map(|last| last.x != pointer.position.x || last.y != pointer.position.y)
                .unwrap_or(true);
            if moved {
                let path = self.pointer_capture.clone().unwrap_or_else(|| {
                    if frame.blocking_overlay_path.is_empty() {
                        pointer_event_path(self.root(), pointer.position)
                    } else {
                        frame.blocking_overlay_path.clone()
                    }
                });
                dispatch_pointer_event_on_path(
                    self.root_mut(),
                    pointer,
                    PointerEventKind::Move,
                    &path,
                    &mut frame,
                );
            }
            self.last_pointer_position = Some(pointer.position);
        } else {
            self.last_pointer_position = None;
            if !input.pointer_pressed {
                self.pointer_capture = None;
            }
        }

        if input.scroll_delta.length_squared() > f32::EPSILON {
            let position = input
                .pointer
                .map(|pointer| pointer.position)
                .or(self.last_pointer_position);
            if let Some(position) = position {
                scroll_at_position(self.root_mut(), position, input.scroll_delta);
            }
        }

        let mut cursor_icon = None;
        update_widget_interactions(
            self.root_mut(),
            input.pointer,
            focused_id,
            focus_visible,
            input.activate,
            input.text_edit.as_ref(),
            &mut frame,
            &mut focus_request,
            &mut cursor_icon,
        );
        frame.animations_active = tree_needs_frame(self.root());

        if let Some(requested) = focus_request {
            self.focused = Some(requested);
            self.focus_visible = false;
            self.dirty = true;
        }

        // 交互或动画可能改变首选尺寸。必须在清除失效标记之前提交这次布局，
        // 否则会出现视觉状态已结束、子树仍停留在上一帧矩形的情况。
        let post_interaction_layout_started = Instant::now();
        if frame.post_interaction_layout {
            self.root.layout(Vec2::new(0.0, 0.0), size);
            prepare_dropdown_overlays(&mut self.root, Rect::from_min_max(Vec2::ZERO, size));
            self.dirty = true;
        }
        layout_elapsed += post_interaction_layout_started.elapsed();

        frame.cursor_icon = cursor_icon;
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
        let viewport_clipped = self.last_size.is_some();
        if let Some(size) = self.last_size {
            renderer.push_clip(Rect::from_min_max(Vec2::ZERO, size));
        }
        renderer.render_widget(&self.root);
        if viewport_clipped {
            renderer.pop_clip();
        }
        let popup_capture = renderer.begin_capture();
        let mut popup_bounds = Vec::new();
        render_dropdown_overlays(&self.root, &mut renderer, &mut popup_bounds);
        render_select_overlays(&self.root, &mut renderer, &mut popup_bounds);
        render_color_picker_overlays(&self.root, &mut renderer, &mut popup_bounds);
        render_time_picker_overlays(&self.root, &mut renderer, &mut popup_bounds);
        render_date_picker_overlays(&self.root, &mut renderer, &mut popup_bounds);
        let popup_mesh = renderer.end_capture(popup_capture);

        let window_capture = renderer.begin_capture();
        let mut window_bounds = Vec::new();
        render_window_overlays(&self.root, &mut renderer, &mut window_bounds);
        let window_mesh = renderer.end_capture(window_capture);

        let transient_capture = renderer.begin_capture();
        let mut transient_bounds = Vec::new();
        render_popover_overlays(&self.root, &mut renderer, &mut transient_bounds);
        render_popconfirm_overlays(&self.root, &mut renderer, &mut transient_bounds);
        render_context_menu_overlays(&self.root, &mut renderer, &mut transient_bounds);
        let transient_mesh = renderer.end_capture(transient_capture);

        let modal_capture = renderer.begin_capture();
        let mut modal_bounds = Vec::new();
        render_modal_overlays(&self.root, &mut renderer, &mut modal_bounds);
        let modal_mesh = renderer.end_capture(modal_capture);

        let message_capture = renderer.begin_capture();
        let mut message_bounds = Vec::new();
        render_message_overlays(&self.root, &mut renderer, &mut message_bounds);
        let message_mesh = renderer.end_capture(message_capture);

        let mut mesh = renderer.into_mesh();
        // GPU 提交会把字形统一追加到普通几何之后。逐层合成时剔除被更高层覆盖的
        // 低层字形，保证 Popup、Window、Modal 和 Message 都形成真正的堆叠上下文。
        append_overlay_layer(&mut mesh, popup_mesh, &popup_bounds);
        append_overlay_layer(&mut mesh, window_mesh, &window_bounds);
        append_overlay_layer(&mut mesh, transient_mesh, &transient_bounds);
        append_overlay_layer(&mut mesh, modal_mesh, &modal_bounds);
        append_overlay_layer(&mut mesh, message_mesh, &message_bounds);
        self.root.mark_clean();
        self.cached_mesh = mesh.clone();
        self.dirty = false;
        mesh
    }

    fn focused_text_input_caret_position(&self) -> Option<Vec2> {
        let focused = self.focused?;
        let widget = self.widget(focused)?;
        widget
            .as_any()
            .downcast_ref::<TextInput>()
            .and_then(|input| input.caret_rect())
            .map(|rect| Vec2::new(rect.min.x, rect.max.y))
    }
}

/// 将根视口传给 Dropdown。布局控件只会把触发器本身的尺寸传入 `layout`，
/// 弹出层的防溢出计算必须使用场景的真实可用区域。
fn prepare_dropdown_overlays(widget: &mut dyn Widget, viewport: Rect) {
    if let Some(dropdown) = widget.as_any_mut().downcast_mut::<Dropdown>() {
        dropdown.set_available_bounds(viewport);
        return;
    }
    if let Some(message) = widget.as_any_mut().downcast_mut::<Message>() {
        message.set_available_bounds(viewport);
        return;
    }
    if let Some(select) = widget.as_any_mut().downcast_mut::<Select>() {
        select.set_available_bounds(viewport);
        return;
    }
    if let Some(picker) = widget.as_any_mut().downcast_mut::<ColorPicker>() {
        picker.set_available_bounds(viewport);
        return;
    }

    widget.visit_children_mut(&mut |child| prepare_dropdown_overlays(child, viewport));
}

fn render_select_overlays(
    widget: &dyn Widget,
    renderer: &mut Renderer<'_>,
    overlay_bounds: &mut Vec<Rect>,
) {
    visit_selects(widget, &mut |select| {
        if let Some(bounds) = select.popup_bounds() {
            overlay_bounds.push(bounds);
            render_select_popup(select, renderer);
        }
    });
}

fn render_color_picker_overlays(
    widget: &dyn Widget,
    renderer: &mut Renderer<'_>,
    overlay_bounds: &mut Vec<Rect>,
) {
    visit_color_pickers(widget, &mut |picker| {
        if let Some(bounds) = picker.popup_bounds() {
            overlay_bounds.push(bounds);
            render_color_picker_popup(picker, renderer);
        }
    });
}

/// Dropdown 的浮层最后绘制，脱离 Panel/Canvas 的裁剪和普通兄弟节点的覆盖。
fn render_dropdown_overlays(
    widget: &dyn Widget,
    renderer: &mut Renderer<'_>,
    overlay_bounds: &mut Vec<Rect>,
) {
    visit_dropdowns(widget, &mut |dropdown| {
        if let Some(bounds) = dropdown.popup_bounds() {
            overlay_bounds.push(bounds);
        }
        dropdown.render_popup(renderer);
    });
}

/// TimePicker 的浮层需要脱离行容器的裁剪，避免弹出面板被输入行截断。
fn render_time_picker_overlays(
    widget: &dyn Widget,
    renderer: &mut Renderer<'_>,
    overlay_bounds: &mut Vec<Rect>,
) {
    visit_time_pickers(widget, &mut |picker| {
        if let Some(bounds) = picker.popup_bounds() {
            overlay_bounds.push(bounds);
            render_time_picker_popup(picker, renderer);
        }
    });
}

/// DatePicker 的浮层需要脱离行容器的裁剪，避免日历面板被输入行截断。
fn render_date_picker_overlays(
    widget: &dyn Widget,
    renderer: &mut Renderer<'_>,
    overlay_bounds: &mut Vec<Rect>,
) {
    visit_date_pickers(widget, &mut |picker| {
        if let Some(bounds) = picker.popup_bounds() {
            overlay_bounds.push(bounds);
            render_date_picker_popup(picker, renderer);
        }
    });
}

/// 浮动 Window 位于普通内容和普通下拉层之上，避免底层 Popup 穿过窗口表面。
fn render_window_overlays(
    widget: &dyn Widget,
    renderer: &mut Renderer<'_>,
    overlay_bounds: &mut Vec<Rect>,
) {
    visit_windows(widget, &mut |window| {
        if window.is_open() {
            overlay_bounds.push(window.bounds());
            renderer.render_widget(window);
        }
    });
}

fn render_popover_overlays(
    widget: &dyn Widget,
    renderer: &mut Renderer<'_>,
    overlay_bounds: &mut Vec<Rect>,
) {
    visit_popovers(widget, &mut |popover| {
        if popover.is_visible() {
            overlay_bounds.push(popover.bounds());
            renderer.render_widget(popover);
        }
    });
}

fn render_popconfirm_overlays(
    widget: &dyn Widget,
    renderer: &mut Renderer<'_>,
    overlay_bounds: &mut Vec<Rect>,
) {
    visit_popconfirms(widget, &mut |popconfirm| {
        if popconfirm.is_visible() {
            overlay_bounds.push(popconfirm.bounds());
            renderer.render_widget(popconfirm);
        }
    });
}

fn render_context_menu_overlays(
    widget: &dyn Widget,
    renderer: &mut Renderer<'_>,
    overlay_bounds: &mut Vec<Rect>,
) {
    visit_context_menus(widget, &mut |menu| {
        if menu.is_visible() {
            overlay_bounds.push(menu.bounds());
            renderer.render_widget(menu);
        }
    });
}

fn render_modal_overlays(
    widget: &dyn Widget,
    renderer: &mut Renderer<'_>,
    overlay_bounds: &mut Vec<Rect>,
) {
    visit_modals(widget, &mut |modal| {
        if modal.is_visible() {
            overlay_bounds.push(modal.bounds());
            renderer.render_widget(modal);
        }
    });
}

/// Message 宿主最后绘制为屏幕级顶部浮层，不参与普通容器裁剪。
fn render_message_overlays(
    widget: &dyn Widget,
    renderer: &mut Renderer<'_>,
    overlay_bounds: &mut Vec<Rect>,
) {
    visit_messages(widget, &mut |message| {
        if let Some(bounds) = message.overlay_bounds() {
            overlay_bounds.push(bounds);
            message.render_overlay(renderer);
        }
    });
}

fn dropdown_overlay_at(widget: &dyn Widget, position: Vec2) -> Option<WidgetId> {
    let mut owner = None;
    // 遍历顺序与 Overlay 绘制顺序一致；后遇到的浮层位于更上方。
    visit_dropdowns(widget, &mut |dropdown| {
        if dropdown
            .popup_bounds()
            .is_some_and(|bounds| rect_contains(bounds, position))
        {
            owner = Some(dropdown.id());
        }
    });
    owner
}

fn message_overlay_at(widget: &dyn Widget, position: Vec2) -> Option<WidgetId> {
    let mut owner = None;
    visit_messages(widget, &mut |message| {
        if message.hit_test(position) {
            owner = Some(message.id());
        }
    });
    owner
}

/// Returns the path to the highest visible overlay at `position`.
///
/// Transient overlays remain blocking while visible so an outside click closes the overlay
/// without activating a control underneath it. Floating windows only block inside their bounds.
fn blocking_overlay_path(widget: &dyn Widget, position: Vec2) -> Option<Vec<WidgetId>> {
    let mut owner = dropdown_overlay_at(widget, position);

    visit_selects(widget, &mut |select| {
        if select.is_open() {
            owner = Some(select.id());
        }
    });
    visit_color_pickers(widget, &mut |picker| {
        if picker.is_popup_visible() {
            owner = Some(picker.id());
        }
    });

    visit_time_pickers(widget, &mut |picker| {
        if picker
            .popup_bounds()
            .is_some_and(|bounds| rect_contains(bounds, position))
        {
            owner = Some(picker.id());
        }
    });
    visit_date_pickers(widget, &mut |picker| {
        if picker
            .popup_bounds()
            .is_some_and(|bounds| rect_contains(bounds, position))
        {
            owner = Some(picker.id());
        }
    });
    visit_windows(widget, &mut |window| {
        if window.is_open() && rect_contains(window.bounds(), position) {
            owner = Some(window.id());
        }
    });
    visit_popovers(widget, &mut |popover| {
        if popover.is_visible() {
            owner = Some(popover.id());
        }
    });
    visit_popconfirms(widget, &mut |popconfirm| {
        if popconfirm.is_visible() {
            owner = Some(popconfirm.id());
        }
    });
    visit_context_menus(widget, &mut |menu| {
        if menu.is_visible() {
            owner = Some(menu.id());
        }
    });
    visit_modals(widget, &mut |modal| {
        if modal.is_visible() {
            owner = Some(modal.id());
        }
    });
    if let Some(message) = message_overlay_at(widget, position) {
        owner = Some(message);
    }

    let owner = owner?;
    let hit_path = pointer_event_path(widget, position);
    if hit_path.contains(&owner) {
        Some(hit_path)
    } else {
        widget_path(widget, owner)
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

fn visit_dropdowns(widget: &dyn Widget, visitor: &mut dyn FnMut(&Dropdown)) {
    if let Some(dropdown) = widget.as_any().downcast_ref::<Dropdown>() {
        visitor(dropdown);
        return;
    }

    widget.visit_children(&mut |child| visit_dropdowns(child, visitor));
}

fn visit_selects(widget: &dyn Widget, visitor: &mut dyn FnMut(&Select)) {
    if let Some(select) = widget.as_any().downcast_ref::<Select>() {
        visitor(select);
        return;
    }
    widget.visit_children(&mut |child| visit_selects(child, visitor));
}

fn visit_color_pickers(widget: &dyn Widget, visitor: &mut dyn FnMut(&ColorPicker)) {
    if let Some(picker) = widget.as_any().downcast_ref::<ColorPicker>() {
        visitor(picker);
        return;
    }
    widget.visit_children(&mut |child| visit_color_pickers(child, visitor));
}

fn visit_time_pickers(widget: &dyn Widget, visitor: &mut dyn FnMut(&TimePicker)) {
    if let Some(picker) = widget.as_any().downcast_ref::<TimePicker>() {
        visitor(picker);
        return;
    }

    widget.visit_children(&mut |child| visit_time_pickers(child, visitor));
}

fn visit_date_pickers(widget: &dyn Widget, visitor: &mut dyn FnMut(&DatePicker)) {
    if let Some(picker) = widget.as_any().downcast_ref::<DatePicker>() {
        visitor(picker);
        return;
    }

    widget.visit_children(&mut |child| visit_date_pickers(child, visitor));
}

fn visit_messages(widget: &dyn Widget, visitor: &mut dyn FnMut(&Message)) {
    if let Some(message) = widget.as_any().downcast_ref::<Message>() {
        visitor(message);
        return;
    }

    widget.visit_children(&mut |child| visit_messages(child, visitor));
}

fn visit_windows(widget: &dyn Widget, visitor: &mut dyn FnMut(&Window)) {
    if let Some(window) = widget.as_any().downcast_ref::<Window>() {
        visitor(window);
        return;
    }
    widget.visit_children(&mut |child| visit_windows(child, visitor));
}

fn visit_popovers(widget: &dyn Widget, visitor: &mut dyn FnMut(&Popover)) {
    if let Some(popover) = widget.as_any().downcast_ref::<Popover>() {
        visitor(popover);
        return;
    }
    widget.visit_children(&mut |child| visit_popovers(child, visitor));
}

fn visit_popconfirms(widget: &dyn Widget, visitor: &mut dyn FnMut(&Popconfirm)) {
    if let Some(popconfirm) = widget.as_any().downcast_ref::<Popconfirm>() {
        visitor(popconfirm);
        return;
    }
    widget.visit_children(&mut |child| visit_popconfirms(child, visitor));
}

fn visit_context_menus(widget: &dyn Widget, visitor: &mut dyn FnMut(&ContextMenu)) {
    if let Some(menu) = widget.as_any().downcast_ref::<ContextMenu>() {
        visitor(menu);
        return;
    }
    widget.visit_children(&mut |child| visit_context_menus(child, visitor));
}

fn visit_modals(widget: &dyn Widget, visitor: &mut dyn FnMut(&Modal)) {
    if let Some(modal) = widget.as_any().downcast_ref::<Modal>() {
        visitor(modal);
        return;
    }
    widget.visit_children(&mut |child| visit_modals(child, visitor));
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

fn glyph_intersects(glyph: GlyphQuad, bounds: Rect) -> bool {
    glyph.max.x > bounds.min.x
        && glyph.min.x < bounds.max.x
        && glyph.max.y > bounds.min.y
        && glyph.min.y < bounds.max.y
}

fn append_overlay_layer(base: &mut UiMesh, layer: UiMesh, bounds: &[Rect]) {
    if layer.is_empty() {
        return;
    }
    base.glyphs.retain(|glyph| {
        !bounds
            .iter()
            .any(|bounds| glyph_intersects(*glyph, *bounds))
    });
    let mut compositor = UiMeshBuilder::new();
    compositor.append_mesh(base);
    compositor.append_mesh(&layer);
    *base = compositor.finish();
}

// Keeping traversal state explicit makes recursive reborrowing predictable and
// avoids allocating a context object for every widget in the tree.
#[allow(clippy::too_many_arguments)]
fn update_widget_interactions(
    widget: &mut dyn Widget,
    pointer: Option<PointerState>,
    focused: Option<WidgetId>,
    focus_visible: bool,
    activate: bool,
    text_edit: Option<&TextEditState>,
    frame: &mut UiFrame,
    focus_request: &mut Option<WidgetId>,
    cursor_icon: &mut Option<CursorIcon>,
) {
    let widget_id = widget.id();
    let tree_pointer = pointer;
    let pointer = if frame.blocking_overlay_path.is_empty()
        || frame.blocking_overlay_path.contains(&widget_id)
    {
        pointer
    } else {
        None
    };
    let is_focused = focused == Some(widget_id);
    let is_focus_visible = is_focused && focus_visible;

    if let Some(collapse) = widget.as_any_mut().downcast_mut::<Collapse>() {
        if let Some(event) = collapse.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: None,
        }) {
            frame.collapse_events.push((widget_id, event));
        }
        frame.post_interaction_layout |=
            collapse.advance_motion(frame.motion_delta_seconds, frame.motion_theme);
    } else if let Some(button) = widget.as_any_mut().downcast_mut::<Button>() {
        let event = button.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: None,
        });
        if event != ButtonEvent::None {
            frame.button_events.push((widget_id, event));
        }
        button.advance_motion(frame.motion_delta_seconds, frame.motion_theme);
    } else if let Some(checkbox) = widget.as_any_mut().downcast_mut::<Checkbox>() {
        let event = checkbox.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: None,
        });
        if event != CheckboxEvent::None {
            frame.checkbox_events.push((widget_id, event));
        }
        checkbox.advance_motion(frame.motion_delta_seconds, frame.motion_theme);
    } else if let Some(slider) = widget.as_any_mut().downcast_mut::<Slider>() {
        let response = slider.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: None,
        });
        if response.changed || response.drag_started || response.drag_ended {
            frame.slider_events.push((widget_id, response));
        }
        slider.advance_motion(frame.motion_delta_seconds, frame.motion_theme);
    } else if let Some(radio) = widget.as_any_mut().downcast_mut::<RadioButton>() {
        let event = radio.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: None,
        });
        if event != RadioButtonEvent::None {
            frame.radio_button_events.push((widget_id, event));
        }
        radio.advance_motion(frame.motion_delta_seconds, frame.motion_theme);
    } else if let Some(segmented) = widget.as_any_mut().downcast_mut::<SegmentedControl>() {
        let event = segmented.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: None,
        });
        if !matches!(event, SegmentedEvent::None) {
            frame.segmented_events.push((widget_id, event));
        }
        segmented.advance_motion(frame.motion_delta_seconds, frame.motion_theme);
    } else if let Some(switch) = widget.as_any_mut().downcast_mut::<Switch>() {
        let event = switch.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: None,
        });
        if !matches!(event, SwitchEvent::None) {
            frame.switch_events.push((widget_id, event));
        }
        switch.advance_motion(frame.motion_delta_seconds, frame.motion_theme);
    } else if let Some(input_number) = widget.as_any_mut().downcast_mut::<InputNumber>() {
        let event = input_number.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: if is_focused { text_edit.cloned() } else { None },
        });
        if !matches!(event, InputNumberEvent::None) {
            frame.input_number_events.push((widget_id, event));
        }
        input_number.advance_motion(frame.motion_delta_seconds, frame.motion_theme);
    } else if let Some(select) = widget.as_any_mut().downcast_mut::<Select>() {
        let event = select.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: if is_focused { text_edit.cloned() } else { None },
        });
        if !matches!(event, SelectEvent::None) {
            frame.select_events.push((widget_id, event));
        }
    } else if let Some(popover) = widget.as_any_mut().downcast_mut::<Popover>() {
        let event = popover.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: None,
        });
        if !matches!(event, PopoverEvent::None) {
            frame.popover_events.push((widget_id, event));
        }
    } else if let Some(popconfirm) = widget.as_any_mut().downcast_mut::<Popconfirm>() {
        let event = popconfirm.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: None,
        });
        if !matches!(event, PopconfirmEvent::None) {
            frame.popconfirm_events.push((widget_id, event));
        }
    } else if let Some(message) = widget.as_any_mut().downcast_mut::<Message>() {
        for event in message.advance(frame.motion_delta_seconds) {
            if event != MessageEvent::None {
                frame.message_events.push((widget_id, event));
            }
        }
        for event in message.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: None,
        }) {
            if event != MessageEvent::None {
                frame.message_events.push((widget_id, event));
            }
        }
    } else if let Some(window) = widget.as_any_mut().downcast_mut::<Window>() {
        let event = window.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: None,
        });
        if !event.is_empty() {
            frame.window_events.push((widget_id, event));
        }
        if let Some(icon) = window.cursor_icon() {
            *cursor_icon = Some(icon);
        }
    } else if let Some(text_input) = widget.as_any_mut().downcast_mut::<TextInput>() {
        let event = text_input.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: if is_focused { text_edit.cloned() } else { None },
        });
        if event.changed || event.submitted || event.focus_requested {
            frame.text_input_events.push((widget_id, event));
        }
        if event.focus_requested {
            *focus_request = Some(widget_id);
        }
        text_input.advance_motion(frame.motion_delta_seconds, frame.motion_theme);
    } else if let Some(time_picker) = widget.as_any_mut().downcast_mut::<TimePicker>() {
        let event = time_picker.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: None,
        });
        if event != TimePickerEvent::None {
            frame.time_picker_events.push((widget_id, event));
        }
    } else if let Some(date_picker) = widget.as_any_mut().downcast_mut::<DatePicker>() {
        let event = date_picker.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: None,
        });
        if event != DatePickerEvent::None {
            frame.date_picker_events.push((widget_id, event));
        }
    } else if let Some(dropdown) = widget.as_any_mut().downcast_mut::<Dropdown>() {
        let dropdown_pointer = if frame.dropdown_overlay_owner.is_none()
            || frame.dropdown_overlay_owner == Some(widget_id)
        {
            pointer
        } else {
            None
        };
        let event = dropdown.update_interaction(WidgetInteraction {
            pointer: dropdown_pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: None,
        });
        if !event.is_empty() {
            frame.dropdown_events.push((widget_id, event));
        }
    } else if let Some(context_menu) = widget.as_any_mut().downcast_mut::<ContextMenu>() {
        if context_menu.is_visible() {
            let event = context_menu.update_interaction(WidgetInteraction {
                pointer,
                focus: is_focused,
                focus_visible: is_focus_visible,
                activate: activate && is_focused,
                text_edit: None,
            });
            if event.highlighted.is_some() || event.selected.is_some() || event.dismissed {
                frame.context_menu_events.push((widget_id, event));
            }
        }
    } else if let Some(color_picker) = widget.as_any_mut().downcast_mut::<ColorPicker>() {
        let event = color_picker.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: None,
        });
        if event != ColorPickerEvent::None {
            frame.color_picker_events.push((widget_id, event));
        }
    } else if let Some(dock) = widget.as_any_mut().downcast_mut::<DockPanel>() {
        if let Some(icon) = dock.update_interaction(pointer) {
            *cursor_icon = Some(icon);
        }
    } else if let Some(tab_view) = widget.as_any_mut().downcast_mut::<TabView>() {
        let event = tab_view.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: None,
        });
        if event != TabEvent::None {
            frame.tab_events.push((widget_id, event));
        }
    } else if let Some(menu) = widget.as_any_mut().downcast_mut::<Menu>() {
        let event = menu.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: None,
        });
        if !event.is_empty() {
            frame.menu_events.push((widget_id, event));
        }
    } else if let Some(list_view) = widget.as_any_mut().downcast_mut::<ListView>() {
        let event = list_view.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: None,
        });
        if event.selection_changed || event.hover_changed {
            frame.list_events.push((widget_id, event));
        }
        list_view.advance_motion(frame.motion_delta_seconds, frame.motion_theme);
    } else if let Some(tree_view) = widget.as_any_mut().downcast_mut::<TreeView>() {
        let event = tree_view.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: None,
        });
        if event.selection_changed || event.hover_changed || event.toggled.is_some() {
            frame.tree_events.push((widget_id, event));
        }
        tree_view.advance_motion(frame.motion_delta_seconds, frame.motion_theme);
    } else if let Some(inspector) = widget.as_any_mut().downcast_mut::<Inspector>() {
        let response = inspector.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused || inspector.has_text_focus(),
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: text_edit.cloned(),
        });
        if !response.is_empty() {
            frame.inspector_events.push((widget_id, response));
        }
    } else if let Some(modal) = widget.as_any_mut().downcast_mut::<Modal>() {
        let event = modal.update_interaction(WidgetInteraction {
            pointer,
            focus: is_focused,
            focus_visible: is_focus_visible,
            activate: activate && is_focused,
            text_edit: None,
        });
        if event != ModalEvent::None {
            frame.modal_events.push((widget_id, event));
        }
    }

    widget.visit_children_mut(&mut |child| {
        update_widget_interactions(
            child,
            tree_pointer,
            focused,
            focus_visible,
            activate,
            text_edit,
            frame,
            focus_request,
            cursor_icon,
        )
    });
}

fn find_widget(widget: &dyn Widget, id: WidgetId) -> Option<&dyn Widget> {
    if widget.id() == id {
        return Some(widget);
    }
    if let Some(tab_view) = widget.as_any().downcast_ref::<TabView>() {
        for page in tab_view.pages() {
            if let Some(found) = find_widget(page.content(), id) {
                return Some(found);
            }
        }
        return None;
    }
    let mut found = None;
    widget.visit_children(&mut |child| {
        if found.is_none() {
            found = find_widget(child, id).map(|widget| widget as *const dyn Widget);
        }
    });
    found.map(|widget| {
        // SAFETY: visitors are synchronous, the pointer comes from `widget`, and
        // no mutation occurs before the returned reference is created.
        unsafe { &*widget }
    })
}

fn find_widget_mut(widget: &mut dyn Widget, id: WidgetId) -> Option<&mut dyn Widget> {
    if widget.id() == id {
        return Some(widget);
    }
    if widget.as_any().is::<TabView>() {
        let tab_view = widget.as_any_mut().downcast_mut::<TabView>().unwrap();
        for page in tab_view.pages_mut() {
            if let Some(found) = find_widget_mut(page.content_mut(), id) {
                return Some(found);
            }
        }
        return None;
    }
    let mut found = None;
    widget.visit_children_mut(&mut |child| {
        if found.is_none() {
            found = find_widget_mut(child, id).map(|widget| widget as *mut dyn Widget);
        }
    });
    found.map(|widget| {
        // SAFETY: the visitor holds the only mutable borrow of the tree and stops
        // descending once one stable widget id has been found.
        unsafe { &mut *widget }
    })
}

fn widget_exists(widget: &dyn Widget, id: WidgetId) -> bool {
    if widget.id() == id {
        return true;
    }
    let mut exists = false;
    widget.visit_children(&mut |child| {
        if !exists {
            exists = widget_exists(child, id);
        }
    });
    exists
}

fn hit_test_focusable_widget(widget: &dyn Widget, position: Vec2) -> Option<WidgetId> {
    hit_test_path(widget, position).and_then(|path| {
        path.into_iter()
            .rev()
            .find(|id| widget_is_focusable(widget, *id))
    })
}

fn widget_is_focusable(widget: &dyn Widget, id: WidgetId) -> bool {
    if widget.id() == id {
        return widget.is_focusable();
    }
    let mut focusable = false;
    widget.visit_children(&mut |child| {
        if !focusable {
            focusable = widget_is_focusable(child, id);
        }
    });
    focusable
}

fn navigate_focus(root: &dyn Widget, current: Option<WidgetId>, direction: i8) -> Option<WidgetId> {
    let mut focusable = Vec::new();
    collect_focusable_widgets(root, &mut focusable);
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

fn collect_focusable_widgets(widget: &dyn Widget, output: &mut Vec<WidgetId>) {
    if widget.is_focusable() {
        output.push(widget.id());
    }
    widget.visit_children(&mut |child| collect_focusable_widgets(child, output));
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

fn scroll_at_position(root: &mut dyn Widget, position: Vec2, delta: Vec2) -> bool {
    let path = pointer_event_path(root, position);
    for id in path.into_iter().rev() {
        let Some(widget) = find_widget_mut(root, id) else {
            continue;
        };
        if let Some(panel) = widget.as_any_mut().downcast_mut::<Panel>()
            && panel.scroll_by(delta)
        {
            return true;
        }
        if let Some(scroll) = widget.as_any_mut().downcast_mut::<ScrollView>()
            && scroll.scroll_by(delta)
        {
            return true;
        }
    }
    false
}

fn dispatch_event_along_path(
    root: &mut dyn Widget,
    path: &[WidgetId],
    event: &UiEvent,
    frame: &mut UiFrame,
) {
    if path.is_empty() {
        return;
    }

    // 事件顺序固定为 Capture -> Target -> Bubble，与 Web UI 的传播模型一致。
    if dispatch_capture_phase(root, path, 0, event, frame) {
        return;
    }
    if dispatch_target_phase(root, path, 0, event, frame) {
        return;
    }
    dispatch_bubble_phase(root, path, 0, event, frame);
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
    frame.ui_events.push(UiEventRecord {
        widget: widget.id(),
        phase: UiEventPhase::Capture,
        event: *event,
        propagation_stopped: ctx.is_propagation_stopped(),
    });
    if ctx.is_propagation_stopped() {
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
    frame.ui_events.push(UiEventRecord {
        widget: widget.id(),
        phase: UiEventPhase::Target,
        event: *event,
        propagation_stopped: ctx.is_propagation_stopped(),
    });
    ctx.is_propagation_stopped()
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
    frame.ui_events.push(UiEventRecord {
        widget: widget.id(),
        phase: UiEventPhase::Bubble,
        event: *event,
        propagation_stopped: ctx.is_propagation_stopped(),
    });
    ctx.is_propagation_stopped()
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
    if let Some(window) = widget.as_any().downcast_ref::<Window>() {
        if !window.is_open() {
            return None;
        }
        if !window.is_collapsed() && rect_contains(window.content_bounds(), position) {
            for child in window.content().children().iter().rev() {
                if let Some(mut path) = hit_test_path(child.as_ref(), position) {
                    path.insert(0, window.id());
                    return Some(path);
                }
            }
        }
        if rect_contains(window.bounds(), position) {
            return Some(vec![window.id()]);
        }
        return None;
    }

    if let Some(modal) = widget.as_any().downcast_ref::<Modal>() {
        if !modal.is_visible() {
            return None;
        }
        if rect_contains(modal.content_bounds(), position)
            && let Some(mut path) = hit_test_path(modal.content().as_ref(), position)
        {
            path.insert(0, modal.id());
            return Some(path);
        }
        if rect_contains(modal.bounds(), position) {
            return Some(vec![modal.id()]);
        }
        return None;
    }

    let bounds = widget.bounds();
    if !rect_contains(bounds, position) {
        return None;
    }

    if let Some(context_menu) = widget.as_any().downcast_ref::<ContextMenu>()
        && !context_menu.is_visible()
    {
        return None;
    }

    if let Some(panel) = widget.as_any().downcast_ref::<Panel>()
        && rect_contains(panel.viewport_rect(), position)
    {
        for child in panel.children().iter().rev() {
            if let Some(mut path) = hit_test_path(child.as_ref(), position) {
                path.insert(0, panel.id());
                return Some(path);
            }
        }
    }

    if let Some(dock) = widget.as_any().downcast_ref::<DockPanel>() {
        if dock.hit_test_splitter(position) {
            return Some(vec![dock.id()]);
        }
        if let Some(child) = dock.top()
            && rect_contains(child.bounds(), position)
            && let Some(mut path) = hit_test_path(child, position)
        {
            path.insert(0, dock.id());
            return Some(path);
        }
        if let Some(child) = dock.bottom()
            && rect_contains(child.bounds(), position)
            && let Some(mut path) = hit_test_path(child, position)
        {
            path.insert(0, dock.id());
            return Some(path);
        }
        if let Some(child) = dock.left()
            && rect_contains(child.bounds(), position)
            && let Some(mut path) = hit_test_path(child, position)
        {
            path.insert(0, dock.id());
            return Some(path);
        }
        if let Some(child) = dock.right()
            && rect_contains(child.bounds(), position)
            && let Some(mut path) = hit_test_path(child, position)
        {
            path.insert(0, dock.id());
            return Some(path);
        }
        if let Some(child) = dock.center()
            && rect_contains(child.bounds(), position)
            && let Some(mut path) = hit_test_path(child, position)
        {
            path.insert(0, dock.id());
            return Some(path);
        }
        return Some(vec![dock.id()]);
    }

    if let Some(tab_view) = widget.as_any().downcast_ref::<TabView>() {
        if rect_contains(tab_view.tab_bar_bounds(), position) {
            return Some(vec![tab_view.id()]);
        }
        if let Some(page) = tab_view.active_page()
            && rect_contains(page.content().bounds(), position)
            && let Some(mut path) = hit_test_path(page.content(), position)
        {
            path.insert(0, tab_view.id());
            return Some(path);
        }
        return Some(vec![tab_view.id()]);
    }

    if let Some(vbox) = widget.as_any().downcast_ref::<VBox>() {
        for child in vbox.children().iter().rev() {
            if let Some(mut path) = hit_test_path(child.as_ref(), position) {
                path.insert(0, vbox.id());
                return Some(path);
            }
        }
    }

    if let Some(hbox) = widget.as_any().downcast_ref::<HBox>() {
        for child in hbox.children().iter().rev() {
            if let Some(mut path) = hit_test_path(child.as_ref(), position) {
                path.insert(0, hbox.id());
                return Some(path);
            }
        }
    }

    if let Some(wrap) = widget.as_any().downcast_ref::<WrapBox>() {
        for child in wrap.children().iter().rev() {
            if let Some(mut path) = hit_test_path(child.as_ref(), position) {
                path.insert(0, wrap.id());
                return Some(path);
            }
        }
    }

    if let Some(grid) = widget.as_any().downcast_ref::<GridPanel>() {
        for child in grid.children().rev() {
            if let Some(mut path) = hit_test_path(child.as_ref(), position) {
                path.insert(0, grid.id());
                return Some(path);
            }
        }
    }

    if let Some(uniform) = widget.as_any().downcast_ref::<UniformGridPanel>() {
        for child in uniform.children().rev() {
            if let Some(mut path) = hit_test_path(child.as_ref(), position) {
                path.insert(0, uniform.id());
                return Some(path);
            }
        }
    }

    if let Some(size_box) = widget.as_any().downcast_ref::<SizeBox>()
        && let Some(child) = size_box.child()
        && let Some(mut path) = hit_test_path(child.as_ref(), position)
    {
        path.insert(0, size_box.id());
        return Some(path);
    }

    if let Some(frame) = widget.as_any().downcast_ref::<FrameContainer>()
        && let Some(mut path) = hit_test_path(frame.content().as_ref(), position)
    {
        path.insert(0, frame.id());
        return Some(path);
    }

    if let Some(canvas) = widget.as_any().downcast_ref::<Canvas>() {
        if rect_contains(canvas.viewport_rect(), position)
            && let Some(child) = canvas.content()
            && let Some(mut path) = hit_test_path(child.as_ref(), position)
        {
            path.insert(0, canvas.id());
            return Some(path);
        }
        return Some(vec![canvas.id()]);
    }

    if let Some(scroll) = widget.as_any().downcast_ref::<ScrollView>() {
        if rect_contains(scroll.viewport_rect(), position)
            && let Some(child) = scroll.content()
            && let Some(mut path) = hit_test_path(child.as_ref(), position)
        {
            path.insert(0, scroll.id());
            return Some(path);
        }
        return Some(vec![scroll.id()]);
    }

    if let Some(retainer) = widget.as_any().downcast_ref::<RetainerPanel>()
        && let Some(mut path) = hit_test_path(retainer.content().as_ref(), position)
    {
        path.insert(0, retainer.id());
        return Some(path);
    }

    let mut child_path = None;
    widget.visit_children(&mut |child| {
        if let Some(mut path) = hit_test_path(child, position) {
            path.insert(0, widget.id());
            child_path = Some(path);
        }
    });
    if child_path.is_some() {
        return child_path;
    }

    Some(vec![widget.id()])
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use super::*;
    use crate::renderer::Renderer;
    use crate::{
        style::ThemeMode,
        widgets::{ButtonStyle, DropdownTrigger, MenuEntry, widget::WidgetRef},
    };
    use math::{Color32, Rect, Vec2};
    use uuid::Uuid;

    fn test_glyph(min: Vec2, max: Vec2, color: Color32) -> GlyphQuad {
        GlyphQuad {
            min,
            max,
            uv_min: Vec2::ZERO,
            uv_max: Vec2::new(1.0, 1.0),
            color,
            clip_min: Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY),
            clip_max: Vec2::new(f32::INFINITY, f32::INFINITY),
        }
    }

    #[test]
    fn higher_overlay_layer_removes_only_covered_lower_glyphs() {
        let lower_color = Color32::from_rgb(255, 0, 0);
        let overlay_color = Color32::from_rgb(0, 255, 0);
        let mut base = UiMesh {
            glyphs: vec![
                test_glyph(Vec2::new(12.0, 12.0), Vec2::new(24.0, 24.0), lower_color),
                test_glyph(Vec2::new(80.0, 80.0), Vec2::new(92.0, 92.0), lower_color),
            ],
            ..UiMesh::default()
        };
        let layer = UiMesh {
            glyphs: vec![test_glyph(
                Vec2::new(14.0, 14.0),
                Vec2::new(30.0, 30.0),
                overlay_color,
            )],
            ..UiMesh::default()
        };

        append_overlay_layer(
            &mut base,
            layer,
            &[Rect::from_min_max(
                Vec2::new(10.0, 10.0),
                Vec2::new(50.0, 50.0),
            )],
        );

        assert_eq!(base.glyphs.len(), 2);
        assert!(base.glyphs.iter().any(|glyph| glyph.color == overlay_color));
        assert!(base.glyphs.iter().any(|glyph| glyph.min.x == 80.0));
        assert!(
            !base
                .glyphs
                .iter()
                .any(|glyph| glyph.color == lower_color && glyph.min.x == 12.0)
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
        assert!(!initial.glyphs.iter().any(|glyph| {
            glyph.color == Color32::from_rgb(255, 0, 0) && glyph_intersects(*glyph, popup)
        }));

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
