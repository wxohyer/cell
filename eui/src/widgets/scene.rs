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

use cell_graphics::{UiMesh, UiMeshCheckpoint};
use input::UiModifiers;
use math::{Rect, Vec2};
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

mod bounded_semantics;
mod clipboard;
mod composition;
mod focus;
mod index;
mod lookup;
mod routing;
mod semantics;
use composition::*;
use focus::*;
use index::*;
use lookup::*;
use routing::*;

/// Qualification for reusing the already composed final mesh. This is small
/// overlay/focus/resource metadata, never a second Widget or render authority.
#[derive(Clone, PartialEq)]
struct FinalCompositionState {
    overlays: Vec<(OverlayEntry, Option<crate::OverlayDescriptor>)>,
    focused: Option<WidgetId>,
    focus_visible: bool,
    window_focused: bool,
    focus_scope: Option<WidgetId>,
    focus_roots: Option<Vec<WidgetId>>,
    keyboard_overlay: Option<WidgetId>,
    font: crate::TextureVersion,
    images: crate::TextureVersion,
    image_limits_revision: u64,
}

/// UI 场景：保存根节点和共享字体图集，负责驱动布局与绘制
pub struct UiScene {
    root: WidgetRef,
    widget_index: WidgetTreeIndex,
    widget_index_dirty: bool,
    font: SharedFontAtlas,
    images: SharedImageAtlas,
    icons: Option<crate::SharedIconResources>,
    prepared_icons: crate::icon_resources::PreparedIconFrame,
    cached_icon_stamp: crate::IconPaintStamp,
    icon_pending: bool,
    icon_dpr: f32,
    observed_image_limits_revision: u64,
    focus: FocusManager,
    overlays: OverlayManager,
    cached_mesh: SharedUiMesh,
    cached_base_checkpoint: Option<UiMeshCheckpoint>,
    cached_portal_owners: HashSet<WidgetId>,
    cached_final_composition: Option<FinalCompositionState>,
    last_mesh_reused: bool,
    last_base_mesh_reused: bool,
    animations_active: bool,
    active_widgets: HashSet<WidgetId>,
    dirty: bool,
    pending_keyboard_focus: Option<WidgetId>,
    last_size: Option<Vec2>,
    root_slot_layout: bool,
    last_pointer_position: Option<Vec2>,
    pointer_capture: Option<Vec<WidgetId>>,
    pointer_capture_button: PointerButton,
    pointer_hover_path: Vec<WidgetId>,
    theme: Theme,
    window_focused: bool,
    clipboard: crate::clipboard::ClipboardTransactions,
    clipboard_completions: Vec<crate::ClipboardCompletion>,
    overlay_keyboard_owner: Option<WidgetId>,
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
    pub accessibility: Option<crate::semantics::QueuedSemanticsAction>,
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
    /// The unified wheel route stopped propagation or actually scrolled a widget.
    pub wheel_consumed: bool,
    /// CPU timings for the main retained-UI phases in this update.
    pub timings: UiFrameTimings,
    /// Widget-independent application output consumed by application commands.
    pub actions: Vec<UiAction>,
    /// At most one guarded operation can occupy a canonical input batch.
    semantics_dispatch: Option<crate::SemanticsDispatchTicket>,
    bounded_semantics_edges: Option<Vec<(WidgetId, WidgetId, usize)>>,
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
    event_paint_owners: HashSet<WidgetId>,
    semantic_activation_target: Option<WidgetId>,
    overlay_keyboard_target: Option<WidgetId>,
    window_focused: Option<bool>,
}

impl UiFrame {
    /// True only on the actual update that removed this guarded input entry,
    /// including a rejected/cancelled entry. It does not imply author acceptance.
    pub fn contains_semantics_dispatch(&self, ticket: &crate::SemanticsDispatchTicket) -> bool {
        self.semantics_dispatch
            .as_ref()
            .is_some_and(|actual| actual.same(ticket))
    }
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
        let icon_dpr = font.borrow().scale_factor();
        let mut scene = Self {
            root,
            widget_index: WidgetTreeIndex::default(),
            widget_index_dirty: true,
            font,
            images,
            icons: None,
            prepared_icons: Default::default(),
            cached_icon_stamp: Default::default(),
            icon_pending: false,
            icon_dpr,
            observed_image_limits_revision: 0,
            focus: FocusManager::default(),
            overlays: OverlayManager::default(),
            cached_mesh: Arc::new(UiMesh::default()),
            cached_base_checkpoint: None,
            cached_portal_owners: HashSet::new(),
            cached_final_composition: None,
            last_mesh_reused: false,
            last_base_mesh_reused: false,
            animations_active: false,
            active_widgets: HashSet::new(),
            dirty: true,
            pending_keyboard_focus: None,
            last_size: None,
            root_slot_layout: false,
            last_pointer_position: None,
            pointer_capture: None,
            pointer_capture_button: PointerButton::Primary,
            pointer_hover_path: Vec::new(),
            theme,
            window_focused: true,
            clipboard: Default::default(),
            clipboard_completions: Vec::new(),
            overlay_keyboard_owner: None,
        };
        apply_theme_to_tree(scene.root.as_mut(), &theme);
        scene.rebuild_widget_index();
        scene
    }

    /// Opt in to allocating the viewport exactly to a Slot-capable root.
    /// Existing scenes retain their root's legacy intrinsic arrangement.
    pub fn set_root_slot_layout(&mut self, enabled: bool) {
        if self.root_slot_layout != enabled {
            self.root_slot_layout = enabled;
            self.last_size = None;
            self.dirty = true;
        }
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

    /// Actual retained focus order, filtered by visibility, enabled state, tab
    /// index and the current modal scope. No author hierarchy is consulted.
    pub fn navigation_focus_order(&self) -> Vec<WidgetId> {
        self.widget_index.focus_order(self.focus.active_roots())
    }
    pub fn navigation_modal_scope(&self) -> Option<WidgetId> {
        self.focus.active_scope()
    }
    /// Queue a keyboard-origin focus transfer for a composition Host. The
    /// ordinary focus event/blur path runs in the next unified input transaction.
    pub fn request_keyboard_focus(&mut self, widget: WidgetId) -> bool {
        self.rebuild_widget_index();
        if !self
            .widget_index
            .focus_order(self.focus.active_roots())
            .contains(&widget)
        {
            return false;
        }
        self.pending_keyboard_focus = Some(widget);
        self.dirty = true;
        true
    }
    pub fn focused_widget(&self) -> Option<WidgetId> {
        self.focus.current()
    }

    /// A read-only lease generation, including focus-away-and-back and window deactivation.
    pub fn focus_generation(&self) -> u64 {
        self.focus.generation()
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
            || self.images.borrow().limits_revision() != self.observed_image_limits_revision
            || self.icon_pending
            || self
                .icons
                .as_ref()
                .is_some_and(|i| i.borrow().stamp(self.icon_dpr) != self.prepared_icons.stamp)
            || self.animations_active
            || summarize_tree(self.root()).needs_frame
    }

    /// Returns the authoritative back-to-front overlay stack for the last frame.
    pub fn overlay_manager(&self) -> &OverlayManager {
        &self.overlays
    }

    /// Read-only arbitration for a host surface behind this scene. Uses the
    /// last arranged routing geometry, overlays, clips and actual capture.
    /// Paint-only labels/panels do not reserve a transparent host background.
    pub fn blocks_host_pointer_at(&self, position: Vec2) -> bool {
        if !position.x.is_finite() || !position.y.is_finite() {
            return true;
        }
        if self.overlays.topmost_blocking(position).is_some() {
            return true;
        }
        if self.pointer_capture.as_ref().is_some_and(|path| {
            !path.is_empty()
                && path.iter().all(|id| {
                    self.widget_index
                        .active_state(*id)
                        .is_some_and(WidgetState::accepts_pointer)
                })
        }) {
            return true;
        }
        routing::blocks_host_pointer_at(self.root(), position)
    }

    /// Read-only target arbitration over the last arranged scene. This shares
    /// the retained router's overlay, clip, translation and inert ordering;
    /// it neither focuses a widget nor begins an input transaction.
    pub fn hit_test_widget(&self, position: Vec2) -> Option<WidgetId> {
        if !position.x.is_finite() || !position.y.is_finite() {
            return None;
        }
        let path = blocking_overlay_path_from_manager(
            self.root(),
            &self.widget_index,
            &self.overlays,
            position,
        )
        .or_else(|| hit_test_path(self.root(), position))?;
        if !self.focus.accepts_path(&path) {
            return None;
        }
        path.last().copied()
    }

    /// Wheel arbitration additionally includes arranged scroll containers in
    /// the real hit path, including non-focusable containers with label content.
    pub fn blocks_host_wheel_at(&self, position: Vec2) -> bool {
        self.blocks_host_pointer_at(position)
            || routing::blocks_host_wheel_at(self.root(), position)
    }

    /// Builds the current platform-neutral accessibility tree.
    ///
    /// Hidden and collapsed widgets are omitted. The snapshot uses the same
    /// visibility, enabled and focus state as hit testing and keyboard routing.
    pub fn semantics_tree(&self) -> Option<SemanticsNode> {
        self.build_semantics_tree()
    }

    /// Invalidate display-qualified interaction without changing author state or OS focus.
    pub fn retire_display_input(&mut self) {
        if let Some(widget) = self.focus.current() {
            self.retire_widget_edit_session(widget, true);
        }
        self.focus.invalidate_lease();
        self.pending_keyboard_focus = None;
        if let Some(path) = self.pointer_capture.take() {
            let pointer = PointerState {
                position: self.last_pointer_position.unwrap_or(Vec2::ZERO),
                ..Default::default()
            };
            let button = self.pointer_capture_button;
            let mut cancelled = UiFrame::default();
            dispatch_pointer_event_on_path(
                self.root_mut(),
                pointer,
                button,
                PointerEventKind::Cancel,
                &path,
                UiModifiers::default(),
                &mut cancelled,
            );
        }
        self.pointer_hover_path.clear();
        self.last_pointer_position = None;
        self.reset_clipboard_session();
        self.dirty = true;
        self.last_size = None;
    }

    /// Observe a real Host focus fact while display input is suspended.
    pub fn observe_suspended_window_focus(&mut self, focused: bool) {
        if self.window_focused != focused {
            self.window_focused = focused;
            self.focus.invalidate_lease();
            self.dirty = true;
        }
    }

    fn reject_unpresentable_transactions(&mut self, inputs: &[UiInputTransaction]) -> UiFrame {
        for transaction in inputs {
            if let Some(focused) = transaction.input.window_focused {
                self.observe_suspended_window_focus(focused);
            }
            if let Some(action) = &transaction.accessibility {
                action.reject(crate::SemanticsRejection::TargetUnavailable);
            }
        }
        self.retire_display_input();
        UiFrame {
            window_focused: Some(self.window_focused),
            ..UiFrame::default()
        }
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
        if !scale_factor.is_finite() || scale_factor <= 0.0 {
            return false;
        }
        let changed = self.font.borrow_mut().set_scale_factor(scale_factor);
        let icon_changed = self.icon_dpr != scale_factor;
        if !changed && !icon_changed {
            return false;
        }
        self.icon_dpr = scale_factor;
        self.dirty = true;
        // Fractional DPI changes can affect font-backed intrinsic geometry.
        self.last_size = None;
        true
    }

    pub fn scale_factor(&self) -> f32 {
        self.icon_dpr
    }
    pub fn set_icon_resources(&mut self, icons: crate::SharedIconResources) {
        self.icons = Some(icons);
        self.dirty = true;
        self.cached_base_checkpoint = None;
    }
    pub fn icon_resources(&self) -> Option<crate::SharedIconResources> {
        self.icons.clone()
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

    /// 根据输入状态驱动控件交互并输出渲染结果
    pub fn update(&mut self, size: Vec2, input: UiInput) -> UiFrame {
        let delta_seconds = input.delta_seconds;
        self.update_transactions(
            size,
            vec![UiInputTransaction {
                accessibility: None,
                input,
                focus: None,
                semantic: None,
            }],
            delta_seconds,
        )
    }

    /// Delivers one already normalized semantic event to an embedded scene.
    /// Pointer and window state still use the ordinary input transaction.
    pub fn update_with_event(&mut self, size: Vec2, input: UiInput, event: UiEventKind) -> UiFrame {
        let delta_seconds = input.delta_seconds;
        self.update_transactions(
            size,
            vec![UiInputTransaction {
                accessibility: None,
                input,
                focus: None,
                semantic: Some(vec![event]),
            }],
            delta_seconds,
        )
    }

    /// Dispatch one assistive action through the same focus, scrolling and ordered input
    /// transaction path as UiRuntime. Embedded scenes retain their own widget ownership.
    pub fn update_with_semantics_action(
        &mut self,
        size: Vec2,
        input: UiInput,
        request: crate::SemanticsActionRequest,
    ) -> UiFrame {
        let delta_seconds = input.delta_seconds;
        self.update_transactions(
            size,
            vec![UiInputTransaction {
                input,
                focus: None,
                semantic: None,
                accessibility: Some(crate::semantics::QueuedSemanticsAction::plain(request)),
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
        let font = self.font.clone();
        super::widget::with_font_measurement_context(&font, || {
            self.update_transactions_inner(size, inputs, delta_seconds)
        })
    }
    fn update_transactions_inner(
        &mut self,
        size: Vec2,
        inputs: Vec<UiInputTransaction>,
        delta_seconds: f32,
    ) -> UiFrame {
        if self.font.borrow().last_error().is_some() {
            return self.reject_unpresentable_transactions(&inputs);
        }
        self.refresh_resource_dirtiness();
        let size_changed = self
            .last_size
            .map(|previous| previous.x != size.x || previous.y != size.y)
            .unwrap_or(true);
        let idle_input = inputs.iter().all(|transaction| {
            transaction.accessibility.is_none()
                && transaction.focus.is_none()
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
                self.arrange_root(size);
            });
            let viewport = Rect::from_min_max(Vec2::ZERO, size);
            prepare_overlays(self.root.as_mut(), viewport, viewport);
            self.dirty = true;
        }
        if needs_layout || self.widget_index_dirty {
            self.rebuild_widget_index();
        }
        if needs_layout || initial_tree.invalidation.needs_paint() {
            if !needs_layout {
                let viewport = Rect::from_min_max(Vec2::ZERO, size);
                prepare_overlays(self.root.as_mut(), viewport, viewport);
            }
            self.overlays = collect_overlay_manager(self.root.as_ref());
            self.refresh_overlay_keyboard_owner();
        }
        let mut layout_elapsed = layout_started.elapsed();
        let interaction_started = Instant::now();

        let mut frame = UiFrame {
            window_focused: Some(self.window_focused),
            motion_delta_seconds: delta_seconds,
            motion_theme: self.theme.motion,
            ..UiFrame::default()
        };
        let mut transaction_layout_passes = 0;
        let mut pending_paint_requested = false;
        let mut pending_paint_owners = HashSet::new();
        let mut input_mesh_preparation = Duration::ZERO;
        let mut input_mesh_changed = false;
        let mut input_base_changed = false;
        self.refresh_overlay_keyboard_owner();
        let mut announced_focus = self.focus.current();
        for (transaction_index, transaction) in inputs.iter().enumerate() {
            // Layout may have measured failed text. Do not hit-test its fallback
            // empty geometry, including after a preceding transaction relayout.
            if self.font.borrow().last_error().is_some() {
                return self.reject_unpresentable_transactions(&inputs[transaction_index..]);
            }
            let input = &transaction.input;
            let content_transaction = transaction.accessibility.is_some()
                || transaction.focus.is_some()
                || transaction
                    .semantic
                    .as_ref()
                    .is_some_and(|events| !events.is_empty())
                || !input_is_idle(input, self.last_pointer_position, self.window_focused);
            if content_transaction {
                self.refresh_resource_dirtiness();
                self.dirty |=
                    tree_invalidation(self.root.as_ref()).needs_paint() || pending_paint_requested;
                if self.dirty || self.cached_base_checkpoint.is_none() {
                    // Logical measurement is pixel-free. Complete the existing CPU paint
                    // candidate before any content event can mutate a Widget. This is not
                    // a GPU-presented qualification; the Host still owns that boundary.
                    let preparation_started = Instant::now();
                    self.prepare_icons_after_layout();
                    if pending_paint_requested && pending_paint_owners.is_empty() {
                        pending_paint_owners.insert(self.root.id());
                    }
                    self.render_after_layout(
                        pending_paint_requested.then_some(&pending_paint_owners),
                    );
                    input_mesh_preparation += preparation_started.elapsed();
                    input_mesh_changed |= !self.last_mesh_reused;
                    input_base_changed |= !self.last_base_mesh_reused;
                    pending_paint_requested = false;
                    pending_paint_owners.clear();
                    if self.font.borrow().last_error().is_some() {
                        self.cached_base_checkpoint = None;
                        self.cached_final_composition = None;
                        self.dirty = true;
                        let mut rejected =
                            self.reject_unpresentable_transactions(&inputs[transaction_index..]);
                        rejected.timings.layout = layout_elapsed;
                        rejected.timings.mesh = input_mesh_preparation;
                        rejected.timings.interaction = interaction_started
                            .elapsed()
                            .saturating_sub(input_mesh_preparation);
                        return rejected;
                    }
                }
            }
            // Keep each transaction's new paint requests separate from the accumulated
            // frame record, so an already prepared owner does not force every next gate.
            let prior_paint_requested = std::mem::take(&mut frame.event_paint_requested);
            let prior_paint_owners = std::mem::take(&mut frame.event_paint_owners);
            let scopes =
                collect_modal_focus_scopes(self.root(), &self.widget_index, &self.overlays);
            self.dirty |= sync_modal_focus(&mut self.focus, &self.widget_index, &scopes);
            self.dirty |= settle_focus(&mut self.focus, &self.widget_index);
            if let Some(widget) = self.pending_keyboard_focus.take()
                && self
                    .widget_index
                    .focus_order(self.focus.active_roots())
                    .contains(&widget)
            {
                self.focus.take_request();
                self.focus.take_traversal();
                self.dirty |= self.focus.set_keyboard_focus(Some(widget));
            }
            let navigation = match transaction.focus {
                Some(UiFocusRequest::Next) => Some(input::UiFocusNavigation::Next),
                Some(UiFocusRequest::Previous) => Some(input::UiFocusNavigation::Previous),
                _ => None,
            };
            frame.focused_widget = self.focus.current();
            frame.focus_visible = self.window_focused && self.focus.is_visible();
            let navigation_consumed = navigation.is_some_and(|direction| {
                let Some(target) = self.focus.current() else {
                    return false;
                };
                let Some(path) = self.widget_index.active_path(target).map(<[_]>::to_vec) else {
                    return false;
                };
                dispatch_event_along_path(
                    self.root_mut(),
                    &path,
                    &UiEvent {
                        kind: UiEventKind::FocusNavigation(direction),
                        target,
                    },
                    &mut frame,
                )
            });
            match transaction.focus {
                Some(UiFocusRequest::Next) if !navigation_consumed => self.request_focus_next(),
                Some(UiFocusRequest::Previous) if !navigation_consumed => {
                    self.request_focus_previous()
                }
                Some(UiFocusRequest::Next | UiFocusRequest::Previous) => {}
                Some(UiFocusRequest::Widget(id)) => self.request_focus(id),
                None => {}
            }
            let mut window_focus_changed = None;
            if let Some(window_focused) = input.window_focused
                && self.window_focused != window_focused
            {
                self.focus.invalidate_lease();
                self.window_focused = window_focused;
                frame.window_focused = Some(window_focused);
                window_focus_changed = Some(window_focused);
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
                    if !preserves_activation_focus(&self.widget_index, &blocking_overlay_path)
                        && self.focus.accepts_path(&blocking_overlay_path)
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
                    if !preserves_activation_focus(&self.widget_index, &hit_path)
                        && self.focus.accepts_path(&hit_path)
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
                        self.focus.active_roots(),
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
            self.cancel_invalid_pointer_capture(input.modifiers, &mut frame);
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
                    // Hand off a gesture only after its old owner has cleared its state.
                    if self.pointer_capture.is_some()
                        && self.pointer_capture_button != PointerButton::Primary
                    {
                        let path = self.pointer_capture.take().unwrap();
                        let button = self.pointer_capture_button;
                        dispatch_pointer_event_on_path(
                            self.root_mut(),
                            pointer,
                            button,
                            PointerEventKind::Cancel,
                            &path,
                            input.modifiers,
                            &mut frame,
                        );
                        frame.pointer_capture_request = None;
                    }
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
                    self.pointer_capture_button = PointerButton::Primary;
                }
                if pointer.released
                    && (self.pointer_capture.is_none()
                        || self.pointer_capture_button == PointerButton::Primary)
                {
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
                if moved
                    && !input.pointer_pressed
                    && !pointer.released
                    && !input.secondary_pointer_pressed
                    && !input.secondary_pointer_released
                {
                    let path = self
                        .pointer_capture
                        .clone()
                        .unwrap_or_else(|| hover_path.clone());
                    let button = if self.pointer_capture.is_some() {
                        self.pointer_capture_button
                    } else {
                        PointerButton::Primary
                    };
                    dispatch_pointer_event_on_path(
                        self.root_mut(),
                        pointer,
                        button,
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
                    // Hand off a gesture only after its old owner has cleared its state.
                    if self.pointer_capture.is_some()
                        && self.pointer_capture_button != PointerButton::Secondary
                    {
                        let path = self.pointer_capture.take().unwrap();
                        let button = self.pointer_capture_button;
                        dispatch_pointer_event_on_path(
                            self.root_mut(),
                            pointer,
                            button,
                            PointerEventKind::Cancel,
                            &path,
                            input.modifiers,
                            &mut frame,
                        );
                        frame.pointer_capture_request = None;
                    }
                    dispatch_pointer_event_on_path(
                        self.root_mut(),
                        pointer,
                        PointerButton::Secondary,
                        PointerEventKind::Down,
                        &hover_path,
                        input.modifiers,
                        &mut frame,
                    );
                    self.pointer_capture = match frame.pointer_capture_request.take() {
                        Some(request) => pointer_capture_path(&hover_path, request),
                        None => None,
                    };
                    self.pointer_capture_button = PointerButton::Secondary;
                }
                if input.secondary_pointer_released
                    && (self.pointer_capture.is_none()
                        || self.pointer_capture_button == PointerButton::Secondary)
                {
                    let path = self
                        .pointer_capture
                        .take()
                        .unwrap_or_else(|| hover_path.clone());
                    dispatch_pointer_event_on_path(
                        self.root_mut(),
                        pointer,
                        PointerButton::Secondary,
                        PointerEventKind::Up,
                        &path,
                        input.modifiers,
                        &mut frame,
                    );
                    frame.pointer_capture_request = None;
                    self.pointer_capture = None;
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
                    let button = self.pointer_capture_button;
                    dispatch_pointer_event_on_path(
                        self.root_mut(),
                        PointerState {
                            position,
                            pressed: false,
                            released: false,
                        },
                        button,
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
                    if let Some(&target) = path.last() {
                        let event = UiEvent {
                            kind: UiEventKind::Wheel(UiWheelEvent {
                                position,
                                delta: input.scroll_delta,
                            }),
                            target,
                        };
                        let stopped =
                            dispatch_event_along_path(self.root_mut(), &path, &event, &mut frame);
                        frame.wheel_consumed |= stopped
                            || scroll_along_path(self.root_mut(), &path, input.scroll_delta);
                    }
                }
            }

            // A pointer handler can enable a child and focus it atomically.
            if frame.post_interaction_layout && frame.event_focus_request.is_some() {
                self.rebuild_widget_index();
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

            self.refresh_overlay_keyboard_owner();
            frame.overlay_keyboard_target = self.overlay_keyboard_owner;
            let focused_id = self.overlay_keyboard_owner.or(self.focus.current());
            if let Some(events) = &transaction.semantic {
                for kind in events {
                    if let UiEventKind::Zoom { position, .. } = kind {
                        let path = if frame.blocking_overlay_path.is_empty() {
                            pointer_event_path(self.root(), *position)
                        } else {
                            frame.blocking_overlay_path.clone()
                        };
                        if let Some(&target) = path.last() {
                            let stopped = dispatch_event_along_path(
                                self.root_mut(),
                                &path,
                                &UiEvent {
                                    target,
                                    kind: kind.clone(),
                                },
                                &mut frame,
                            );
                            frame.wheel_consumed |= stopped;
                        }
                        continue;
                    }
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
                    let target = self
                        .overlay_keyboard_owner
                        .or(self.focus.current())
                        .unwrap_or_else(|| self.root.id());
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

            // Event handlers may enable an existing child or create a popup and
            // request its focus in the same transaction. Validate its current state.
            if frame.post_interaction_layout && frame.event_focus_request.is_some() {
                self.rebuild_widget_index();
            }

            self.dirty |= commit_event_focus_request(
                self.root.as_mut(),
                &self.widget_index,
                &mut self.focus,
                self.window_focused,
                &mut announced_focus,
                &mut frame,
            );

            if let Some(request) = &transaction.accessibility {
                self.dispatch_queued_accessibility(request, &mut frame, &mut announced_focus);
            }
            self.resolve_clipboard_intents(&mut frame);

            // Commit interaction geometry and scope before the next event, without
            // advancing animation clocks or generating intermediate meshes.
            let transaction_layout_started = Instant::now();
            if frame.post_interaction_layout {
                let font = self.font.clone();
                super::widget::with_font_measurement_context(&font, || {
                    self.arrange_root(size);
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
                // Scrolling and popup state changes can be paint-only. Their
                // source-space viewport must settle before the next input.
                if !frame.post_interaction_layout {
                    let viewport = Rect::from_min_max(Vec2::ZERO, size);
                    prepare_overlays(self.root.as_mut(), viewport, viewport);
                }
                self.rebuild_widget_index();
                self.overlays = collect_overlay_manager(self.root.as_ref());
                self.refresh_overlay_keyboard_owner();
            }
            let scopes =
                collect_modal_focus_scopes(self.root(), &self.widget_index, &self.overlays);
            self.dirty |= sync_modal_focus(&mut self.focus, &self.widget_index, &scopes);
            self.dirty |= settle_focus(&mut self.focus, &self.widget_index);
            self.cancel_invalid_pointer_capture(input.modifiers, &mut frame);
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
            // Escape and focus transitions may release capture without a pointer event.
            if matches!(
                frame.pointer_capture_request.take(),
                Some(PointerCaptureRequest::Release)
            ) {
                self.pointer_capture = None;
            }
            frame.focused_widget = settled;
            frame.focus_visible = self.is_focus_visible();
            frame.post_interaction_layout = false;
            frame.bounded_semantics_edges = None;
            layout_elapsed += transaction_layout_started.elapsed();
            pending_paint_requested |= frame.event_paint_requested;
            pending_paint_owners.extend(frame.event_paint_owners.iter().copied());
            frame.event_paint_requested |= prior_paint_requested;
            frame.event_paint_owners.extend(prior_paint_owners);
        }

        let prior_paint_owners = std::mem::take(&mut frame.event_paint_owners);
        let prior_paint_requested = std::mem::take(&mut frame.event_paint_requested);
        self.resolve_clipboard_intents(&mut frame);
        self.apply_clipboard_completions(&mut frame);
        let completion_paint_requested = frame.event_paint_requested;
        frame.event_paint_requested |= prior_paint_requested;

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
                self.arrange_root(size);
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
            if !frame.post_interaction_layout {
                let viewport = Rect::from_min_max(Vec2::ZERO, size);
                prepare_overlays(self.root.as_mut(), viewport, viewport);
            }
            self.overlays = collect_overlay_manager(self.root.as_ref());
            self.refresh_overlay_keyboard_owner();
        }
        let visible_modals_after_interaction =
            collect_modal_focus_scopes(self.root(), &self.widget_index, &self.overlays);
        let scope_changed = sync_modal_focus(
            &mut self.focus,
            &self.widget_index,
            &visible_modals_after_interaction,
        );
        let focus_changed = settle_focus(&mut self.focus, &self.widget_index);
        if scope_changed || focus_changed {
            self.dirty = true;
        }
        self.cancel_invalid_pointer_capture(
            inputs
                .last()
                .map(|transaction| transaction.input.modifiers)
                .unwrap_or_default(),
            &mut frame,
        );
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
        self.prepare_icons_after_layout();
        frame.timings.layout_passes = u32::from(needs_layout)
            + transaction_layout_passes
            + u32::from(frame.post_interaction_layout);
        frame.timings.layout = layout_elapsed;
        frame.timings.interaction = interaction_started
            .elapsed()
            .saturating_sub(input_mesh_preparation);
        let mesh_started = Instant::now();
        pending_paint_requested |=
            completion_paint_requested || !frame.event_paint_owners.is_empty();
        pending_paint_owners.extend(frame.event_paint_owners.iter().copied());
        frame.event_paint_owners.extend(prior_paint_owners);
        if pending_paint_requested && pending_paint_owners.is_empty() {
            pending_paint_owners.insert(self.root.id());
        }
        frame.mesh =
            self.render_after_layout(pending_paint_requested.then_some(&pending_paint_owners));
        frame.mesh_changed = input_mesh_changed || !self.last_mesh_reused;
        frame.timings.mesh_rebuilt = frame.mesh_changed;
        frame.timings.base_mesh_reused = !input_base_changed && self.last_base_mesh_reused;
        frame.timings.mesh = input_mesh_preparation + mesh_started.elapsed();
        frame.ime_position = self
            .window_focused
            .then(|| self.focused_text_input_caret_position())
            .flatten();
        frame
    }

    fn focused_text_input_caret_position(&self) -> Option<Vec2> {
        let focused = self.focus.current()?;
        let path = self.widget_index.active_path(focused)?;
        fn caret_on_path(
            widget: &dyn Widget,
            path: &[WidgetId],
            translation: Vec2,
        ) -> Option<Vec2> {
            if path.first() != Some(&widget.id()) {
                return None;
            }
            let translation = overlay_owner_translation(widget, translation);
            if path.len() == 1 {
                return widget
                    .ime_cursor_rect()
                    .map(|rect| Vec2::new(rect.min.x, rect.max.y) + translation);
            }
            // Scroll containers translate their retained children when painting and
            // routing input. The platform candidate window uses that same space.
            let child_translation = translation + widget.children_translation();
            let mut caret = None;
            widget.visit_children(&mut |child| {
                if child.id() == path[1] {
                    caret = caret_on_path(child, &path[1..], child_translation);
                }
            });
            caret
        }
        caret_on_path(self.root(), path, Vec2::ZERO)
    }
}

/// Supplies every overlay owner with the closest active content viewport.
///
/// Popup geometry stays inside scroll, tab, panel, window, and modal content
/// regions instead of crossing sibling dock surfaces. Modal and message layers
/// deliberately retain the full scene viewport.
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

/// Render-only command refreshes may start work after the previous update's
/// active registry was settled. Discover it without executing any widget code.
fn collect_active_widgets(widget: &dyn Widget, active: &mut HashSet<WidgetId>) {
    if widget.needs_frame() {
        active.insert(widget.id());
    }
    widget.visit_children(&mut |child| collect_active_widgets(child, active));
}

fn apply_theme_to_tree(widget: &mut dyn Widget, theme: &Theme) {
    widget.apply_theme(theme);
    widget.visit_all_children_mut(&mut |child| apply_theme_to_tree(child, theme));
}

#[cfg(test)]
fn append_overlay_layer(base: &mut UiMesh, layer: UiMesh, _bounds: &[Rect]) {
    if layer.is_empty() {
        return;
    }
    let mut compositor = cell_graphics::UiMeshBuilder::new();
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

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "scene/fixed_overlay_tests.rs"]
mod fixed_overlay_tests;

#[cfg(test)]
#[path = "scene/overlay_trigger_tests.rs"]
mod overlay_trigger_tests;

#[cfg(test)]
mod overlay_viewport_tests {
    use super::*;
    use crate::widgets::{Panel, ScrollView, Select, SizeBox, VBox};

    fn spacer(height: f32) -> SizeBox {
        let mut spacer = SizeBox::new();
        spacer.set_padding(Vec2::ZERO);
        spacer.set_height(Some(height));
        spacer
    }

    #[test]
    fn paint_only_scroll_and_popup_open_refresh_viewport_without_root_layout() {
        let select = Select::new(vec!["Desktop".into(), "Web".into()]);
        let select_id = select.id();
        let mut content = VBox::new();
        content.set_padding(Vec2::ZERO);
        content.set_spacing(0.0);
        content.push(spacer(300.0));
        content.push(select);
        content.push(spacer(300.0));
        let mut scroll = ScrollView::with_content(Box::new(content));
        scroll.set_padding(Vec2::ZERO);
        let scroll_id = scroll.id();
        let mut scene = UiScene::new(scroll);
        let size = Vec2::new(300.0, 200.0);
        scene.update(size, UiInput::default());
        let before = scene.with_widget(select_id, Widget::bounds).unwrap();
        scene
            .with_widget_mut_preserving_structure(scroll_id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ScrollView>()
                    .unwrap()
                    .set_scroll_offset(Vec2::new(0.0, 300.0));
            })
            .unwrap();
        scene
            .with_widget_mut_preserving_structure(select_id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Select>()
                    .unwrap()
                    .set_open(true);
            })
            .unwrap();

        let frame = scene.update(size, UiInput::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert_eq!(scene.with_widget(select_id, Widget::bounds), Some(before));
        let popup = scene
            .overlay_manager()
            .entries()
            .iter()
            .find(|entry| entry.owner == select_id)
            .unwrap()
            .bounds;
        assert!(popup.width() > 0.0 && popup.height() > 0.0);
        assert!(popup.min.y >= before.max.y - 300.0);
        assert!(popup.max.y <= size.y);
        assert!(!scene.needs_frame());
        assert!(!scene.update(size, UiInput::default()).mesh_changed);
    }

    #[test]
    fn select_in_panel_opens_with_full_width_when_available_viewport_is_unchanged() {
        let select = Select::new(vec!["Desktop".into(), "Web".into()]);
        let select_id = select.id();
        let mut panel = Panel::new();
        panel.push(select);
        let mut scene = UiScene::new(panel);
        let size = Vec2::new(320.0, 240.0);
        scene.update(size, UiInput::default());
        let field = scene.with_widget(select_id, Widget::bounds).unwrap();
        for _ in 0..2 {
            scene
                .with_widget_mut_preserving_structure(select_id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<Select>()
                        .unwrap()
                        .set_open(true);
                })
                .unwrap();
            let frame = scene.update(size, UiInput::default());
            assert_eq!(frame.timings.layout_passes, 0);
            let popup = scene
                .overlay_manager()
                .entries()
                .iter()
                .find(|entry| entry.owner == select_id)
                .unwrap()
                .bounds;
            assert_eq!(popup.min.x, field.min.x);
            assert_eq!(popup.width(), field.width());
            assert!(popup.min.y >= field.max.y && popup.height() > 32.0);
            assert!(popup.max.x <= size.x && popup.max.y <= size.y);
            assert!(!scene.needs_frame());
            scene
                .with_widget_mut_preserving_structure(select_id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<Select>()
                        .unwrap()
                        .set_open(false);
                })
                .unwrap();
            scene.update(size, UiInput::default());
            assert!(scene.overlay_manager().entries().is_empty());
        }
    }
}

#[cfg(test)]
mod root_slot_compatibility {
    use super::*;
    #[test]
    fn legacy_root_size_is_preserved_until_viewport_slot_is_requested() {
        let button = crate::Button::new("Root");
        let mut scene = UiScene::new(button);
        let viewport = Vec2::new(800.0, 600.0);
        scene.update(viewport, UiInput::default());
        let intrinsic = scene.root().bounds();
        assert!(intrinsic.width() < viewport.x && intrinsic.height() < viewport.y);
        scene.set_root_slot_layout(true);
        scene.update(viewport, UiInput::default());
        assert_eq!(scene.root().bounds().size(), viewport);
        scene.set_root_slot_layout(false);
        scene.update(viewport, UiInput::default());
        assert_eq!(scene.root().bounds(), intrinsic);
    }
}

#[cfg(test)]
mod focus_activation_tests;
#[cfg(test)]
#[path = "scene/multi_root_scope_tests.rs"]
mod multi_root_scope_tests;

#[cfg(test)]
#[path = "scene/host_pointer_tests.rs"]
mod host_pointer_tests;

#[cfg(test)]
#[path = "scene/runtime_input_semantics_tests.rs"]
mod runtime_input_semantics_tests;

#[cfg(test)]
mod wheel_consumption_tests {
    use super::*;
    use crate::{ItemLayout, LayoutLength, LayoutSize, OverlayPanel, OverlaySlot, SizeBox};
    fn input(point: Vec2, delta: f32) -> UiInput {
        UiInput {
            pointer: Some(PointerState {
                position: point,
                ..Default::default()
            }),
            scroll_delta: Vec2::new(0., delta),
            ..Default::default()
        }
    }
    fn scroll() -> crate::widgets::ScrollView {
        let mut body = SizeBox::new().with_child(crate::Label::new("tall"));
        body.set_height(Some(600.));
        crate::widgets::ScrollView::with_content(Box::new(body))
    }
    fn slot() -> OverlaySlot {
        OverlaySlot {
            item: ItemLayout {
                size: LayoutSize {
                    width: LayoutLength::Pixels(120.),
                    height: LayoutLength::Pixels(80.),
                },
                ..Default::default()
            },
            ..Default::default()
        }
    }
    #[test]
    fn actual_scroll_reports_consumption_and_boundary_returns_unconsumed() {
        let mut root = OverlayPanel::new();
        root.add_child(Box::new(scroll()), slot()).unwrap();
        let mut scene = UiScene::new(root);
        scene.set_root_slot_layout(true);
        scene.update(Vec2::new(240., 160.), UiInput::default());
        assert!(
            scene
                .update(Vec2::new(240., 160.), input(Vec2::new(20., 20.), 2000.))
                .wheel_consumed
        );
        assert!(
            !scene
                .update(Vec2::new(240., 160.), input(Vec2::new(20., 20.), 20.))
                .wheel_consumed
        );
        assert!(
            !scene
                .update(Vec2::new(240., 160.), input(Vec2::new(200., 120.), -20.))
                .wheel_consumed
        );
    }
    #[test]
    fn front_overlay_hit_does_not_scroll_covered_sibling() {
        let mut root = OverlayPanel::new();
        let scroller = scroll();
        let id = scroller.id();
        root.add_child(Box::new(scroller), slot()).unwrap();
        root.add_child(Box::new(crate::Button::new("front")), slot())
            .unwrap();
        let mut scene = UiScene::new(root);
        scene.set_root_slot_layout(true);
        scene.update(Vec2::new(240., 160.), UiInput::default());
        assert!(
            !scene
                .update(Vec2::new(240., 160.), input(Vec2::new(20., 20.), 40.))
                .wheel_consumed
        );
        assert_eq!(
            scene.with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<crate::widgets::ScrollView>()
                .unwrap()
                .scroll_offset()),
            Some(Vec2::ZERO)
        );
    }
}

#[cfg(test)]
mod navigation_delegate_tests {
    use super::*;
    use std::any::Any;
    use std::cell::Cell;
    struct Delegate {
        button: crate::Button,
        consumed: Rc<Cell<usize>>,
    }
    impl Widget for Delegate {
        fn id(&self) -> WidgetId {
            self.button.id()
        }
        fn preferred_size(&self) -> Vec2 {
            self.button.preferred_size()
        }
        fn layout(&mut self, origin: Vec2, size: Vec2) {
            self.button.layout(origin, size);
        }
        fn bounds(&self) -> Rect {
            self.button.bounds()
        }
        fn render(&self, renderer: &mut crate::Renderer) {
            self.button.render(renderer);
        }
        fn is_dirty(&self) -> bool {
            self.button.is_dirty()
        }
        fn mark_clean(&mut self) {
            self.button.mark_clean();
        }
        fn is_focusable(&self) -> bool {
            true
        }
        fn handle_event(&mut self, ctx: &mut crate::EventContext<'_>, event: &UiEvent) {
            if matches!(event.kind, UiEventKind::FocusNavigation(_)) && ctx.is_focused() {
                self.consumed.set(self.consumed.get() + 1);
                ctx.stop_propagation();
            } else {
                self.button.handle_event(ctx, event);
            }
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }
    }
    #[test]
    fn focused_delegate_consumes_navigation_and_default_widgets_keep_original_ring() {
        let count = Rc::new(Cell::new(0));
        let delegate = Delegate {
            button: crate::Button::new("delegate"),
            consumed: count.clone(),
        };
        let id = delegate.id();
        let mut root = crate::VBox::new();
        root.push(delegate);
        root.push(crate::Button::new("other"));
        let mut runtime = crate::UiRuntime::new(UiScene::new(root));
        runtime.focus_widget(id);
        runtime.update(Vec2::new(300., 150.));
        runtime.focus_next();
        runtime.update(Vec2::new(300., 150.));
        assert_eq!(count.get(), 1);
        assert_eq!(runtime.scene().focused_widget(), Some(id));
        runtime.focus_previous();
        runtime.update(Vec2::new(300., 150.));
        assert_eq!(count.get(), 2);
        let first = crate::Button::new("first");
        let first_id = first.id();
        let second = crate::Button::new("second");
        let second_id = second.id();
        let mut root = crate::VBox::new();
        root.push(first);
        root.push(second);
        let mut runtime = crate::UiRuntime::new(UiScene::new(root));
        runtime.focus_widget(first_id);
        runtime.update(Vec2::new(300., 150.));
        runtime.focus_next();
        runtime.update(Vec2::new(300., 150.));
        assert_eq!(runtime.scene().focused_widget(), Some(second_id));
        runtime.focus_previous();
        runtime.update(Vec2::new(300., 150.));
        assert_eq!(runtime.scene().focused_widget(), Some(first_id));
    }
}

#[cfg(test)]
#[path = "scene/performance_regression_tests.rs"]
mod performance_regression_tests;

#[cfg(test)]
mod font_measurement_input_gate_tests {
    use super::*;

    struct GatePaintProbe {
        id: WidgetId,
        bounds: Rect,
        text: String,
        dirty: WidgetInvalidation,
        renders: Rc<std::cell::Cell<usize>>,
        downs: Rc<std::cell::Cell<usize>>,
        mutate_on_down: bool,
    }
    impl Widget for GatePaintProbe {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn preferred_size(&self) -> Vec2 {
            Vec2::new(200.0, 80.0)
        }
        fn layout(&mut self, origin: Vec2, size: Vec2) {
            self.bounds = Rect::from_min_max(origin, origin + size);
            self.dirty = WidgetInvalidation::Paint;
        }
        fn bounds(&self) -> Rect {
            self.bounds
        }
        fn render(&self, renderer: &mut Renderer) {
            self.renders.set(self.renders.get() + 1);
            renderer.draw_text(Vec2::ZERO, &self.text, math::Color32::white(), 18.0, None);
        }
        fn is_dirty(&self) -> bool {
            self.dirty.needs_paint()
        }
        fn invalidation(&self) -> WidgetInvalidation {
            self.dirty
        }
        fn mark_clean(&mut self) {
            self.dirty = WidgetInvalidation::Clean;
        }
        fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
            if ctx.phase() == UiEventPhase::Target
                && matches!(&event.kind,UiEventKind::Pointer(pointer) if pointer.kind==PointerEventKind::Down)
            {
                self.downs.set(self.downs.get() + 1);
                if self.mutate_on_down {
                    self.text = "B".into();
                    self.dirty = WidgetInvalidation::Paint;
                    ctx.request_paint();
                }
            }
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
    }
    fn down() -> UiInputTransaction {
        UiInputTransaction {
            input: UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(20.0, 20.0),
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..Default::default()
            },
            focus: None,
            semantic: None,
            accessibility: None,
        }
    }
    fn gate_probe(
        mutate_on_down: bool,
    ) -> (
        UiScene,
        Rc<std::cell::Cell<usize>>,
        Rc<std::cell::Cell<usize>>,
    ) {
        let renders = Rc::new(std::cell::Cell::new(0));
        let downs = Rc::new(std::cell::Cell::new(0));
        let probe = GatePaintProbe {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            text: "A".into(),
            dirty: WidgetInvalidation::Layout,
            renders: renders.clone(),
            downs: downs.clone(),
            mutate_on_down,
        };
        let mut atlas = FontAtlas::with_manager(crate::FontManager::new());
        atlas.layout_text("A", 18.0, Vec2::ZERO, None);
        let mut limits = atlas.limits();
        limits.max_glyphs = 1;
        atlas.set_limits(limits).unwrap();
        (UiScene::with_font(probe, atlas), renders, downs)
    }
    #[test]
    fn pixel_failure_is_found_before_a_text_input_can_consume_the_transaction() {
        let mut atlas = FontAtlas::with_manager(crate::FontManager::new());
        atlas.layout_text("A", 18.0, Vec2::ZERO, None);
        let mut limits = atlas.limits();
        limits.max_glyphs = 1;
        atlas.set_limits(limits).unwrap();
        let mut editor = crate::TextInput::new();
        editor.set_text("Unprepared glyphs");
        let id = editor.id();
        let mut scene = UiScene::with_font(editor, atlas);
        let frame = scene.update_transactions(
            Vec2::new(200.0, 80.0),
            vec![UiInputTransaction {
                input: UiInput {
                    text_edit: Some(crate::TextEditState {
                        insert: Some("X".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                focus: Some(UiFocusRequest::Widget(id)),
                semantic: None,
                accessibility: None,
            }],
            0.0,
        );
        assert_eq!(
            scene
                .root()
                .as_any()
                .downcast_ref::<crate::TextInput>()
                .unwrap()
                .text(),
            "Unprepared glyphs"
        );
        assert!(frame.actions.is_empty());
        assert!(frame.ui_events.is_empty());
        assert!(scene.pointer_capture.is_none());
        assert_eq!(
            scene.font_atlas().borrow().last_error(),
            Some(crate::FontLoadError::AtlasCapacity)
        );
    }
    #[test]
    fn paint_only_change_must_prepare_before_the_next_transaction_in_the_same_batch() {
        let (mut scene, renders, downs) = gate_probe(true);
        scene.render(Vec2::new(200.0, 80.0));
        assert_eq!(renders.get(), 1);
        let frame = scene.update_transactions(Vec2::new(200.0, 80.0), vec![down(), down()], 0.0);
        assert_eq!(
            downs.get(),
            1,
            "the second event must not reach an unprepared candidate"
        );
        assert_eq!(
            scene
                .root()
                .as_any()
                .downcast_ref::<GatePaintProbe>()
                .unwrap()
                .text,
            "B"
        );
        assert!(frame.actions.is_empty());
        assert!(frame.mesh.glyphs.is_empty());
        assert_eq!(
            scene.font_atlas().borrow().last_error(),
            Some(crate::FontLoadError::AtlasCapacity)
        );
    }
    #[test]
    fn clean_content_batches_reuse_prepared_pixels_and_dpr_changes_prepare_once() {
        let (mut scene, renders, downs) = gate_probe(false);
        let first =
            scene.update_transactions(Vec2::new(200.0, 80.0), vec![down(), down(), down()], 0.0);
        assert_eq!(renders.get(), 1);
        assert_eq!(downs.get(), 3);
        assert!(first.mesh_changed);
        assert!(first.timings.mesh_rebuilt);
        assert!(!first.timings.base_mesh_reused);
        let rasterizations = scene.font_atlas().borrow().glyph_rasterizations();
        for _ in 0..3 {
            scene.update_transactions(Vec2::new(200.0, 80.0), vec![down(), down()], 0.0);
        }
        assert_eq!(renders.get(), 1);
        assert_eq!(
            scene.font_atlas().borrow().glyph_rasterizations(),
            rasterizations
        );
        scene.set_scale_factor(2.0);
        let scaled = scene.update_transactions(Vec2::new(200.0, 80.0), vec![down(), down()], 0.0);
        assert_eq!(renders.get(), 2);
        assert!(scaled.mesh_changed);
        assert_eq!(
            scene.font_atlas().borrow().glyph_rasterizations(),
            rasterizations + 1
        );
    }
    #[test]
    fn failed_measurement_rejects_pointer_and_ax_input_and_preserves_actual_focus_fact() {
        let mut atlas = FontAtlas::with_manager(crate::FontManager::new());
        atlas.layout_text("A", 18.0, Vec2::ZERO, None);
        let mut limits = atlas.limits();
        limits.max_glyphs = 1;
        atlas.set_limits(limits).unwrap();
        let atlas = Rc::new(RefCell::new(atlas));
        let button = crate::Button::new("Unprepared glyphs");
        let target = button.id();
        let mut scene =
            UiScene::with_shared_resources(button, atlas.clone(), UiTextureAtlas::default_shared());
        let generation = scene.focus_generation();
        let frame = scene.update_transactions(
            Vec2::new(200., 80.),
            vec![UiInputTransaction {
                input: UiInput {
                    window_focused: Some(true),
                    pointer: Some(PointerState {
                        position: Vec2::new(20., 20.),
                        pressed: true,
                        released: false,
                    }),
                    pointer_pressed: true,
                    ..Default::default()
                },
                focus: None,
                semantic: None,
                accessibility: Some(crate::semantics::QueuedSemanticsAction::plain(
                    crate::SemanticsActionRequest {
                        target,
                        action: crate::SemanticsAction::Activate,
                    },
                )),
            }],
            0.,
        );
        assert_eq!(
            atlas.borrow().last_error(),
            Some(crate::FontLoadError::AtlasCapacity)
        );
        assert!(frame.actions.is_empty());
        assert!(frame.ui_events.is_empty());
        assert!(frame.mesh.vertices.is_empty());
        assert!(frame.mesh.glyphs.is_empty());
        assert!(scene.is_window_focused());
        assert!(scene.focus_generation() > generation);
        assert!(scene.pointer_capture.is_none());
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod font_source_mesh_recovery_repro {
    use super::*;
    use std::cell::Cell;

    struct PaintCounter {
        id: WidgetId,
        editor: crate::TextInput,
        paints: Rc<Cell<usize>>,
        at_down: Rc<Cell<usize>>,
        portal: bool,
    }
    impl Widget for PaintCounter {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn preferred_size(&self) -> Vec2 {
            self.editor.preferred_size()
        }
        fn layout(&mut self, origin: Vec2, size: Vec2) {
            self.editor.layout(origin, size);
        }
        fn bounds(&self) -> Rect {
            self.editor.bounds()
        }
        fn render(&self, renderer: &mut Renderer) {
            // Export capture is not a new normal Scene candidate. A Retainer's
            // ordinary begin_capture is not recording_widgets and still counts.
            if !renderer.is_recording_widgets() {
                self.paints.set(self.paints.get() + 1);
            }
            renderer.render_widget(&self.editor);
        }
        fn is_dirty(&self) -> bool {
            self.editor.is_dirty()
        }
        fn invalidation(&self) -> WidgetInvalidation {
            self.editor.invalidation()
        }
        fn mark_clean(&mut self) {
            self.editor.mark_clean();
        }
        fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
            visitor(&self.editor);
        }
        fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
            visitor(&mut self.editor);
        }
        fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
            if ctx.phase() == UiEventPhase::Capture
                && matches!(&event.kind, UiEventKind::Pointer(pointer) if pointer.kind==PointerEventKind::Down)
            {
                self.at_down.set(self.paints.get());
            }
        }
        fn overlay_descriptor(&self) -> Option<crate::OverlayDescriptor> {
            self.portal.then(|| {
                let mut descriptor =
                    crate::OverlayDescriptor::popup(crate::OverlayKind::CustomPopup, self.bounds());
                descriptor.portal = true;
                descriptor
            })
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
    }
    fn run(mode: &str, ax: bool, export: bool) {
        let fixture = crate::font::FontSourceRecoveryFixture::new("scene-source-mesh-recovery");
        let mut editor = crate::TextInput::new();
        editor.set_text("iiiiWW");
        let editor_id = editor.id();
        let paints = Rc::new(Cell::new(0));
        let at_down = Rc::new(Cell::new(0));
        let counter = PaintCounter {
            id: WidgetId::new_v4(),
            editor,
            paints: paints.clone(),
            at_down: at_down.clone(),
            portal: mode == "portal",
        };
        let root: WidgetRef = if mode == "retainer" {
            Box::new(crate::RetainerPanel::new(Box::new(counter)))
        } else {
            Box::new(counter)
        };
        let atlas = FontAtlas::with_manager(fixture.manager.clone());
        let mut scene = UiScene::from_boxed_with_font(root, atlas);
        fixture.hide();
        let fallback_mesh = scene.render(Vec2::new(260.0, 80.0));
        assert!(!fallback_mesh.glyphs.is_empty());
        assert_eq!(paints.get(), 1);
        let (size, padding, bounds) = scene
            .with_widget(editor_id, |widget| {
                let editor = widget.as_any().downcast_ref::<crate::TextInput>().unwrap();
                (
                    editor.style().font_size,
                    editor.style().padding,
                    editor.bounds(),
                )
            })
            .unwrap();
        let service = scene.font_atlas().borrow_mut().measurement_service();
        let stamp = service.measurement_stamp();
        // Independent pixel owner gives metric references without touching Scene's atlas,
        // invalidation flags, cached candidate or input geometry.
        let mut reference = FontAtlas::with_manager(fixture.manager.clone());
        let fallback = reference
            .try_measure_text_with_request_and_options(
                "iiiiWW",
                size,
                crate::TextLayoutOptions::default(),
                &crate::FontRequest::default(),
            )
            .unwrap();
        assert!(!fallback.is_reusable());
        fixture.restore();
        assert_eq!(
            fixture
                .manager
                .resolve_fallback(&crate::FontRequest::default(), 'i')
                .font,
            Some(fixture.primary)
        );
        assert_eq!(service.measurement_stamp(), stamp);
        let primary = reference
            .try_measure_text_with_request_and_options(
                "iiiiWW",
                size,
                crate::TextLayoutOptions::default(),
                &crate::FontRequest::default(),
            )
            .unwrap();
        assert!(primary.is_reusable());
        let x = (0..1800)
            .map(|n| n as f32 / 10.0)
            .find(|x| {
                primary.geometry.hit_test(Vec2::new(*x, 1.0))
                    != fallback.geometry.hit_test(Vec2::new(*x, 1.0))
            })
            .unwrap();
        let primary_byte = primary.geometry.hit_test(Vec2::new(x, 1.0));
        let fallback_byte = fallback.geometry.hit_test(Vec2::new(x, 1.0));
        if export {
            let snapshot = scene.mesh_snapshot(Vec2::new(260.0, 80.0));
            assert!(!snapshot.combined_mesh.glyphs.is_empty());
            assert!(
                Arc::ptr_eq(&scene.cached_mesh, &fallback_mesh),
                "export must not silently replace the normal CPU candidate"
            );
            assert_eq!(paints.get(), 1, "export is not a normal candidate repaint");
        }
        let frame = if ax {
            scene.update_with_semantics_action(
                Vec2::new(260.0, 80.0),
                UiInput::default(),
                crate::SemanticsActionRequest {
                    target: editor_id,
                    action: crate::SemanticsAction::SetTextSelection {
                        anchor: primary_byte,
                        focus: primary_byte,
                    },
                },
            )
        } else {
            scene.update_transactions(
                Vec2::new(260.0, 80.0),
                vec![UiInputTransaction {
                    input: UiInput {
                        pointer: Some(PointerState {
                            position: Vec2::new(
                                bounds.min.x + padding.x + x,
                                (bounds.min.y + bounds.max.y) * 0.5,
                            ),
                            pressed: true,
                            released: false,
                        }),
                        pointer_pressed: true,
                        ..Default::default()
                    },
                    focus: None,
                    semantic: None,
                    accessibility: None,
                }],
                0.0,
            )
        };
        let cursor = scene
            .with_widget(editor_id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<crate::TextInput>()
                    .unwrap()
                    .cursor()
            })
            .unwrap();
        eprintln!(
            "{}",
            serde_json::json!({"mode":mode,"ax":ax,"export":export,"primary_source_uuid":fixture.primary_source.to_string(),
            "same_stamp":service.measurement_stamp()==stamp,"paints_before_input":at_down.get(),"paints_after_frame":paints.get(),
            "primary_hit":primary_byte,"fallback_hit":fallback_byte,"actual_cursor":cursor,
            "old_cpu_quads":fallback_mesh.glyphs.iter().map(|g|[g.min.x,g.max.x]).collect::<Vec<_>>(),
            "new_cpu_quads":frame.mesh.glyphs.iter().map(|g|[g.min.x,g.max.x]).collect::<Vec<_>>(),
            "ime_position":frame.ime_position.map(|p|[p.x,p.y])})
        );
        if ax {
            assert_eq!(cursor, primary_byte);
            return;
        }
        assert!(at_down.get() > 0, "pointer must reach the editor path");
        // Either reprepare the candidate before input, or keep using the actual last
        // candidate's fallback hit geometry. Switching geometry alone is never valid.
        let expected = if at_down.get() == 1 {
            fallback_byte
        } else {
            primary_byte
        };
        assert_eq!(
            cursor, expected,
            "hit geometry changed source before its CPU candidate was repainted"
        );
    }
    #[test]
    fn plain_scene_source_restore_keeps_hit_geometry_with_the_current_cpu_mesh() {
        run("plain", false, false);
    }
    #[test]
    fn retainer_source_restore_keeps_hit_geometry_with_the_current_cpu_mesh() {
        run("retainer", false, false);
    }
    #[test]
    fn portal_source_restore_keeps_hit_geometry_with_the_current_cpu_mesh() {
        run("portal", false, false);
    }
    #[test]
    fn ax_selection_source_restore_control() {
        run("plain", true, false);
    }
    #[test]
    fn plain_export_source_restore_preserves_normal_mesh_hit_geometry() {
        run("plain", false, true);
    }
    #[test]
    fn retainer_export_source_restore_preserves_normal_mesh_hit_geometry() {
        run("retainer", false, true);
    }
    #[test]
    fn portal_export_source_restore_preserves_normal_mesh_hit_geometry() {
        run("portal", false, true);
    }
}
