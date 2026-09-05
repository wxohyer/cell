//! Widget 树场景与事件分发中心。
//!
//! 场景保存根节点、字体/图片资源和焦点状态；每帧先更新交互，再按需布局、
//! 生成网格，并把各类控件事件汇总到 `UiFrame`。

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

use input::UiModifiers;
use math::{Rect, UiMesh, UiMeshCheckpoint, Vec2};
use web_time::{Duration, Instant};

use super::action::UiAction;
use super::cursor::CursorIcon;
use super::focus::{FocusManager, FocusOrigin};
use super::overlay::{OverlayDismissReason, OverlayEntry, OverlayKind, OverlayManager};
use super::widget::event_context::EventOutput;
use super::widget::{
    EventContext, PointerButton, PointerCaptureRequest, PointerEvent, PointerEventKind,
    PointerState, SemanticsNode, TextEditState, UiCommand, UiCommandEvent, UiEvent, UiEventKind,
    UiEventPhase, UiFocusEvent, UiFocusEventKind, UiImeEvent, UiKey, UiKeyEvent, UiTextEvent,
    UiWheelEvent, Widget, WidgetId, WidgetInvalidation, WidgetRef, WidgetState, WidgetUpdate,
};
use crate::export::UiMeshSnapshot;
use crate::font::{FontAtlas, SharedFontAtlas};
use crate::image::{SharedImageAtlas, UiTextureAtlas};
use crate::motion::MotionTheme;
use crate::renderer::Renderer;
use crate::style::{Theme, ThemeValidationError};

mod clipboard;

/// UI 场景：保存根节点和共享字体图集，负责驱动布局与绘制
pub struct UiScene {
    root: WidgetRef,
    widget_index: WidgetTreeIndex,
    widget_index_dirty: bool,
    font: SharedFontAtlas,
    images: SharedImageAtlas,
    focus: FocusManager,
    overlays: OverlayManager,
    cached_mesh: SharedUiMesh,
    cached_base_checkpoint: Option<UiMeshCheckpoint>,
    cached_portal_owners: HashSet<WidgetId>,
    last_base_mesh_reused: bool,
    animations_active: bool,
    active_widgets: HashSet<WidgetId>,
    dirty: bool,
    last_size: Option<Vec2>,
    last_pointer_position: Option<Vec2>,
    pointer_capture: Option<Vec<WidgetId>>,
    pointer_hover_path: Vec<WidgetId>,
    theme: Theme,
    window_focused: bool,
    clipboard: crate::clipboard::ClipboardTransactions,
    clipboard_completions: Vec<crate::ClipboardCompletion>,
}

#[derive(Clone, Debug)]
struct IndexedWidget {
    path: Vec<WidgetId>,
    state: WidgetState,
    document_order: usize,
}

#[derive(Clone, Debug, Default)]
struct WidgetTreeIndex {
    active: HashMap<WidgetId, IndexedWidget>,
    all_paths: HashMap<WidgetId, Vec<WidgetId>>,
    duplicates: HashSet<WidgetId>,
}

impl WidgetTreeIndex {
    fn build(root: &dyn Widget) -> Self {
        fn collect_active(
            widget: &dyn Widget,
            path: &mut Vec<WidgetId>,
            next_order: &mut usize,
            index: &mut WidgetTreeIndex,
            ancestors_visible: bool,
            ancestors_enabled: bool,
        ) {
            let mut state = widget.widget_state();
            if !state.visibility.participates_in_layout() {
                return;
            }
            let visible = ancestors_visible && state.visibility.is_visible();
            state.enabled &= ancestors_enabled;
            let enabled = state.enabled;
            if !visible {
                state.visibility = super::widget::WidgetVisibility::Hidden;
            }
            path.push(widget.id());
            let entry = IndexedWidget {
                path: path.clone(),
                state,
                document_order: *next_order,
            };
            *next_order = next_order.saturating_add(1);
            if index.active.insert(widget.id(), entry).is_some() {
                index.duplicates.insert(widget.id());
            }
            widget.visit_children(&mut |child| {
                collect_active(child, path, next_order, index, visible, enabled)
            });
            path.pop();
        }

        fn collect_all(widget: &dyn Widget, path: &mut Vec<WidgetId>, index: &mut WidgetTreeIndex) {
            path.push(widget.id());
            if index.all_paths.insert(widget.id(), path.clone()).is_some() {
                index.duplicates.insert(widget.id());
            }
            widget.visit_all_children(&mut |child| collect_all(child, path, index));
            path.pop();
        }

        let mut index = Self::default();
        collect_active(root, &mut Vec::new(), &mut 0, &mut index, true, true);
        collect_all(root, &mut Vec::new(), &mut index);
        index
    }

    fn active_path(&self, id: WidgetId) -> Option<&[WidgetId]> {
        (!self.duplicates.contains(&id))
            .then(|| self.active.get(&id).map(|entry| entry.path.as_slice()))
            .flatten()
    }

    fn all_path(&self, id: WidgetId) -> Option<&[WidgetId]> {
        (!self.duplicates.contains(&id))
            .then(|| self.all_paths.get(&id).map(Vec::as_slice))
            .flatten()
    }

    fn active_state(&self, id: WidgetId) -> Option<&WidgetState> {
        (!self.duplicates.contains(&id))
            .then(|| self.active.get(&id).map(|entry| &entry.state))
            .flatten()
    }

    fn focus_order(&self, scope: Option<WidgetId>) -> Vec<WidgetId> {
        let mut entries = self
            .active
            .values()
            .filter(|entry| {
                !self.duplicates.contains(&entry.state.id)
                    && entry.state.accepts_tab_focus()
                    && entry.state.tab_index >= 0
                    && scope.is_none_or(|scope| entry.path.contains(&scope))
            })
            .collect::<Vec<_>>();
        entries.sort_by_key(|entry| {
            let group = usize::from(entry.state.tab_index == 0);
            (group, entry.state.tab_index, entry.document_order)
        });
        entries.into_iter().map(|entry| entry.state.id).collect()
    }
}

/// 输入状态：由外部系统在每一帧构造，包含指针与键盘信息
#[derive(Clone, Debug, Default)]
pub struct UiInput {
    pub pointer: Option<PointerState>,
    pub pointer_pressed: bool,
    pub secondary_pointer_pressed: bool,
    pub secondary_pointer_released: bool,
    pub activate: bool,
    /// Semantic cancellation request, normally produced by Escape.
    pub cancel: bool,
    pub text_edit: Option<TextEditState>,
    /// Logical-pixel scroll delta. Positive values move content right/down.
    pub scroll_delta: Vec2,
    /// Normalized frame time used to advance visual interaction transitions.
    pub delta_seconds: f32,
    /// Modifier snapshot attached to semantic key events.
    pub modifiers: UiModifiers,
    /// Transient platform-window activation change for this frame.
    pub window_focused: Option<bool>,
}

/// One transaction in the ordered input stream. Legacy snapshots use the same router.
pub(crate) struct UiInputTransaction {
    pub input: UiInput,
    pub focus: Option<UiFocusRequest>,
    pub semantic: Option<Vec<UiEventKind>>,
}

pub(crate) enum UiFocusRequest {
    Next,
    Previous,
    Widget(WidgetId),
}

/// 输出结果：封装渲染所需的 Mesh 以及各类控件事件
#[derive(Clone, Debug, Default)]
pub struct UiFrame {
    pub mesh: SharedUiMesh,
    /// Whether `mesh` was rebuilt instead of shared from the scene cache.
    pub mesh_changed: bool,
    /// True while at least one widget needs another frame to finish a transition.
    pub animations_active: bool,
    /// CPU timings for the main retained-UI phases in this update.
    pub timings: UiFrameTimings,
    /// Widget-independent application output consumed by application commands.
    pub actions: Vec<UiAction>,
    /// 指针命中的最高浮层路径。路径之外的控件不会收到本帧指针，避免事件穿透。
    blocking_overlay_path: Vec<WidgetId>,
    pub ui_events: Vec<UiEventRecord>,
    pub cursor_icon: Option<CursorIcon>,
    pub ime_position: Option<Vec2>,
    /// Text produced by the focused editor for the platform clipboard.
    pub clipboard_text: Option<String>,
    /// Requests the host must execute exactly once. Clipboard text is only a legacy projection.
    pub clipboard_requests: Vec<crate::ClipboardRequest>,
    pub clipboard_reports: Vec<crate::ClipboardReport>,
    clipboard_intents: Vec<crate::ClipboardIntent>,
    motion_delta_seconds: f32,
    motion_theme: MotionTheme,
    focused_widget: Option<WidgetId>,
    focus_visible: bool,
    post_interaction_layout: bool,
    event_focus_request: Option<WidgetId>,
    pointer_capture_request: Option<PointerCaptureRequest>,
    event_paint_requested: bool,
}

/// Immutable mesh shared by the retained scene, application, and GPU host.
///
/// A clean frame only increments this handle instead of cloning every CPU
/// vertex, index, glyph, and diagnostic range.
pub type SharedUiMesh = Arc<UiMesh>;

#[derive(Clone, Copy, Debug, Default)]
pub struct UiFrameTimings {
    pub layout: Duration,
    pub interaction: Duration,
    pub mesh: Duration,
    pub tree_nodes_visited: u64,
    pub widgets_advanced: u64,
    pub layout_passes: u32,
    pub mesh_rebuilt: bool,
    /// True when the static scene mesh survived this frame unchanged.
    pub base_mesh_reused: bool,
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
    pub fn new(root: impl Widget + 'static) -> Self {
        Self::from_boxed_with_shared_resources(
            Box::new(root),
            FontAtlas::default_shared(),
            UiTextureAtlas::default_shared(),
        )
    }

    /// Creates a scene from a dynamically built root widget.
    pub fn from_boxed(root: WidgetRef) -> Self {
        Self::from_boxed_with_shared_resources(
            root,
            FontAtlas::default_shared(),
            UiTextureAtlas::default_shared(),
        )
    }

    /// 传入独立字体实例创建场景
    pub fn with_font(root: impl Widget + 'static, font: FontAtlas) -> Self {
        Self::from_boxed_with_shared_resources(
            Box::new(root),
            Rc::new(RefCell::new(font)),
            UiTextureAtlas::default_shared(),
        )
    }

    /// Creates a scene from a dynamically built root and an independent font atlas.
    pub fn from_boxed_with_font(root: WidgetRef, font: FontAtlas) -> Self {
        Self::from_boxed_with_shared_resources(
            root,
            Rc::new(RefCell::new(font)),
            UiTextureAtlas::default_shared(),
        )
    }

    /// 传入共享字体（常用于多场景共用）
    pub fn with_shared_font(root: impl Widget + 'static, font: SharedFontAtlas) -> Self {
        Self::from_boxed_with_shared_resources(
            Box::new(root),
            font,
            UiTextureAtlas::default_shared(),
        )
    }

    /// Creates a scene from a dynamically built root and a shared font atlas.
    pub fn from_boxed_with_shared_font(root: WidgetRef, font: SharedFontAtlas) -> Self {
        Self::from_boxed_with_shared_resources(root, font, UiTextureAtlas::default_shared())
    }

    /// 同时传入字体与图片图集，实现资源共用。
    pub fn with_shared_resources(
        root: impl Widget + 'static,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
    ) -> Self {
        Self::from_boxed_with_shared_resources(Box::new(root), font, images)
    }

    /// Creates a scene from a dynamically built root and shared resource atlases.
    pub fn from_boxed_with_shared_resources(
        root: WidgetRef,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
    ) -> Self {
        let theme = Theme::default();
        let mut scene = Self {
            root,
            widget_index: WidgetTreeIndex::default(),
            widget_index_dirty: true,
            font,
            images,
            focus: FocusManager::default(),
            overlays: OverlayManager::default(),
            cached_mesh: Arc::new(UiMesh::default()),
            cached_base_checkpoint: None,
            cached_portal_owners: HashSet::new(),
            last_base_mesh_reused: false,
            animations_active: false,
            active_widgets: HashSet::new(),
            dirty: true,
            last_size: None,
            last_pointer_position: None,
            pointer_capture: None,
            pointer_hover_path: Vec::new(),
            theme,
            window_focused: true,
            clipboard: Default::default(),
            clipboard_completions: Vec::new(),
        };
        apply_theme_to_tree(scene.root.as_mut(), &theme);
        scene.rebuild_widget_index();
        scene
    }

    pub fn root(&self) -> &dyn Widget {
        self.root.as_ref()
    }

    pub fn root_mut(&mut self) -> &mut dyn Widget {
        self.widget_index_dirty = true;
        self.dirty = true;
        self.root.as_mut()
    }

    fn rebuild_widget_index(&mut self) {
        self.widget_index = WidgetTreeIndex::build(self.root.as_ref());
        self.widget_index_dirty = false;
    }

    /// Duplicate IDs make routed paths ambiguous and are rejected by scene services.
    pub fn duplicate_widget_ids(&self) -> impl Iterator<Item = WidgetId> + '_ {
        self.widget_index.duplicates.iter().copied()
    }

    /// Queues one forward keyboard-focus step for the next scene update.
    pub fn request_focus_next(&mut self) {
        self.focus.request_next();
        self.dirty = true;
    }

    /// Queues one reverse keyboard-focus step for the next scene update.
    pub fn request_focus_previous(&mut self) {
        self.focus.request_previous();
        self.dirty = true;
    }

    /// Requests focus for one stable widget on the next scene update.
    /// Invalid or non-focusable targets are ignored.
    pub fn request_focus(&mut self, widget: WidgetId) {
        self.focus.request(widget);
        self.dirty = true;
    }

    pub fn focused_widget(&self) -> Option<WidgetId> {
        self.focus.current()
    }

    pub fn is_focus_visible(&self) -> bool {
        self.window_focused && self.focus.is_visible()
    }

    /// Whether the platform window currently owns activation.
    pub fn is_window_focused(&self) -> bool {
        self.window_focused
    }

    /// Returns whether a widget transition is active or has an externally
    /// changed target that the next scene update still needs to observe.
    pub fn needs_frame(&self) -> bool {
        !self.clipboard_completions.is_empty()
            || self.animations_active
            || summarize_tree(self.root()).needs_frame
    }

    /// Returns the authoritative back-to-front overlay stack for the last frame.
    pub fn overlay_manager(&self) -> &OverlayManager {
        &self.overlays
    }

    /// Builds the current platform-neutral accessibility tree.
    ///
    /// Hidden and collapsed widgets are omitted. The snapshot uses the same
    /// visibility, enabled and focus state as hit testing and keyboard routing.
    pub fn semantics_tree(&self) -> Option<SemanticsNode> {
        build_semantics_tree(
            self.root(),
            self.window_focused.then(|| self.focus.current()).flatten(),
        )
    }

    pub fn font_atlas(&self) -> SharedFontAtlas {
        self.font.clone()
    }

    /// Mutates the scene font service, clears dependent glyph caches, and
    /// invalidates layout/paint so newly registered application fonts take
    /// effect on the next frame.
    pub fn configure_fonts<R>(
        &mut self,
        configure: impl FnOnce(&mut crate::FontManager) -> R,
    ) -> R {
        let result = {
            let mut atlas = self.font.borrow_mut();
            configure(atlas.font_manager_mut())
        };
        self.dirty = true;
        self.last_size = None;
        result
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

    pub fn set_theme(&mut self, theme: Theme) -> Result<(), ThemeValidationError> {
        theme.validate()?;
        self.theme = theme;
        apply_theme_to_tree(self.root.as_mut(), &theme);
        self.dirty = true;
        Ok(())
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
        if !self.widget_index_dirty && self.widget_index.duplicates.contains(&id) {
            return None;
        }
        if !self.widget_index_dirty
            && let Some(path) = self.widget_index.all_path(id)
        {
            return visit_widget_on_path(self.root(), path, visitor);
        }
        visit_widget(self.root(), id, visitor)
    }

    /// Mutates one widget through a callback-scoped borrow.
    pub fn with_widget_mut<R>(
        &mut self,
        id: WidgetId,
        visitor: impl FnOnce(&mut dyn Widget) -> R,
    ) -> Option<R> {
        if !self.widget_index_dirty && self.widget_index.duplicates.contains(&id) {
            return None;
        }
        let path = (!self.widget_index_dirty)
            .then(|| self.widget_index.all_path(id).map(<[_]>::to_vec))
            .flatten();
        self.widget_index_dirty = true;
        self.dirty = true;
        if let Some(path) = path {
            return visit_widget_mut_on_path(self.root.as_mut(), &path, visitor);
        }
        visit_widget_mut(self.root.as_mut(), id, visitor)
    }

    /// Mutates widget state without invalidating the stable widget-path index.
    ///
    /// The visitor must not change the widget ID or child structure. The
    /// widget remains responsible for reporting the appropriate Paint/Layout
    /// invalidation through [`Widget::invalidation`]. This is intended for
    /// high-frequency value updates such as diagnostic overlays where a full
    /// tree-index rebuild would be unrelated work.
    pub fn with_widget_mut_preserving_structure<R>(
        &mut self,
        id: WidgetId,
        visitor: impl FnOnce(&mut dyn Widget) -> R,
    ) -> Option<R> {
        if !self.widget_index_dirty && self.widget_index.duplicates.contains(&id) {
            return None;
        }
        let path = (!self.widget_index_dirty)
            .then(|| self.widget_index.all_path(id).map(<[_]>::to_vec))
            .flatten();
        self.dirty = true;
        let mut interaction_changed = false;
        let checked_visitor = |widget: &mut dyn Widget| {
            let before = interaction_signature(widget);
            let result = visitor(widget);
            interaction_changed = before != interaction_signature(widget);
            result
        };
        let result = if let Some(path) = path {
            visit_widget_mut_on_path(self.root.as_mut(), &path, checked_visitor)
        } else {
            visit_widget_mut(self.root.as_mut(), id, checked_visitor)
        };
        self.widget_index_dirty |= interaction_changed;
        result
    }

    // Unit tests are being migrated to callback-scoped access. Keep this
    // test-only reference helper out of the production API and binary.
    #[cfg(test)]
    pub(crate) fn widget(&self, id: WidgetId) -> Option<&dyn Widget> {
        find_widget_for_test(self.root(), id)
    }

    #[cfg(test)]
    pub(crate) fn widget_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        self.widget_index_dirty = true;
        self.dirty = true;
        find_widget_mut_for_test(self.root.as_mut(), id)
    }

    /// 运行一次布局，并返回最终合成好的 Mesh
    pub fn render(&mut self, size: Vec2) -> SharedUiMesh {
        self.refresh_resource_dirtiness();
        // 先布局根节点，再根据脏标记决定是否重新遍历整棵树生成 Mesh。
        let size_changed = self
            .last_size
            .map(|previous| previous.x != size.x || previous.y != size.y)
            .unwrap_or(true);
        if !size_changed && !self.dirty && !self.widget_index_dirty {
            self.last_base_mesh_reused = true;
            return Arc::clone(&self.cached_mesh);
        }
        let tree = summarize_tree(self.root.as_ref());
        let needs_layout = size_changed || tree.invalidation.needs_layout();
        if size_changed {
            self.dirty = true;
            self.last_size = Some(size);
        }
        if needs_layout {
            let font = self.font.clone();
            super::widget::with_font_measurement_context(&font, || {
                self.root.arrange(Rect::from_min_max(Vec2::ZERO, size));
            });
            let viewport = Rect::from_min_max(Vec2::ZERO, size);
            prepare_overlays(self.root.as_mut(), viewport, viewport);
            self.dirty = true;
        }
        if needs_layout || self.widget_index_dirty {
            self.rebuild_widget_index();
        }
        if needs_layout || tree.invalidation.needs_paint() {
            self.overlays = collect_overlay_manager(self.root.as_ref());
        }
        self.dirty |= tree.invalidation.needs_paint();
        self.render_after_layout()
    }

    /// Captures the current UI as one mesh per painted widget while retaining
    /// the widget parent/child relationships for diagnostics and DCC export.
    pub fn mesh_snapshot(&mut self, size: Vec2) -> UiMeshSnapshot {
        let size_changed = self
            .last_size
            .map(|previous| previous.x != size.x || previous.y != size.y)
            .unwrap_or(true);
        if size_changed || tree_invalidation(self.root.as_ref()).needs_layout() {
            let font = self.font.clone();
            super::widget::with_font_measurement_context(&font, || {
                self.root.arrange(Rect::from_min_max(Vec2::ZERO, size));
            });
            let viewport = Rect::from_min_max(Vec2::ZERO, size);
            prepare_overlays(self.root.as_mut(), viewport, viewport);
            self.last_size = Some(size);
        }
        self.rebuild_widget_index();
        self.overlays = collect_overlay_manager(self.root.as_ref());

        let mut font = self.font.borrow_mut();
        let images = self.images.borrow();
        let mut renderer = Renderer::new_with_widget_capture(&mut font, Some(&*images));
        renderer.set_portal_owners(portal_owners(&self.overlays));
        renderer.push_clip(Rect::from_min_max(Vec2::ZERO, size));
        renderer.render_widget(self.root.as_ref());
        renderer.pop_clip();

        for entry in self.overlays.entries() {
            visit_widget(self.root.as_ref(), entry.owner, |widget| {
                renderer.render_widget_part(widget, |renderer| {
                    render_overlay_entry(self.root.as_ref(), entry, renderer)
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
        let delta_seconds = input.delta_seconds;
        self.update_transactions(
            size,
            vec![UiInputTransaction {
                input,
                focus: None,
                semantic: None,
            }],
            delta_seconds,
        )
    }

    pub(crate) fn update_transactions(
        &mut self,
        size: Vec2,
        inputs: Vec<UiInputTransaction>,
        delta_seconds: f32,
    ) -> UiFrame {
        self.refresh_resource_dirtiness();
        let size_changed = self
            .last_size
            .map(|previous| previous.x != size.x || previous.y != size.y)
            .unwrap_or(true);
        let idle_input = inputs.iter().all(|transaction| {
            transaction.focus.is_none()
                && transaction.semantic.as_ref().is_none_or(Vec::is_empty)
                && input_is_idle(
                    &transaction.input,
                    self.last_pointer_position,
                    self.window_focused,
                )
        });
        if !size_changed
            && !self.dirty
            && !self.animations_active
            && !self.widget_index_dirty
            && idle_input
        {
            self.last_base_mesh_reused = true;
            let mut frame = UiFrame {
                mesh: Arc::clone(&self.cached_mesh),
                mesh_changed: false,
                animations_active: false,
                timings: UiFrameTimings {
                    base_mesh_reused: true,
                    ..UiFrameTimings::default()
                },
                ..UiFrame::default()
            };
            frame.focused_widget = self.focus.current();
            frame.focus_visible = self.is_focus_visible();
            frame.ime_position = self
                .window_focused
                .then(|| self.focused_text_input_caret_position())
                .flatten();
            return frame;
        }
        let animation_only = !size_changed
            && !self.dirty
            && self.animations_active
            && !self.widget_index_dirty
            && idle_input;
        let active_overlay_animation = animation_only
            && self
                .overlays
                .entries()
                .iter()
                .any(|entry| self.active_widgets.contains(&entry.owner));

        let layout_started = Instant::now();
        // 每帧先同步窗口尺寸和布局，保证命中测试使用的是最新矩形。
        let initial_tree = if animation_only {
            TreeFrameSummary {
                needs_frame: true,
                ..TreeFrameSummary::default()
            }
        } else {
            summarize_tree(self.root.as_ref())
        };
        let needs_layout = size_changed || initial_tree.invalidation.needs_layout();
        if size_changed {
            self.dirty = true;
            self.last_size = Some(size);
        }
        if needs_layout {
            let font = self.font.clone();
            super::widget::with_font_measurement_context(&font, || {
                self.root.arrange(Rect::from_min_max(Vec2::ZERO, size));
            });
            let viewport = Rect::from_min_max(Vec2::ZERO, size);
            prepare_overlays(self.root.as_mut(), viewport, viewport);
            self.dirty = true;
        }
        if needs_layout || self.widget_index_dirty {
            self.rebuild_widget_index();
        }
        if needs_layout || initial_tree.invalidation.needs_paint() {
            self.overlays = collect_overlay_manager(self.root.as_ref());
        }
        let mut layout_elapsed = layout_started.elapsed();
        let interaction_started = Instant::now();

        let mut frame = UiFrame {
            motion_delta_seconds: delta_seconds,
            motion_theme: self.theme.motion,
            ..UiFrame::default()
        };
        let mut transaction_layout_passes = 0;
        let mut announced_focus = self.focus.current();
        for transaction in &inputs {
            let input = &transaction.input;
            match transaction.focus {
                Some(UiFocusRequest::Next) => self.request_focus_next(),
                Some(UiFocusRequest::Previous) => self.request_focus_previous(),
                Some(UiFocusRequest::Widget(id)) => self.request_focus(id),
                None => {}
            }
            let mut window_focus_changed = None;
            if let Some(window_focused) = input.window_focused
                && self.window_focused != window_focused
            {
                self.focus.invalidate_lease();
                self.window_focused = window_focused;
                window_focus_changed = Some(window_focused);
                self.dirty = true;
            }
            let visible_modals = self
                .overlays
                .focus_scopes()
                .filter(|id| {
                    self.widget_index
                        .active_state(*id)
                        .is_some_and(|state| state.enabled && state.visibility.is_visible())
                })
                .collect::<Vec<_>>();
            if self.focus.sync_modal_scopes(&visible_modals) {
                self.dirty = true;
            }
            if settle_focus(&mut self.focus, &self.widget_index) {
                self.dirty = true;
            }

            let blocking_overlay_path = input
                .pointer
                .and_then(|pointer| {
                    blocking_overlay_path_from_manager(
                        self.root(),
                        &self.widget_index,
                        &self.overlays,
                        pointer.position,
                    )
                })
                .unwrap_or_default();

            if input.pointer_pressed {
                if !blocking_overlay_path.is_empty() {
                    // A popup owned by a composite input is outside the input's
                    // hit bounds, but remains inside its focus interaction. Keep
                    // that descendant focused until the option receives Up.
                    let retained_focus = self.focus.current().filter(|id| {
                        self.widget_index
                            .active_path(*id)
                            .is_some_and(|path| path.starts_with(&blocking_overlay_path))
                    });
                    let candidate = retained_focus.or_else(|| {
                        blocking_overlay_path.iter().rev().copied().find(|id| {
                            self.widget_index
                                .active_state(*id)
                                .is_some_and(WidgetState::accepts_pointer_focus)
                        })
                    });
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
                    let candidate = hit_path.iter().rev().copied().find(|id| {
                        self.widget_index
                            .active_state(*id)
                            .is_some_and(WidgetState::accepts_pointer_focus)
                    });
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
                        &self.widget_index,
                        self.focus.current(),
                        direction,
                        self.focus.active_scope(),
                    );
                    self.focus.set_keyboard_focus(next);
                }
                self.dirty = true;
            }

            if let Some(requested) = self.focus.take_request()
                && self
                    .widget_index
                    .active_state(requested)
                    .is_some_and(WidgetState::accepts_programmatic_focus)
                && self
                    .widget_index
                    .active_path(requested)
                    .is_some_and(|path| self.focus.accepts_path(path))
            {
                self.dirty |= self.focus.set_programmatic_focus(Some(requested));
            }

            frame.blocking_overlay_path = blocking_overlay_path;
            frame.focused_widget = self.focus.current();
            frame.focus_visible = self.is_focus_visible();
            if self.pointer_capture.as_ref().is_some_and(|path| {
                !self.window_focused
                    || path.last().is_none_or(|id| {
                        self.widget_index
                            .active_state(*id)
                            .is_none_or(|state| !state.accepts_pointer())
                            || self.widget_index.active_path(*id) != Some(path.as_slice())
                    })
            }) {
                let path = self.pointer_capture.take().expect("capture was checked");
                dispatch_pointer_event_on_path(
                    self.root.as_mut(),
                    PointerState {
                        position: self.last_pointer_position.unwrap_or(Vec2::ZERO),
                        pressed: false,
                        released: false,
                    },
                    PointerButton::Primary,
                    PointerEventKind::Cancel,
                    &path,
                    input.modifiers,
                    &mut frame,
                );
                frame.pointer_capture_request = None;
            }
            if let Some(window_focused) = window_focus_changed {
                let logical_focus = self.focus.current();
                let (previous, current) = if window_focused {
                    (None, logical_focus)
                } else {
                    (logical_focus, None)
                };
                dispatch_focus_transition(
                    self.root.as_mut(),
                    &self.widget_index,
                    previous,
                    current,
                    self.focus.origin(),
                    &mut frame,
                );
            }
            if input.pointer_pressed
                && let Some(position) = input.pointer.map(|pointer| pointer.position)
                && let Some(entry) = self
                    .overlays
                    .topmost_outside_pointer_dismissible(position)
                    .cloned()
            {
                self.dirty |= dismiss_overlay_entry(
                    self.root.as_mut(),
                    &self.widget_index,
                    &entry,
                    OverlayDismissReason::OutsidePointer,
                    &mut frame,
                );
            }
            let current_focus = self.focus.current();
            let focus_origin = self.focus.origin();
            dispatch_focus_transition(
                self.root.as_mut(),
                &self.widget_index,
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
                let moved = self
                    .last_pointer_position
                    .map(|last| last.x != pointer.position.x || last.y != pointer.position.y)
                    .unwrap_or(true);
                // `None` means "keep the current platform cursor". Only a real
                // pointer transaction starts from Default; the routed widget may
                // then replace it. This avoids alternating resize/default cursors
                // on animation or statistics frames while the pointer is still.
                if moved
                    || input.pointer_pressed
                    || input.secondary_pointer_pressed
                    || input.secondary_pointer_released
                    || pointer.released
                    || previous_hover_path != hover_path
                {
                    frame.cursor_icon = Some(CursorIcon::Default);
                }
                dispatch_pointer_boundary_events(
                    self.root_mut(),
                    &previous_hover_path,
                    &hover_path,
                    pointer,
                    input.modifiers,
                    &mut frame,
                );
                self.pointer_hover_path = hover_path.clone();

                if input.pointer_pressed {
                    // 按下时记录命中路径；抬起和移动优先复用该路径，实现指针捕获。
                    let path = hover_path.clone();
                    dispatch_pointer_event_on_path(
                        self.root_mut(),
                        pointer,
                        PointerButton::Primary,
                        PointerEventKind::Down,
                        &path,
                        input.modifiers,
                        &mut frame,
                    );
                    self.pointer_capture = match frame.pointer_capture_request.take() {
                        Some(request) => pointer_capture_path(&path, request),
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
                        PointerButton::Primary,
                        PointerEventKind::Up,
                        &path,
                        input.modifiers,
                        &mut frame,
                    );
                    // Pointer capture never survives the matching pointer-up.
                    frame.pointer_capture_request = None;
                    self.pointer_capture = None;
                }

                // Down/Up already carry the current pointer position. Do not synthesize
                // a redundant Move in the same input transaction.
                if moved && !input.pointer_pressed && !pointer.released {
                    let path = self
                        .pointer_capture
                        .clone()
                        .unwrap_or_else(|| hover_path.clone());
                    dispatch_pointer_event_on_path(
                        self.root_mut(),
                        pointer,
                        PointerButton::Primary,
                        PointerEventKind::Move,
                        &path,
                        input.modifiers,
                        &mut frame,
                    );
                    if let Some(request) = frame.pointer_capture_request.take() {
                        self.pointer_capture = pointer_capture_path(&path, request);
                    }
                }
                if input.secondary_pointer_pressed {
                    dispatch_pointer_event_on_path(
                        self.root_mut(),
                        pointer,
                        PointerButton::Secondary,
                        PointerEventKind::Down,
                        &hover_path,
                        input.modifiers,
                        &mut frame,
                    );
                }
                if input.secondary_pointer_released {
                    dispatch_pointer_event_on_path(
                        self.root_mut(),
                        pointer,
                        PointerButton::Secondary,
                        PointerEventKind::Up,
                        &hover_path,
                        input.modifiers,
                        &mut frame,
                    );
                }
                self.last_pointer_position = Some(pointer.position);
            } else {
                if self.last_pointer_position.is_some() {
                    frame.cursor_icon = Some(CursorIcon::Default);
                }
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
                        PointerButton::Primary,
                        PointerEventKind::Cancel,
                        &path,
                        input.modifiers,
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
                        input.modifiers,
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
                    let stopped =
                        dispatch_event_along_path(self.root_mut(), &path, &event, &mut frame);
                    if !stopped {
                        scroll_along_path(self.root_mut(), &path, input.scroll_delta);
                    }
                }
            }

            self.dirty |= commit_event_focus_request(
                self.root.as_mut(),
                &self.widget_index,
                &mut self.focus,
                self.window_focused,
                &mut announced_focus,
                &mut frame,
            );

            let cancel_consumed = if input.cancel {
                self.overlays
                    .topmost_escape_dismissible()
                    .cloned()
                    .is_some_and(|entry| {
                        dismiss_overlay_entry(
                            self.root.as_mut(),
                            &self.widget_index,
                            &entry,
                            OverlayDismissReason::Escape,
                            &mut frame,
                        )
                    })
            } else {
                false
            };
            self.dirty |= cancel_consumed;

            let focused_id = self.focus.current();
            if let Some(events) = &transaction.semantic {
                for kind in events {
                    if cancel_consumed
                        && matches!(
                            kind,
                            UiEventKind::Key(UiKeyEvent {
                                key: UiKey::Escape,
                                ..
                            })
                        )
                    {
                        continue;
                    }
                    let target = self.focus.current().unwrap_or_else(|| self.root.id());
                    let path = self
                        .widget_index
                        .active_path(target)
                        .map(<[_]>::to_vec)
                        .unwrap_or_else(|| vec![self.root.id()]);
                    dispatch_event_along_path(
                        self.root.as_mut(),
                        &path,
                        &UiEvent {
                            target,
                            kind: kind.clone(),
                        },
                        &mut frame,
                    );
                }
            } else {
                dispatch_semantic_input_events(
                    self.root.as_mut(),
                    &self.widget_index,
                    focused_id,
                    input,
                    input.cancel && !cancel_consumed,
                    &mut frame,
                );
            }

            self.dirty |= commit_event_focus_request(
                self.root.as_mut(),
                &self.widget_index,
                &mut self.focus,
                self.window_focused,
                &mut announced_focus,
                &mut frame,
            );

            self.resolve_clipboard_intents(&mut frame);

            // Commit interaction geometry and scope before the next event, without
            // advancing animation clocks or generating intermediate meshes.
            let transaction_layout_started = Instant::now();
            if frame.post_interaction_layout {
                let font = self.font.clone();
                super::widget::with_font_measurement_context(&font, || {
                    self.root.arrange(Rect::from_min_max(Vec2::ZERO, size));
                });
                let viewport = Rect::from_min_max(Vec2::ZERO, size);
                prepare_overlays(self.root.as_mut(), viewport, viewport);
                transaction_layout_passes += 1;
                self.dirty = true;
            }
            if frame.post_interaction_layout
                || self.widget_index_dirty
                || frame.event_paint_requested
            {
                self.rebuild_widget_index();
                self.overlays = collect_overlay_manager(self.root.as_ref());
            }
            let scopes = self
                .overlays
                .focus_scopes()
                .filter(|id| {
                    self.widget_index
                        .active_state(*id)
                        .is_some_and(|state| state.enabled && state.visibility.is_visible())
                })
                .collect::<Vec<_>>();
            self.dirty |= self.focus.sync_modal_scopes(&scopes);
            self.dirty |= settle_focus(&mut self.focus, &self.widget_index);
            let settled = self.focus.current();
            dispatch_focus_transition(
                self.root.as_mut(),
                &self.widget_index,
                announced_focus,
                settled,
                self.focus.origin(),
                &mut frame,
            );
            announced_focus = settled;
            frame.focused_widget = settled;
            frame.focus_visible = self.is_focus_visible();
            frame.post_interaction_layout = false;
            layout_elapsed += transaction_layout_started.elapsed();
        }

        self.resolve_clipboard_intents(&mut frame);
        self.apply_clipboard_completions(&mut frame);

        let advanced_tree = if animation_only {
            advance_active_widget_frames(
                self.root.as_mut(),
                &self.widget_index,
                &mut self.active_widgets,
                &mut frame,
            )
        } else {
            self.active_widgets.clear();
            advance_widget_frames(self.root.as_mut(), &mut frame, &mut self.active_widgets)
        };
        frame.animations_active = advanced_tree.needs_frame;
        self.animations_active = frame.animations_active;
        frame.timings.tree_nodes_visited = initial_tree
            .nodes_visited
            .saturating_add(advanced_tree.nodes_visited);
        frame.timings.widgets_advanced = advanced_tree.widgets_advanced;
        self.dirty |= commit_event_focus_request(
            self.root.as_mut(),
            &self.widget_index,
            &mut self.focus,
            self.window_focused,
            &mut announced_focus,
            &mut frame,
        );

        // 交互或动画可能改变首选尺寸。必须在清除失效标记之前提交这次布局，
        // 否则会出现视觉状态已结束、子树仍停留在上一帧矩形的情况。
        let post_interaction_layout_started = Instant::now();
        if frame.post_interaction_layout {
            let font = self.font.clone();
            super::widget::with_font_measurement_context(&font, || {
                self.root.arrange(Rect::from_min_max(Vec2::ZERO, size));
            });
            let viewport = Rect::from_min_max(Vec2::ZERO, size);
            prepare_overlays(self.root.as_mut(), viewport, viewport);
            self.dirty = true;
        }
        if frame.post_interaction_layout || self.widget_index_dirty {
            self.rebuild_widget_index();
        }
        if frame.event_paint_requested {
            self.dirty = true;
        }
        layout_elapsed += post_interaction_layout_started.elapsed();
        let overlay_state_changed = frame.post_interaction_layout
            || frame.event_paint_requested
            || (advanced_tree.invalidation.needs_paint()
                && (!animation_only || active_overlay_animation));
        if overlay_state_changed {
            self.overlays = collect_overlay_manager(self.root.as_ref());
        }
        let visible_modals_after_interaction = self
            .overlays
            .focus_scopes()
            .filter(|id| {
                self.widget_index
                    .active_state(*id)
                    .is_some_and(|state| state.enabled && state.visibility.is_visible())
            })
            .collect::<Vec<_>>();
        let scope_changed = self
            .focus
            .sync_modal_scopes(&visible_modals_after_interaction);
        let focus_changed = settle_focus(&mut self.focus, &self.widget_index);
        if scope_changed || focus_changed {
            self.dirty = true;
        }
        let settled_focus = self.focus.current();
        dispatch_focus_transition(
            self.root.as_mut(),
            &self.widget_index,
            announced_focus,
            settled_focus,
            self.focus.origin(),
            &mut frame,
        );
        frame.focused_widget = settled_focus;
        frame.focus_visible = self.is_focus_visible();
        self.dirty |= advanced_tree.invalidation.needs_paint();
        frame.mesh_changed = self.dirty;
        frame.timings.layout_passes = u32::from(needs_layout)
            + transaction_layout_passes
            + u32::from(frame.post_interaction_layout);
        frame.timings.mesh_rebuilt = frame.mesh_changed;
        frame.timings.layout = layout_elapsed;
        frame.timings.interaction = interaction_started.elapsed();
        let mesh_started = Instant::now();
        frame.mesh = self.render_after_layout();
        frame.timings.base_mesh_reused = self.last_base_mesh_reused;
        frame.timings.mesh = mesh_started.elapsed();
        frame.ime_position = self
            .window_focused
            .then(|| self.focused_text_input_caret_position())
            .flatten();
        frame
    }

    fn refresh_resource_dirtiness(&mut self) {
        self.dirty |= !crate::renderer::mesh_sampling_current(
            &self.cached_mesh,
            self.font.borrow().texture_version(),
            Some(self.images.borrow().texture_version()),
        );
    }

    fn render_after_layout(&mut self) -> SharedUiMesh {
        self.refresh_resource_dirtiness();
        if !self.dirty {
            self.last_base_mesh_reused = true;
            return Arc::clone(&self.cached_mesh);
        }

        let portal_owners = portal_owners(&self.overlays).collect::<HashSet<_>>();
        let base_dirty = crate::renderer::validate_mesh(
            &self.cached_mesh,
            self.font.borrow().texture_version(),
            Some(self.images.borrow().texture_version()),
        )
        .is_err()
            || self.cached_base_checkpoint.is_none()
            || portal_owners != self.cached_portal_owners
            || tree_invalidation_excluding(self.root.as_ref(), &portal_owners).needs_paint();
        self.last_base_mesh_reused = !base_dirty;
        let mut font = self.font.borrow_mut();
        let images = self.images.borrow();
        if base_dirty {
            let mut renderer = Renderer::new(&mut font, Some(&*images));
            renderer.set_portal_owners(portal_owners.iter().copied());
            let viewport_clipped = self.last_size.is_some();
            if let Some(size) = self.last_size {
                renderer.push_clip(Rect::from_min_max(Vec2::ZERO, size));
            }
            renderer.render_widget(self.root.as_ref());
            if viewport_clipped {
                renderer.pop_clip();
            }
            let base_mesh = renderer.into_mesh();
            self.cached_base_checkpoint = Some(base_mesh.checkpoint());
            self.cached_mesh = Arc::new(base_mesh);
        } else if let Some(checkpoint) = self.cached_base_checkpoint {
            Arc::make_mut(&mut self.cached_mesh).truncate(checkpoint);
        }

        if !self.overlays.entries().is_empty() {
            let mut renderer = Renderer::new(&mut font, Some(&*images));
            renderer.set_portal_owners(portal_owners.iter().copied());
            for entry in self.overlays.entries() {
                render_overlay_entry(self.root.as_ref(), entry, &mut renderer);
            }
            let overlay_mesh = renderer.into_mesh();
            crate::renderer::rebase_mesh(
                Arc::make_mut(&mut self.cached_mesh),
                font.texture_version(),
                Some(images.texture_version()),
            )
            .expect("base mesh was validated before composition");
            Arc::make_mut(&mut self.cached_mesh).append(&overlay_mesh);
        }

        crate::renderer::rebase_mesh(
            Arc::make_mut(&mut self.cached_mesh),
            font.texture_version(),
            Some(images.texture_version()),
        )
        .expect("base mesh was validated before composition");
        self.root.mark_clean();
        self.cached_portal_owners = portal_owners;
        self.dirty = false;
        Arc::clone(&self.cached_mesh)
    }

    fn focused_text_input_caret_position(&self) -> Option<Vec2> {
        let focused = self.focus.current()?;
        self.with_widget(focused, |widget| widget.ime_cursor_rect())?
            .map(|rect| Vec2::new(rect.min.x, rect.max.y))
    }
}

/// Supplies every overlay owner with the closest active content viewport.
///
/// Popup geometry stays inside scroll, tab, panel, window, and modal content
/// regions instead of crossing sibling dock surfaces. Modal and message layers
/// deliberately retain the full scene viewport.
fn prepare_overlays(widget: &mut dyn Widget, scene_viewport: Rect, inherited_viewport: Rect) {
    let owner_viewport = match widget.overlay_descriptor().map(|overlay| overlay.kind) {
        Some(OverlayKind::Modal | OverlayKind::Drawer | OverlayKind::CustomModal)
        | Some(OverlayKind::Message | OverlayKind::CustomMessage)
        | Some(OverlayKind::DragPreview) => scene_viewport,
        _ => inherited_viewport,
    };
    widget.prepare_overlay(owner_viewport);

    let child_viewport = widget
        .hit_test_children_clip()
        .map(|clip| intersect_rect(inherited_viewport, clip))
        .unwrap_or(inherited_viewport);
    widget.visit_children_mut(&mut |child| prepare_overlays(child, scene_viewport, child_viewport));
}

fn intersect_rect(left: Rect, right: Rect) -> Rect {
    let min = Vec2::new(left.min.x.max(right.min.x), left.min.y.max(right.min.y));
    let max = Vec2::new(
        left.max.x.min(right.max.x).max(min.x),
        left.max.y.min(right.max.y).max(min.y),
    );
    Rect::from_min_max(min, max)
}

fn collect_overlay_manager(root: &dyn Widget) -> OverlayManager {
    fn collect(widget: &dyn Widget, context: &[u32], overlays: &mut OverlayManager) {
        if !widget.visibility().is_visible() {
            return;
        }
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
    index: &WidgetTreeIndex,
    overlays: &OverlayManager,
    position: Vec2,
) -> Option<Vec<WidgetId>> {
    let owner = overlays.topmost_blocking(position)?.owner;
    let hit_path = pointer_event_path(root, position);
    if hit_path.contains(&owner) {
        Some(hit_path)
    } else {
        overlay_owner_hit_path(root, index, owner, position)
            .or_else(|| index.active_path(owner).map(<[_]>::to_vec))
    }
}

fn overlay_owner_hit_path(
    root: &dyn Widget,
    index: &WidgetTreeIndex,
    owner: WidgetId,
    position: Vec2,
) -> Option<Vec<WidgetId>> {
    let owner_path = index.active_path(owner)?;
    let relative =
        visit_widget_on_path(root, owner_path, |widget| hit_test_path(widget, position))??;
    let mut path = owner_path[..owner_path.len().saturating_sub(1)].to_vec();
    path.extend(relative);
    Some(path)
}

fn tree_invalidation(widget: &dyn Widget) -> WidgetInvalidation {
    summarize_tree(widget).invalidation
}

fn input_is_idle(
    input: &UiInput,
    last_pointer_position: Option<Vec2>,
    window_focused: bool,
) -> bool {
    if input.pointer_pressed
        || input.secondary_pointer_pressed
        || input.secondary_pointer_released
        || input.activate
        || input.cancel
        || input.text_edit.is_some()
        || input.scroll_delta.length_squared() > f32::EPSILON
        || input
            .window_focused
            .is_some_and(|focused| focused != window_focused)
    {
        return false;
    }
    match input.pointer {
        Some(pointer) => {
            !pointer.pressed && !pointer.released && last_pointer_position == Some(pointer.position)
        }
        None => last_pointer_position.is_none(),
    }
}

fn tree_invalidation_excluding(
    widget: &dyn Widget,
    excluded_roots: &HashSet<WidgetId>,
) -> WidgetInvalidation {
    if excluded_roots.contains(&widget.id()) {
        return WidgetInvalidation::Clean;
    }
    let mut invalidation = widget.invalidation();
    widget.visit_children(&mut |child| {
        invalidation = invalidation.max(tree_invalidation_excluding(child, excluded_roots));
    });
    invalidation
}

#[derive(Clone, Copy, Debug, Default)]
struct TreeFrameSummary {
    invalidation: WidgetInvalidation,
    needs_frame: bool,
    nodes_visited: u64,
    widgets_advanced: u64,
}

fn summarize_tree(widget: &dyn Widget) -> TreeFrameSummary {
    let mut summary = TreeFrameSummary {
        invalidation: widget.invalidation(),
        needs_frame: widget.needs_frame(),
        nodes_visited: 1,
        widgets_advanced: 0,
    };
    widget.visit_children(&mut |child| {
        let child = summarize_tree(child);
        summary.invalidation = summary.invalidation.max(child.invalidation);
        summary.needs_frame |= child.needs_frame;
        summary.nodes_visited = summary.nodes_visited.saturating_add(child.nodes_visited);
    });
    summary
}

fn apply_theme_to_tree(widget: &mut dyn Widget, theme: &Theme) {
    widget.apply_theme(theme);
    widget.visit_all_children_mut(&mut |child| apply_theme_to_tree(child, theme));
}

fn build_semantics_tree(widget: &dyn Widget, focused: Option<WidgetId>) -> Option<SemanticsNode> {
    build_effective_semantics_tree(widget, focused, true)
}

fn build_effective_semantics_tree(
    widget: &dyn Widget,
    focused: Option<WidgetId>,
    ancestors_enabled: bool,
) -> Option<SemanticsNode> {
    let mut state = widget.widget_state();
    if !state.visibility.is_visible() {
        return None;
    }
    state.enabled &= ancestors_enabled;
    let mut children = Vec::new();
    widget.visit_children(&mut |child| {
        if let Some(child) = build_effective_semantics_tree(child, focused, state.enabled) {
            children.push(child);
        }
    });
    Some(SemanticsNode {
        id: state.id,
        bounds: state.bounds,
        enabled: state.enabled,
        focused: state.enabled && focused == Some(state.id),
        semantics: state.semantics,
        children,
    })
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
    let index = WidgetTreeIndex::build(widget);
    blocking_overlay_path_from_manager(widget, &index, &overlays, position)
}

/// Advances only active animation/timer state and summarizes the tree in the
/// same traversal. Previously EUI updated every widget and then scanned the
/// complete tree two more times for animation and invalidation state.
fn advance_widget_frames(
    widget: &mut dyn Widget,
    frame: &mut UiFrame,
    active_widgets: &mut HashSet<WidgetId>,
) -> TreeFrameSummary {
    let widget_id = widget.id();
    let mut widgets_advanced = 0;
    // A state change can retarget motion before `needs_frame()` becomes true
    // (for example a reduced-motion Drawer closing from its settled state).
    // Advance dirty widgets once so they can observe the new target; later
    // animation-only frames still skip every clean, inactive widget.
    if widget.needs_frame() || widget.invalidation().needs_paint() || frame.event_paint_requested {
        let output = widget.update_frame(frame.motion_delta_seconds, frame.motion_theme);
        merge_widget_update(frame, output, widget_id);
        widgets_advanced = 1;
    }

    let mut summary = TreeFrameSummary {
        invalidation: widget.invalidation(),
        needs_frame: widget.needs_frame(),
        nodes_visited: 1,
        widgets_advanced,
    };
    if summary.needs_frame {
        active_widgets.insert(widget_id);
    }
    widget.visit_children_mut(&mut |child| {
        let child = advance_widget_frames(child, frame, active_widgets);
        summary.invalidation = summary.invalidation.max(child.invalidation);
        summary.needs_frame |= child.needs_frame;
        summary.nodes_visited = summary.nodes_visited.saturating_add(child.nodes_visited);
        summary.widgets_advanced = summary
            .widgets_advanced
            .saturating_add(child.widgets_advanced);
    });
    summary
}

/// Advances the persistent animation registry without walking the complete tree.
/// Public mutation APIs mark the Scene dirty, so this path is entered only when
/// the previous frame's active widgets are the sole possible source of change.
fn advance_active_widget_frames(
    root: &mut dyn Widget,
    index: &WidgetTreeIndex,
    active_widgets: &mut HashSet<WidgetId>,
    frame: &mut UiFrame,
) -> TreeFrameSummary {
    let paths = active_widgets
        .iter()
        .filter_map(|id| index.active_path(*id).map(|path| (*id, path.to_vec())))
        .collect::<Vec<_>>();
    active_widgets.clear();

    let mut summary = TreeFrameSummary::default();
    for (widget_id, path) in paths {
        let Some((output, invalidation, needs_frame)) =
            visit_widget_mut_on_path(root, &path, |widget| {
                let output = widget.update_frame(frame.motion_delta_seconds, frame.motion_theme);
                (output, widget.invalidation(), widget.needs_frame())
            })
        else {
            continue;
        };
        merge_widget_update(frame, output, widget_id);
        summary.invalidation = summary.invalidation.max(invalidation);
        summary.needs_frame |= needs_frame;
        summary.nodes_visited = summary.nodes_visited.saturating_add(1);
        summary.widgets_advanced = summary.widgets_advanced.saturating_add(1);
        if needs_frame {
            active_widgets.insert(widget_id);
        }
    }
    summary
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

fn visit_widget_on_path<R>(
    widget: &dyn Widget,
    path: &[WidgetId],
    visitor: impl FnOnce(&dyn Widget) -> R,
) -> Option<R> {
    if path.first().copied() != Some(widget.id()) {
        return None;
    }
    visit_widget_on_path_inner(widget, path, 0, visitor)
}

fn visit_widget_on_path_inner<R>(
    widget: &dyn Widget,
    path: &[WidgetId],
    depth: usize,
    visitor: impl FnOnce(&dyn Widget) -> R,
) -> Option<R> {
    if depth + 1 == path.len() {
        return Some(visitor(widget));
    }
    with_all_child(widget, path[depth + 1], |child| {
        visit_widget_on_path_inner(child, path, depth + 1, visitor)
    })
    .flatten()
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

fn visit_widget_mut_on_path<R>(
    widget: &mut dyn Widget,
    path: &[WidgetId],
    visitor: impl FnOnce(&mut dyn Widget) -> R,
) -> Option<R> {
    if path.first().copied() != Some(widget.id()) {
        return None;
    }
    visit_widget_mut_on_path_inner(widget, path, 0, visitor)
}

fn visit_widget_mut_on_path_inner<R>(
    widget: &mut dyn Widget,
    path: &[WidgetId],
    depth: usize,
    visitor: impl FnOnce(&mut dyn Widget) -> R,
) -> Option<R> {
    if depth + 1 == path.len() {
        return Some(visitor(widget));
    }
    with_all_child_mut(widget, path[depth + 1], |child| {
        visit_widget_mut_on_path_inner(child, path, depth + 1, visitor)
    })
    .flatten()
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
            found = find_widget_mut_for_test(child, id).map(|widget| widget as *mut dyn Widget);
        }
    });
    found.map(|widget| {
        // SAFETY: test-only compatibility helper; the mutable visitor owns the
        // unique tree borrow and the search stops after the first stable ID.
        unsafe { &mut *widget }
    })
}

fn commit_event_focus_request(
    root: &mut dyn Widget,
    index: &WidgetTreeIndex,
    focus: &mut FocusManager,
    window_focused: bool,
    announced_focus: &mut Option<WidgetId>,
    frame: &mut UiFrame,
) -> bool {
    let changed = frame.event_focus_request.take().is_some_and(|requested| {
        let accepted = index
            .active_path(requested)
            .is_some_and(|path| focus.accepts_path(path));
        accepted
            && index
                .active_state(requested)
                .is_some_and(WidgetState::accepts_programmatic_focus)
            && focus.set_programmatic_focus(Some(requested))
    });
    let current_focus = focus.current();
    dispatch_focus_transition(
        root,
        index,
        *announced_focus,
        current_focus,
        focus.origin(),
        frame,
    );
    *announced_focus = current_focus;
    frame.focused_widget = current_focus;
    frame.focus_visible = window_focused && focus.is_visible();
    changed
}

fn navigate_focus(
    index: &WidgetTreeIndex,
    current: Option<WidgetId>,
    direction: i8,
    scope: Option<WidgetId>,
) -> Option<WidgetId> {
    let focusable = index.focus_order(scope);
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

fn settle_focus(focus: &mut FocusManager, index: &WidgetTreeIndex) -> bool {
    let current_is_valid = focus.current().is_none_or(|current| {
        index
            .active_state(current)
            .is_some_and(WidgetState::accepts_programmatic_focus)
            && index
                .active_path(current)
                .is_some_and(|path| focus.accepts_path(path))
    });
    let mut changed = focus.validate_current(current_is_valid);
    if focus.current().is_none()
        && let Some(scope) = focus.active_scope()
    {
        let initial = navigate_focus(index, None, 1, Some(scope));
        changed |= focus.set_programmatic_focus(initial);
    }
    changed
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
    button: PointerButton,
    kind: PointerEventKind,
    path: &[WidgetId],
    modifiers: UiModifiers,
    frame: &mut UiFrame,
) {
    let event = UiEvent {
        kind: UiEventKind::Pointer(PointerEvent {
            kind,
            button,
            position: pointer.position,
            pressed: pointer.pressed,
            modifiers,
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
    modifiers: UiModifiers,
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
            PointerButton::Primary,
            PointerEventKind::Leave,
            &previous[..=depth],
            modifiers,
            frame,
        );
    }
    for depth in shared..current.len() {
        dispatch_pointer_event_on_path(
            root,
            pointer,
            PointerButton::Primary,
            PointerEventKind::Enter,
            &current[..=depth],
            modifiers,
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
    index: &WidgetTreeIndex,
    previous: Option<WidgetId>,
    current: Option<WidgetId>,
    origin: FocusOrigin,
    frame: &mut UiFrame,
) {
    if previous == current {
        return;
    }
    if let Some(previous) = previous
        && let Some(path) = index.all_path(previous)
    {
        let event = UiEvent {
            kind: UiEventKind::Focus(UiFocusEvent {
                kind: UiFocusEventKind::Out,
                origin,
            }),
            target: previous,
        };
        dispatch_event_along_path(root, path, &event, frame);
    }
    if let Some(current) = current
        && let Some(path) = index.active_path(current)
    {
        let event = UiEvent {
            kind: UiEventKind::Focus(UiFocusEvent {
                kind: UiFocusEventKind::In,
                origin,
            }),
            target: current,
        };
        dispatch_event_along_path(root, path, &event, frame);
    }
}

fn dispatch_semantic_input_events(
    root: &mut dyn Widget,
    index: &WidgetTreeIndex,
    focused: Option<WidgetId>,
    input: &UiInput,
    cancel: bool,
    frame: &mut UiFrame,
) {
    let target = focused.unwrap_or_else(|| root.id());
    let path = index
        .active_path(target)
        .map(<[_]>::to_vec)
        .unwrap_or_else(|| vec![root.id()]);
    for kind in semantic_input_events(
        input.activate,
        cancel,
        input.text_edit.as_ref(),
        input.modifiers,
    ) {
        let event = UiEvent { kind, target };
        dispatch_event_along_path(root, &path, &event, frame);
    }
}

fn semantic_input_events(
    activate: bool,
    cancel: bool,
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
    if cancel {
        events.push(key_event(UiKey::Escape, 1, modifiers));
    }
    let Some(edit) = text_edit else {
        return events;
    };
    for (key, repeat_count) in [
        (UiKey::Backspace, edit.backspace as u32),
        (UiKey::Delete, edit.delete as u32),
        (UiKey::ArrowLeft, edit.move_left as u32),
        (UiKey::ArrowRight, edit.move_right as u32),
        (UiKey::ArrowUp, edit.move_up as u32),
        (UiKey::ArrowDown, edit.move_down as u32),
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
    if dispatch_capture_phase(root, path, 0, event, frame, Vec2::ZERO) {
        return true;
    }
    if dispatch_target_phase(root, path, 0, event, frame, Vec2::ZERO) {
        return true;
    }
    dispatch_bubble_phase(root, path, 0, event, frame, Vec2::ZERO)
}

fn accepts_routed_event(widget: &dyn Widget, event: &UiEvent) -> bool {
    (widget.visibility().is_visible() && widget.is_enabled())
        || matches!(&event.kind, UiEventKind::Pointer(pointer) if matches!(pointer.kind, PointerEventKind::Cancel | PointerEventKind::Leave))
        || matches!(&event.kind, UiEventKind::Focus(focus) if focus.kind == UiFocusEventKind::Out)
}

fn dispatch_capture_phase(
    widget: &mut dyn Widget,
    path: &[WidgetId],
    depth: usize,
    event: &UiEvent,
    frame: &mut UiFrame,
    translation: Vec2,
) -> bool {
    if depth + 1 >= path.len() {
        return false;
    }

    if widget.id() != path[depth] {
        return false;
    }

    if !accepts_routed_event(widget, event) {
        return true;
    }
    let local_event = event_with_translation(event, translation);
    let mut ctx = EventContext::new_for_scene(
        UiEventPhase::Capture,
        event.target,
        widget.id(),
        path,
        frame.focused_widget,
        frame.focus_visible,
        frame.motion_theme,
    );
    widget.handle_event(&mut ctx, &local_event);
    let (propagation_stopped, output) = ctx.finish();
    merge_event_output(frame, output);
    frame.ui_events.push(UiEventRecord {
        widget: widget.id(),
        phase: UiEventPhase::Capture,
        event: local_event,
        propagation_stopped,
    });
    if propagation_stopped {
        return true;
    }

    let child_translation = translation + widget.children_translation();
    if let Some(stopped) = with_event_child_mut(widget, path[depth + 1], event, |child| {
        dispatch_capture_phase(child, path, depth + 1, event, frame, child_translation)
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
    translation: Vec2,
) -> bool {
    if widget.id() != path[depth] {
        return false;
    }

    if depth + 1 < path.len() {
        let child_translation = translation + widget.children_translation();
        if let Some(halted) = with_event_child_mut(widget, path[depth + 1], event, |child| {
            dispatch_target_phase(child, path, depth + 1, event, frame, child_translation)
        }) && halted
        {
            return true;
        }
        return false;
    }

    if !accepts_routed_event(widget, event) {
        return true;
    }
    let local_event = event_with_translation(event, translation);
    let mut ctx = EventContext::new_for_scene(
        UiEventPhase::Target,
        event.target,
        widget.id(),
        path,
        frame.focused_widget,
        frame.focus_visible,
        frame.motion_theme,
    );
    widget.handle_event(&mut ctx, &local_event);
    let (propagation_stopped, output) = ctx.finish();
    merge_event_output(frame, output);
    frame.ui_events.push(UiEventRecord {
        widget: widget.id(),
        phase: UiEventPhase::Target,
        event: local_event,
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
    translation: Vec2,
) -> bool {
    if widget.id() != path[depth] {
        return false;
    }

    let mut halted = false;
    if depth + 1 < path.len() {
        let child_translation = translation + widget.children_translation();
        halted = with_event_child_mut(widget, path[depth + 1], event, |child| {
            dispatch_bubble_phase(child, path, depth + 1, event, frame, child_translation)
        })
        .unwrap_or(false);
    }

    if halted || depth + 1 == path.len() {
        return halted;
    }

    let local_event = event_with_translation(event, translation);
    let mut ctx = EventContext::new_for_scene(
        UiEventPhase::Bubble,
        event.target,
        widget.id(),
        path,
        frame.focused_widget,
        frame.focus_visible,
        frame.motion_theme,
    );
    widget.handle_event(&mut ctx, &local_event);
    let (propagation_stopped, output) = ctx.finish();
    merge_event_output(frame, output);
    frame.ui_events.push(UiEventRecord {
        widget: widget.id(),
        phase: UiEventPhase::Bubble,
        event: local_event,
        propagation_stopped,
    });
    propagation_stopped
}

fn event_with_translation(event: &UiEvent, translation: Vec2) -> UiEvent {
    if translation.length_squared() <= f32::EPSILON {
        return event.clone();
    }
    let mut local = event.clone();
    match &mut local.kind {
        UiEventKind::Pointer(pointer) => pointer.position -= translation,
        UiEventKind::Wheel(wheel) => wheel.position -= translation,
        UiEventKind::Key(_)
        | UiEventKind::Text(_)
        | UiEventKind::Ime(_)
        | UiEventKind::Focus(_)
        | UiEventKind::Command(_) => {}
    }
    local
}

fn merge_event_output(frame: &mut UiFrame, output: EventOutput) {
    frame.clipboard_intents.extend(output.clipboard_intents);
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

fn dismiss_overlay_entry(
    root: &mut dyn Widget,
    index: &WidgetTreeIndex,
    entry: &OverlayEntry,
    reason: OverlayDismissReason,
    frame: &mut UiFrame,
) -> bool {
    if !entry.dismiss_policy.dismisses(reason) {
        return false;
    }
    let Some(path) = index.active_path(entry.owner) else {
        return false;
    };
    let Some(update) =
        visit_widget_mut_on_path(root, path, |widget| widget.dismiss_overlay(reason)).flatten()
    else {
        return false;
    };
    merge_widget_update(frame, update, entry.owner);
    true
}

fn merge_widget_update(frame: &mut UiFrame, output: WidgetUpdate, widget_id: WidgetId) {
    if output.clipboard_intents.is_empty()
        && let Some(text) = &output.clipboard_text
    {
        frame.clipboard_intents.push(crate::ClipboardIntent {
            source: widget_id,
            edit_revision: 0,
            operation: crate::ClipboardOperation::Copy,
            text: Some(text.clone()),
        });
    }
    frame.clipboard_intents.extend(output.clipboard_intents);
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

fn with_event_child_mut<R>(
    widget: &mut dyn Widget,
    child_id: WidgetId,
    event: &UiEvent,
    f: impl FnOnce(&mut dyn Widget) -> R,
) -> Option<R> {
    if matches!(&event.kind, UiEventKind::Pointer(pointer) if pointer.kind == PointerEventKind::Cancel)
        || matches!(&event.kind, UiEventKind::Focus(focus) if focus.kind == UiFocusEventKind::Out)
    {
        with_all_child_mut(widget, child_id, f)
    } else {
        with_child_mut(widget, child_id, f)
    }
}

#[derive(PartialEq)]
struct InteractionState {
    id: WidgetId,
    visibility: super::widget::WidgetVisibility,
    enabled: bool,
    hit_test_visible: bool,
    focus_policy: super::widget::FocusPolicy,
    tab_index: i32,
}

/// Only the edited subtree is inspected; pure value/paint changes preserve its index.
fn interaction_signature(widget: &dyn Widget) -> Vec<InteractionState> {
    fn collect(widget: &dyn Widget, states: &mut Vec<InteractionState>) {
        states.push(InteractionState {
            id: widget.id(),
            visibility: widget.visibility(),
            enabled: widget.is_enabled(),
            hit_test_visible: widget.hit_test_visible(),
            focus_policy: widget.focus_policy(),
            tab_index: widget.tab_index(),
        });
        widget.visit_all_children(&mut |child| collect(child, states));
    }
    let mut states = Vec::new();
    collect(widget, &mut states);
    states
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

fn with_all_child<F, R>(widget: &dyn Widget, child_id: WidgetId, f: F) -> Option<R>
where
    F: FnOnce(&dyn Widget) -> R,
{
    let mut callback = Some(f);
    let mut result = None;
    widget.visit_all_children(&mut |child| {
        if result.is_none()
            && child.id() == child_id
            && let Some(callback) = callback.take()
        {
            result = Some(callback(child));
        }
    });
    result
}

fn with_all_child_mut<F, R>(widget: &mut dyn Widget, child_id: WidgetId, f: F) -> Option<R>
where
    F: FnOnce(&mut dyn Widget) -> R,
{
    let mut callback = Some(f);
    let mut result = None;
    widget.visit_all_children_mut(&mut |child| {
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
    hit_test_path_with_translation(widget, position, Vec2::ZERO)
}

fn hit_test_path_with_translation(
    widget: &dyn Widget,
    position: Vec2,
    translation: Vec2,
) -> Option<Vec<WidgetId>> {
    let state = widget.widget_state();
    let local_position = position - translation;
    if !state.accepts_pointer() || !rect_contains(state.bounds, local_position) {
        return None;
    }
    if widget.captures_pointer_before_children(local_position) {
        return Some(vec![widget.id()]);
    }

    let mut child_path = None;
    if widget
        .hit_test_children_clip()
        .is_none_or(|clip| rect_contains(clip, local_position))
    {
        let child_translation = translation + widget.children_translation();
        widget.visit_children(&mut |child| {
            if let Some(mut path) =
                hit_test_path_with_translation(child, position, child_translation)
            {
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
    use crate::layout::{DockItem, DockPanel, DockSize};
    use crate::renderer::Renderer;
    use crate::{
        style::ThemeMode,
        widgets::{
            Button, ButtonStyle, Checkbox, ColorPicker, Drawer, Dropdown, DropdownTrigger, Label,
            MenuEntry, Modal, Panel, Popover, RetainerPanel, ScrollView, Select, SizeBox, TabPage,
            TabView, TextInput, UiActionKind, UiActionValue, VBox,
            widget::{EventState, WidgetRef},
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
    fn checkbox_scene_emits_one_widget_independent_action() {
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
    fn escape_dismisses_the_topmost_popup_through_overlay_manager() {
        let mut root = Panel::new();
        let mut popover = Popover::new("Temporary overlay");
        let popover_id = popover.id();
        popover.set_visible(true);
        root.push(popover);
        let mut scene = UiScene::new(root);
        scene.update(Vec2::new(320.0, 220.0), UiInput::default());

        let frame = scene.update(
            Vec2::new(320.0, 220.0),
            UiInput {
                cancel: true,
                ..UiInput::default()
            },
        );

        assert_eq!(
            frame.actions,
            vec![UiAction::new(popover_id, UiActionKind::Closed)]
        );
        assert_eq!(
            scene
                .widget(popover_id)
                .and_then(|widget| widget.as_any().downcast_ref::<Popover>())
                .map(Popover::is_visible),
            Some(false)
        );
    }

    #[test]
    fn outside_pointer_dismisses_popup_without_clicking_through() {
        let mut root = Panel::new();
        root.set_padding(0.0);
        let button_id = root.push(Button::new("Underlying action"));
        let mut popover = Popover::new("Temporary overlay");
        let popover_id = popover.id();
        popover.set_visible(true);
        root.push(popover);
        let mut scene = UiScene::new(root);
        scene.update(Vec2::new(400.0, 300.0), UiInput::default());
        let button_bounds = scene.widget(button_id).expect("button exists").bounds();
        let position = button_bounds.min + Vec2::splat(4.0);

        let frame = scene.update(
            Vec2::new(400.0, 300.0),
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

        assert_eq!(
            frame.actions,
            vec![UiAction::new(popover_id, UiActionKind::Closed)]
        );
        assert!(
            !frame
                .actions
                .iter()
                .any(|action| action.source == button_id)
        );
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
        assert_eq!(scene.focused_widget(), Some(first_inside));

        scene.request_focus_next();
        scene.update(Vec2::new(320.0, 240.0), UiInput::default());
        assert_eq!(scene.focused_widget(), Some(second_inside));

        scene.request_focus_previous();
        scene.update(Vec2::new(320.0, 240.0), UiInput::default());
        assert_eq!(scene.focused_widget(), Some(first_inside));

        scene.request_focus(outside);
        scene.update(Vec2::new(320.0, 240.0), UiInput::default());
        assert_eq!(scene.focused_widget(), Some(first_inside));

        let dismissed = scene.update(
            Vec2::new(320.0, 240.0),
            UiInput {
                cancel: true,
                ..UiInput::default()
            },
        );
        assert_eq!(
            dismissed.actions,
            vec![UiAction::new(modal_id, UiActionKind::Dismissed)]
        );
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
                secondary_pointer_pressed: false,
                secondary_pointer_released: false,
                activate: false,
                cancel: false,
                text_edit: None,
                scroll_delta: Vec2::ZERO,
                delta_seconds: 0.0,
                modifiers: UiModifiers::default(),
                window_focused: None,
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
                secondary_pointer_pressed: false,
                secondary_pointer_released: false,
                activate: false,
                cancel: false,
                text_edit: None,
                scroll_delta: Vec2::ZERO,
                delta_seconds: 0.0,
                modifiers: UiModifiers::default(),
                window_focused: None,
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
                secondary_pointer_pressed: false,
                secondary_pointer_released: false,
                activate: false,
                cancel: false,
                text_edit: None,
                scroll_delta: Vec2::ZERO,
                delta_seconds: 0.0,
                modifiers: UiModifiers::default(),
                window_focused: None,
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
        assert_eq!(
            scene
                .root()
                .as_any()
                .downcast_ref::<Panel>()
                .unwrap()
                .vertical_scroll_offset(),
            0.0
        );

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
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<Panel>()
                .unwrap()
                .vertical_scroll_offset()
                > 0.0
        );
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
        assert!(settled.timings.tree_nodes_visited < entered.timings.tree_nodes_visited);
        assert_eq!(settled.timings.widgets_advanced, 1);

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
    fn portal_animation_reuses_the_static_scene_mesh() {
        let mut root = Panel::new();
        root.push(Button::new("Static background"));
        let drawer = Drawer::new(Box::new(Button::new("Animated portal")));
        let drawer_id = drawer.id();
        root.push(drawer);
        let mut scene = UiScene::new(root);
        let size = Vec2::new(640.0, 360.0);
        scene.update(size, UiInput::default());

        scene
            .widget_mut(drawer_id)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<Drawer>())
            .expect("drawer")
            .set_open(true);
        let first = scene.update(
            size,
            UiInput {
                delta_seconds: 1.0 / 60.0,
                ..UiInput::default()
            },
        );
        assert!(first.mesh_changed);
        assert!(!first.timings.base_mesh_reused);

        let next = scene.update(
            size,
            UiInput {
                delta_seconds: 1.0 / 60.0,
                ..UiInput::default()
            },
        );
        assert!(next.mesh_changed);
        assert!(next.timings.base_mesh_reused);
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
    fn widget_index_rejects_duplicate_ids_instead_of_routing_ambiguously() {
        let first = TestLeaf::new();
        let duplicate_id = first.id;
        let mut second = TestLeaf::new();
        second.id = duplicate_id;
        let mut root = Panel::new();
        root.add_child(Box::new(first));
        root.add_child(Box::new(second));
        let mut scene = UiScene::new(root);

        scene.render(Vec2::new(240.0, 140.0));

        assert!(scene.duplicate_widget_ids().any(|id| id == duplicate_id));
        assert_eq!(scene.with_widget(duplicate_id, Widget::id), None);
    }

    #[test]
    fn structure_preserving_widget_mutation_reuses_the_widget_index() {
        let label = Label::new("before");
        let label_id = label.id();
        let mut root = Panel::new();
        root.add_child(Box::new(label));
        let mut scene = UiScene::new(root);
        scene.render(Vec2::new(240.0, 140.0));

        assert!(!scene.widget_index_dirty);
        scene.with_widget_mut_preserving_structure(label_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<Label>()
                .expect("label ID must still resolve")
                .set_text("after");
        });

        assert!(!scene.widget_index_dirty);
        scene.render(Vec2::new(240.0, 140.0));
        assert_eq!(
            scene.with_widget(label_id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Label>()
                    .expect("label type must remain stable")
                    .text()
                    .to_owned()
            }),
            Some("after".to_owned())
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
        scene.set_theme(light).unwrap();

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
    fn runtime_theme_switch_reaches_hidden_and_inactive_descendants_once() {
        let hidden_button = Button::new("Hidden");
        let hidden_button_id = hidden_button.id();
        let mut modal = Modal::new(Box::new(hidden_button));
        modal.set_visible(false);

        let active_button = Button::new("Active");
        let inactive_button = Button::new("Inactive");
        let inactive_button_id = inactive_button.id();
        let mut tabs = TabView::new();
        tabs.push_page(TabPage::with_widget("Active", Box::new(active_button)));
        tabs.push_page(TabPage::with_widget("Inactive", Box::new(inactive_button)));

        let mut root = Panel::new();
        root.add_child(Box::new(modal));
        root.add_child(Box::new(tabs));
        let mut scene = UiScene::new(root);
        let light = Theme::light();
        scene.set_theme(light).unwrap();

        for id in [hidden_button_id, inactive_button_id] {
            let button = scene
                .widget(id)
                .and_then(|widget| widget.as_any().downcast_ref::<Button>())
                .expect("all retained descendants stay indexed and themed");
            assert_eq!(button.style().normal.background, light.palette.surface);
        }
    }

    #[test]
    fn semantics_tree_uses_scene_visibility_enabled_and_focus_state() {
        let button = Button::new("Run");
        let button_id = button.id();
        let mut hidden_modal = Modal::new(Box::new(Button::new("Hidden action")));
        let hidden_modal_id = hidden_modal.id();
        hidden_modal.set_visible(false);
        let mut root = Panel::new();
        root.add_child(Box::new(button));
        root.add_child(Box::new(hidden_modal));
        let mut scene = UiScene::new(root);
        scene.render(Vec2::new(320.0, 180.0));
        scene.request_focus(button_id);
        scene.update(Vec2::new(320.0, 180.0), UiInput::default());

        let tree = scene.semantics_tree().expect("visible root semantics");
        let button = tree.find(button_id).expect("button semantics");
        assert_eq!(button.semantics.role, crate::widgets::SemanticsRole::Button);
        assert_eq!(button.semantics.label.as_deref(), Some("Run"));
        assert!(button.enabled);
        assert!(button.focused);
        assert!(tree.find(hidden_modal_id).is_none());
    }

    #[test]
    fn modal_overlay_is_arranged_against_the_scene_viewport_not_its_parent_stage() {
        let modal = Modal::new(Box::new(Button::new("Confirm")));
        let modal_id = modal.id();
        let mut local_stage = SizeBox::new().with_child(modal);
        local_stage.set_width(Some(180.0));
        local_stage.set_height(Some(90.0));
        let mut root = Panel::new();
        root.add_child(Box::new(local_stage));
        let mut scene = UiScene::new(root);
        let viewport = Vec2::new(640.0, 360.0);

        scene.render(viewport);

        let bounds = scene
            .with_widget(modal_id, Widget::bounds)
            .expect("visible modal remains in the scene index");
        assert_eq!(bounds, Rect::from_min_max(Vec2::ZERO, viewport));
        assert_eq!(scene.overlay_manager().entries().len(), 1);
        assert_eq!(scene.overlay_manager().entries()[0].bounds, bounds);
    }

    #[test]
    fn window_focus_suspends_visual_semantic_and_ime_focus_without_losing_target() {
        let input = TextInput::new();
        let input_id = input.id();
        let mut root = Panel::new();
        root.add_child(Box::new(input));
        let mut scene = UiScene::new(root);
        scene.request_focus_next();
        let active = scene.update(Vec2::new(320.0, 180.0), UiInput::default());

        assert_eq!(scene.focused_widget(), Some(input_id));
        assert!(scene.is_focus_visible());
        assert!(active.ime_position.is_some());

        let inactive = scene.update(
            Vec2::new(320.0, 180.0),
            UiInput {
                window_focused: Some(false),
                ..UiInput::default()
            },
        );
        assert_eq!(scene.focused_widget(), Some(input_id));
        assert!(!scene.is_window_focused());
        assert!(!scene.is_focus_visible());
        assert!(inactive.ime_position.is_none());
        assert!(
            !scene
                .semantics_tree()
                .unwrap()
                .find(input_id)
                .unwrap()
                .focused
        );

        let restored = scene.update(
            Vec2::new(320.0, 180.0),
            UiInput {
                window_focused: Some(true),
                ..UiInput::default()
            },
        );
        assert!(scene.is_focus_visible());
        assert!(restored.ime_position.is_some());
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

    #[test]
    fn dropdown_popup_selects_an_item_without_reflowing_later_siblings() {
        let mut dropdown = Dropdown::new("Actions");
        dropdown.push(MenuEntry::item("copy", "Copy")).unwrap();
        dropdown.push(MenuEntry::item("delete", "Delete")).unwrap();
        let dropdown_id = dropdown.id();

        let mut root = Panel::new();
        root.set_padding(0.0);
        root.set_spacing(8.0);
        root.add_child(Box::new(dropdown));
        let sibling_id = root.push(Button::new("Later sibling"));
        let mut scene = UiScene::new(root);
        let size = Vec2::new(320.0, 240.0);
        scene.update(size, UiInput::default());
        let sibling_before = scene.widget(sibling_id).unwrap().bounds();

        let trigger = scene.widget(dropdown_id).unwrap().bounds();
        let trigger_position = (trigger.min + trigger.max) * 0.5;
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: trigger_position,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: trigger_position,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );

        let popup = scene
            .widget(dropdown_id)
            .and_then(|widget| widget.as_any().downcast_ref::<Dropdown>())
            .and_then(Dropdown::popup_bounds)
            .expect("dropdown opens into an overlay");
        assert_eq!(scene.widget(sibling_id).unwrap().bounds(), sibling_before);

        let item_position = Vec2::new(popup.min.x + 16.0, popup.min.y + 16.0);
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: item_position,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        let selected = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: item_position,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );

        assert!(selected.actions.iter().any(|action| {
            action.source == dropdown_id
                && action.kind == UiActionKind::Activated
                && action.value == UiActionValue::Text("copy".to_owned())
        }));
        assert!(
            scene
                .widget(dropdown_id)
                .and_then(|widget| widget.as_any().downcast_ref::<Dropdown>())
                .is_some_and(|dropdown| !dropdown.is_open())
        );
    }

    #[test]
    fn stationary_pointer_frame_retains_the_splitter_cursor() {
        let mut dock = DockPanel::new();
        dock.style_mut().padding = Vec2::ZERO;
        dock.set_left(
            DockItem::new(Label::new("Explorer"), DockSize::Pixels(100.0)).resizable(true),
        );
        dock.set_center(Label::new("Editor"));
        let mut scene = UiScene::new(dock);
        let size = Vec2::new(400.0, 240.0);
        scene.update(size, UiInput::default());
        let position = Vec2::new(101.0, 120.0);

        let entered = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position,
                    ..Default::default()
                }),
                ..UiInput::default()
            },
        );
        assert_eq!(entered.cursor_icon, Some(CursorIcon::EwResize));

        let stationary = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position,
                    ..Default::default()
                }),
                delta_seconds: 1.0 / 60.0,
                ..UiInput::default()
            },
        );
        assert_eq!(stationary.cursor_icon, None);

        let left = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(40.0, 120.0),
                    ..Default::default()
                }),
                ..UiInput::default()
            },
        );
        assert_eq!(left.cursor_icon, Some(CursorIcon::Default));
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

        fn apply_event_state(
            &mut self,
            interaction: EventState,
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
    fn portal_modal_retargets_pointer_to_child_over_a_later_flow_sibling() {
        let confirm = Button::new("Confirm");
        let confirm_id = confirm.id();
        let modal = Modal::new(Box::new(confirm));
        let modal_id = modal.id();
        let mut cover = SizeBox::new();
        cover.set_width(Some(320.0));
        cover.set_height(Some(240.0));
        let cover_id = cover.id();
        let mut root = Panel::new();
        root.set_padding(0.0);
        root.set_spacing(0.0);
        root.add_child(Box::new(modal));
        root.add_child(Box::new(cover));
        let mut scene = UiScene::new(root);
        let size = Vec2::new(320.0, 240.0);
        scene.render(size);
        let confirm_bounds = scene.widget(confirm_id).unwrap().bounds();
        let point = (confirm_bounds.min + confirm_bounds.max) * 0.5;

        let normal_path = pointer_event_path(scene.root(), point);
        assert_eq!(normal_path.last(), Some(&cover_id));
        assert!(!normal_path.contains(&modal_id));
        let overlay_path = blocking_overlay_path(scene.root(), point).unwrap();
        assert!(overlay_path.contains(&modal_id));
        assert_eq!(overlay_path.last(), Some(&confirm_id));

        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: point,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        let clicked = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: point,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );
        assert!(clicked.actions.iter().any(|action| {
            action.source == confirm_id && action.kind == UiActionKind::Activated
        }));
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
            Some(Rect::from_min_max(
                Vec2::new(12.0, 12.0),
                Vec2::new(308.0, 168.0),
            ))
        );
    }

    #[test]
    fn clipped_container_scopes_descendant_overlay_viewport() {
        let events = Rc::new(RefCell::new(Vec::new()));
        let prepared_viewport = Rc::new(RefCell::new(None));
        let probe = EventProbe::new(events, prepared_viewport.clone());
        let mut scroll = ScrollView::with_content(Box::new(probe));
        scroll.set_padding(Vec2::splat(12.0));
        let scroll_id = scroll.id();
        let mut root = Panel::new();
        root.set_padding(0.0);
        root.push(scroll);
        let mut scene = UiScene::new(root);

        scene.update(Vec2::new(320.0, 180.0), UiInput::default());

        let expected = scene
            .widget(scroll_id)
            .and_then(|widget| widget.as_any().downcast_ref::<ScrollView>())
            .map(ScrollView::viewport_rect)
            .unwrap();
        assert_eq!(*prepared_viewport.borrow(), Some(expected));
        assert_ne!(
            expected,
            Rect::from_min_max(Vec2::ZERO, Vec2::new(320.0, 180.0))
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
