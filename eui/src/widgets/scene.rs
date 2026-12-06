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

use cell_graphics::paint_image::ExternalImageId;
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

/// 复用已组合最终网格所需的资格元数据。
/// 仅记录浮层、焦点与资源状态，不构成第二份 Widget 或渲染权威。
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

/// 保留 UI 树的运行拥有者，统一管理布局、焦点、指针捕获、浮层和资源准备。
///
/// 控件树是 UI 状态权威；路径索引与网格只是派生缓存。每次有序输入事务后落定交互几何，
/// 再生成共享帧输出；窗口事件循环、GPU 呈现及项目作者 Command 均由宿主拥有。
pub struct UiScene {
    root: WidgetRef,
    widget_index: WidgetTreeIndex,
    widget_index_dirty: bool,
    font: SharedFontAtlas,
    images: SharedImageAtlas,
    icons: Option<crate::SharedIconResources>,
    prepared_icons: crate::icon_resources::PreparedIconFrame,
    prepared_icons_viewport: Option<Vec2>,
    prepared_icons_once: bool,
    cached_icon_stamp: crate::IconPaintStamp,
    paint_resource_revision: u64,
    icon_pending: bool,
    icon_dpr: f32,
    observed_image_limits_revision: u64,
    focus: FocusManager,
    overlays: OverlayManager,
    cached_mesh: SharedUiMesh,
    cached_base_checkpoint: Option<UiMeshCheckpoint>,
    surfaces: crate::surface::UiSurfaces,
    surface_composition_dirty: bool,
    local_paint_deferred: bool,
    cached_portal_owners: HashSet<WidgetId>,
    surface_hit_revision: u64,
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
    /// 语义取消请求，通常由 Escape 产生。
    pub cancel: bool,
    pub text_edit: Option<TextEditState>,
    /// 逻辑像素滚动量；正值使内容向右/向下移动。
    pub scroll_delta: Vec2,
    /// 推进视觉交互过渡使用的归一化帧时间。
    pub delta_seconds: f32,
    /// 附在语义按键事件上的修饰键快照。
    pub modifiers: UiModifiers,
    /// 本帧平台窗口激活状态的瞬时变化。
    pub window_focused: Option<bool>,
}

/// 保序输入流中的一次事务；旧快照入口也使用同一路由器。
pub(crate) struct UiInputTransaction {
    pub input: UiInput,
    pub pointer_move: bool,
    pub focus: Option<UiFocusRequest>,
    pub semantic: Option<Vec<UiEventKind>>,
    pub accessibility: Option<crate::semantics::QueuedSemanticsAction>,
}

/// 下一次输入事务要执行的焦点意图，不直接持有控件借用。
pub(crate) enum UiFocusRequest {
    Next,
    Previous,
    Widget(WidgetId),
}

/// 一次场景更新交付的网格、动作、平台请求和诊断结果。
///
/// 网格可与 Scene 缓存共享；动作供应用消费，剪贴板请求要求宿主执行一次。
/// 帧本身不拥有控件树，也不证明 GPU 呈现或作者 Command 已接受。
#[derive(Clone, Debug, Default)]
pub struct UiFrame {
    pub mesh: SharedUiMesh,
    /// `mesh` 是否已重建，而非直接共享场景缓存。
    pub mesh_changed: bool,
    /// 至少一个控件仍需后续帧完成过渡时为 true。
    pub animations_active: bool,
    /// 统一滚轮路由已停止传播或实际滚动了控件。
    pub wheel_consumed: bool,
    /// 本次更新中保留式 UI 主要阶段的 CPU 耗时。
    pub timings: UiFrameTimings,
    /// 由应用命令消费、与具体控件类型无关的输出。
    pub actions: Vec<UiAction>,
    /// 一个标准输入批次最多容纳一个带保护条件的操作。
    semantics_dispatch: Option<crate::SemanticsDispatchTicket>,
    bounded_semantics_edges: Option<Vec<(WidgetId, WidgetId, usize)>>,
    /// 指针命中的最高浮层路径。路径之外的控件不会收到本帧指针，避免事件穿透。
    blocking_overlay_path: Vec<WidgetId>,
    pub ui_events: Vec<UiEventRecord>,
    pub cursor_icon: Option<CursorIcon>,
    pub ime_position: Option<Vec2>,
    /// 聚焦编辑控件为平台剪贴板生成的文本。
    pub clipboard_text: Option<String>,
    /// 宿主必须恰好执行一次的请求；clipboard_text 仅为旧接口投影。
    pub clipboard_requests: Vec<crate::ClipboardRequest>,
    pub clipboard_reports: Vec<crate::ClipboardReport>,
    clipboard_intents: Vec<crate::ClipboardIntent>,
    motion_delta_seconds: f32,
    motion_theme: MotionTheme,
    focused_widget: Option<WidgetId>,
    focus_visible: bool,
    post_interaction_layout: bool,
    layout_request_owners: HashSet<WidgetId>,
    captured_move_layout_surface: Option<(WidgetId, Rect)>,
    event_focus_request: Option<WidgetId>,
    pointer_capture_request: Option<PointerCaptureRequest>,
    // Only this primary gesture owner may release capture from a hover notification.
    boundary_release_owner: Option<WidgetId>,
    event_paint_requested: bool,
    event_paint_owners: HashSet<WidgetId>,
    semantic_activation_target: Option<WidgetId>,
    overlay_keyboard_target: Option<WidgetId>,
    window_focused: Option<bool>,
}

impl UiFrame {
    /// 仅在实际移除该受保护输入项的更新中为 true，也包括拒绝或取消的项。
    /// 这不表示作者修改已被接受。
    pub fn contains_semantics_dispatch(&self, ticket: &crate::SemanticsDispatchTicket) -> bool {
        self.semantics_dispatch
            .as_ref()
            .is_some_and(|actual| actual.same(ticket))
    }
}

/// 保留场景、应用与 GPU 宿主共享的不可变网格。
///
/// 干净帧只增加句柄引用，不复制全部 CPU 顶点、索引、字形及诊断区间。
pub type SharedUiMesh = Arc<UiMesh>;

/// 单次 Scene 更新的 CPU 阶段耗时和工作计数，不代表 GPU 提交或实际呈现时间。
#[derive(Clone, Copy, Debug, Default)]
pub struct UiFrameTimings {
    pub layout: Duration,
    pub interaction: Duration,
    pub mesh: Duration,
    pub tree_nodes_visited: u64,
    pub widgets_advanced: u64,
    pub layout_passes: u32,
    pub mesh_rebuilt: bool,
    /// 静态场景网格在本帧保持不变时为 true。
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

    /// 以动态构建的根控件创建场景。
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

    /// 以动态构建的根控件和独立字体图集创建场景。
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

    /// 以动态构建的根控件和共享字体图集创建场景。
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

    /// 以动态构建的根控件和共享资源图集创建场景。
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
            prepared_icons_viewport: None,
            prepared_icons_once: false,
            cached_icon_stamp: Default::default(),
            paint_resource_revision: 0,
            icon_pending: false,
            icon_dpr,
            observed_image_limits_revision: 0,
            focus: FocusManager::default(),
            overlays: OverlayManager::default(),
            cached_mesh: Arc::new(UiMesh::default()),
            cached_base_checkpoint: None,
            surfaces: Default::default(),
            surface_composition_dirty: false,
            local_paint_deferred: false,
            cached_portal_owners: HashSet::new(),
            surface_hit_revision: 1,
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

    /// 选择把视口精确分配给支持 Slot 的根节点。
    /// 现有场景默认保留根节点的旧固有尺寸排列方式。
    pub fn set_root_slot_layout(&mut self, enabled: bool) {
        if self.root_slot_layout != enabled {
            self.root_slot_layout = enabled;
            self.last_size = None;
            self.dirty = true;
        }
    }

    /// 只读借用当前保留根，不转移控件所有权。
    pub fn root(&self) -> &dyn Widget {
        self.root.as_ref()
    }

    /// 可变借用根，并先使路径索引和场景绘制失效；结构或交互修改需在后续更新重新落定。
    pub fn root_mut(&mut self) -> &mut dyn Widget {
        self.surfaces.block_all_reuse();
        self.surface_composition_dirty |=
            self.surfaces.has_boundaries() || self.surfaces.tracks_embedded_paint();
        self.root_mut_for_input()
    }

    fn root_mut_for_input(&mut self) -> &mut dyn Widget {
        self.notify_widget_state_change();
        self.root.as_mut()
    }

    /// Observe state changed through a retained widget's shared projection.
    /// The widget reports its own paint or layout invalidation and keeps its
    /// identity and child structure. Refresh the routing index at the next update.
    pub fn notify_widget_state_change(&mut self) {
        self.widget_index_dirty = true;
        self.dirty = true;
    }

    fn rebuild_widget_index(&mut self) {
        self.widget_index = WidgetTreeIndex::build(self.root.as_ref());
        let removed = self
            .surfaces
            .retain_mounted(|owner| self.widget_index.all_path(owner).is_some());
        self.mark_surface_composition_dirty(removed);
        self.widget_index_dirty = false;
    }

    /// Opt a mounted widget's normal paint subtree into the scene's surface cache.
    pub fn set_surface_policy(&mut self, owner: WidgetId, policy: crate::UiSurfacePolicy) -> bool {
        let changed = self.surfaces.set_policy(owner, policy);
        self.mark_surface_composition_dirty(changed);
        changed
    }

    /// Request a GPU output independently of the normal window composition.
    /// For the scene root this exports the full viewport, including its portals.
    pub fn set_surface_export(&mut self, owner: WidgetId, enabled: bool) -> bool {
        let changed = self.surfaces.set_export(owner, enabled);
        self.mark_surface_composition_dirty(changed);
        changed
    }

    /// Return the latest paint identity for an explicitly requested output.
    pub fn surface_output(&self, owner: WidgetId) -> Option<crate::UiSurfaceOutput> {
        self.surface_plans()
            .iter()
            .find(|plan| plan.owner == owner && plan.exported)
            .map(|plan| crate::UiSurfaceOutput {
                hit_revision: self.surface_hit_revision,
                ..plan.output()
            })
    }

    pub(crate) fn paint_surfaces(&self) -> &crate::surface::UiSurfaces {
        &self.surfaces
    }

    pub(crate) fn paint_identity(&self) -> &SharedUiMesh {
        &self.cached_mesh
    }

    pub(crate) fn embedded_geometry_current(&self) -> Option<bool> {
        (self.local_paint_deferred && self.surfaces.paint_delegated()).then(|| {
            !self.dirty && !self.widget_index_dirty && self.widget_index.duplicates.is_empty()
        })
    }

    /// Set the scene-wide switch for all opt-in surface policies.
    pub fn set_surface_cache_enabled(&mut self, enabled: bool) -> bool {
        let changed = self.surfaces.set_enabled(enabled);
        self.mark_surface_composition_dirty(changed);
        changed
    }

    /// Override the physical pixel scale of this scene's offscreen surface plans.
    /// Layout, hit geometry and shared font/icon atlas scale keep their own settings.
    pub fn set_surface_pixel_scale(&mut self, scale: f32) -> bool {
        let changed = self.surfaces.set_pixel_scale(scale);
        self.mark_surface_composition_dirty(changed && self.surfaces.has_boundaries());
        changed
    }

    /// Delegate surface planning to the renderer embedding this scene via
    /// `Renderer::render_scene_root`. The local scene still lays out and paints
    /// its original widget tree with its original input and overlay behavior.
    pub fn set_surface_paint_delegated(&mut self, delegated: bool) -> bool {
        let changed = self.surfaces.set_paint_delegated(delegated);
        self.mark_surface_composition_dirty(changed);
        changed
    }

    /// The plans from the last composition, with dependencies before consumers.
    pub fn surface_plans(&self) -> &[crate::UiSurfacePlan] {
        self.surfaces.plans()
    }

    /// Diagnoses visible boundaries whose paint stayed in the main mesh.
    pub fn surface_fallbacks(&self) -> &[crate::UiSurfaceFallback] {
        self.surfaces.fallbacks()
    }

    /// Acknowledge or withdraw the matching generation's host texture residency.
    /// Returns whether the next scene update needs to change the main mesh.
    pub fn set_surface_ready(
        &mut self,
        image: ExternalImageId,
        generation: u64,
        ready: bool,
    ) -> bool {
        let changed = self.surfaces.set_ready(image, generation, ready);
        self.mark_surface_composition_dirty(changed);
        changed
    }

    /// Withdraw all device residency when the scene's rendering host changes.
    pub fn invalidate_surface_residency(&mut self) -> bool {
        let changed = self.surfaces.invalidate_residency();
        self.mark_surface_composition_dirty(changed);
        changed
    }

    fn mark_surface_composition_dirty(&mut self, changed: bool) {
        self.dirty |= changed;
        self.surface_composition_dirty |= changed;
    }

    fn block_surface_reuse_for(&mut self, changed: WidgetId) {
        if !self.surfaces.has_boundaries() && !self.surfaces.tracks_embedded_paint() {
            return;
        }
        let Some(path) = self.widget_index.all_path(changed) else {
            self.surfaces.block_all_reuse();
            return;
        };
        let affected = self
            .surfaces
            .owners()
            .filter(|owner| {
                self.widget_index
                    .all_path(*owner)
                    .is_none_or(|target| target.starts_with(path) || path.starts_with(target))
            })
            .collect::<Vec<_>>();
        self.surfaces.block_reuse(affected);
    }

    /// 重复 ID 会使路由路径含糊，场景服务会拒绝它们。
    pub fn duplicate_widget_ids(&self) -> impl Iterator<Item = WidgetId> + '_ {
        self.widget_index.duplicates.iter().copied()
    }

    /// 为下一次场景更新排队一次正向键盘焦点移动。
    pub fn request_focus_next(&mut self) {
        self.focus.request_next();
        self.dirty = true;
    }

    /// 为下一次场景更新排队一次反向键盘焦点移动。
    pub fn request_focus_previous(&mut self) {
        self.focus.request_previous();
        self.dirty = true;
    }

    /// 请求在下一次场景更新聚焦指定稳定身份的控件。
    /// 无效或不可聚焦目标会被忽略。
    pub fn request_focus(&mut self, widget: WidgetId) {
        self.focus.request(widget);
        self.dirty = true;
    }

    /// 保留树的实际焦点顺序，按可见性、启用状态、tab index 和当前模态作用域过滤；
    /// 不查询作者层级。
    pub fn navigation_focus_order(&self) -> Vec<WidgetId> {
        self.widget_index.focus_order(self.focus.active_roots())
    }
    /// 读取当前导航使用的模态焦点作用域。
    pub fn navigation_modal_scope(&self) -> Option<WidgetId> {
        self.focus.active_scope()
    }
    /// 为组合宿主排队一次键盘来源的焦点转移。
    /// 普通焦点/失焦事件在下一次统一输入事务中执行。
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
    /// 读取逻辑聚焦控件身份，窗口失活时该身份仍可保留。
    pub fn focused_widget(&self) -> Option<WidgetId> {
        self.focus.current()
    }

    /// 只读租约代次，涵盖焦点移开再返回和窗口失活。
    pub fn focus_generation(&self) -> u64 {
        self.focus.generation()
    }

    /// 读取当前是否应显示键盘来源的焦点外观。
    pub fn is_focus_visible(&self) -> bool {
        self.window_focused && self.focus.is_visible()
    }

    /// 平台窗口当前是否处于激活状态。
    pub fn is_window_focused(&self) -> bool {
        self.window_focused
    }

    /// 控件是否正在过渡，或目标已被外部修改、仍需下一次场景更新观察。
    pub fn needs_frame(&self) -> bool {
        self.surface_composition_dirty
            || !self.clipboard_completions.is_empty()
            || self.images.borrow().limits_revision() != self.observed_image_limits_revision
            || self.icon_pending
            || self
                .icons
                .as_ref()
                .is_some_and(|i| i.borrow().stamp(self.icon_dpr) != self.prepared_icons.stamp)
            || self.animations_active
            || summarize_tree(self.root()).needs_frame
    }

    /// 返回上一帧从后向前排列的权威浮层栈。
    pub fn overlay_manager(&self) -> &OverlayManager {
        &self.overlays
    }

    /// 为场景背后的宿主表面进行只读仲裁，使用上次排列的路由几何、浮层、裁剪和实际捕获。
    /// 只绘制的标签/面板不占用透明宿主背景。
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

    /// 针对上次排列的场景进行只读目标仲裁，复用保留路由器的浮层、裁剪、平移与不可交互节点处理顺序；
    /// 既不聚焦控件，也不开始输入事务。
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

    /// Restrict a logical hit to an exported subtree using normal Scene
    /// stacking, Portal and focus order. A root display owns its whole viewport.
    pub fn hit_within(&self, owner: WidgetId, position: Vec2) -> bool {
        if !position.x.is_finite() || !position.y.is_finite() {
            return false;
        }
        if owner == self.root.id() {
            return true;
        }
        let Some(owner_path) = self.widget_index.active_path(owner) else {
            return false;
        };
        self.hit_test_widget(position)
            .and_then(|target| self.widget_index.active_path(target))
            .is_some_and(|target_path| target_path.starts_with(owner_path))
    }

    /// 滚轮仲裁还包含实际命中路径上已排列的滚动容器，
    /// 包括内容为标签、无法聚焦的容器。
    pub fn blocks_host_wheel_at(&self, position: Vec2) -> bool {
        self.blocks_host_pointer_at(position)
            || routing::blocks_host_wheel_at(self.root(), position)
    }

    /// 构造当前平台无关的辅助功能树。
    ///
    /// 隐藏和折叠控件不进入快照；可见性、启用与焦点状态与命中测试和键盘路由一致。
    pub fn semantics_tree(&self) -> Option<SemanticsNode> {
        self.build_semantics_tree()
    }

    /// 使已获显示资格的交互失效，不修改作者状态或操作系统焦点。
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
                self.root_mut_for_input(),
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

    /// 显示输入暂停期间，观察真实宿主焦点事实。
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

    /// 克隆共享字体图集句柄，供宿主同步纹理；不复制像素。
    pub fn font_atlas(&self) -> SharedFontAtlas {
        self.font.clone()
    }

    /// 修改场景字体服务，清除依赖它的字形缓存并使布局/绘制失效，
    /// 让新注册应用字体在下一帧生效。
    pub fn configure_fonts<R>(
        &mut self,
        configure: impl FnOnce(&mut crate::FontManager) -> R,
    ) -> R {
        let result = {
            let mut atlas = self.font.borrow_mut();
            configure(atlas.font_manager_mut())
        };
        self.surfaces.block_all_reuse();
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
        // 非整数 DPI 变化可能影响依赖字体的固有几何。
        self.last_size = None;
        true
    }

    /// 读取图标准备和字体使用的设备像素倍率。
    pub fn scale_factor(&self) -> f32 {
        self.icon_dpr
    }
    /// 安装共享图标资源上下文，标记场景脏并退役基础网格检查点，下次绘制前重新准备图标。
    pub fn set_icon_resources(&mut self, icons: crate::SharedIconResources) {
        self.icons = Some(icons);
        self.prepared_icons_once = false;
        self.paint_resource_revision = self.paint_resource_revision.wrapping_add(1);
        self.dirty = true;
        self.cached_base_checkpoint = None;
    }
    /// 克隆当前可选图标资源上下文句柄。
    pub fn icon_resources(&self) -> Option<crate::SharedIconResources> {
        self.icons.clone()
    }

    /// 返回共享的图片图集。
    pub fn image_atlas(&self) -> SharedImageAtlas {
        self.images.clone()
    }

    /// 读取当前交互动画参数。
    pub fn motion_theme(&self) -> MotionTheme {
        self.theme.motion
    }

    /// 替换动画参数并标记场景脏，使下次更新按新参数观察过渡。
    pub fn set_motion_theme(&mut self, motion_theme: MotionTheme) {
        self.theme.motion = motion_theme;
        self.dirty = true;
    }

    /// 读取场景当前完整主题。
    pub fn theme(&self) -> Theme {
        self.theme
    }

    /// 先校验主题，再沿保留树应用并标记场景脏；失败时保留原主题和控件状态。
    pub fn set_theme(&mut self, theme: Theme) -> Result<(), ThemeValidationError> {
        theme.validate()?;
        self.surfaces.block_all_reuse();
        self.surface_composition_dirty |= self.surfaces.has_boundaries();
        self.theme = theme;
        apply_theme_to_tree(self.root.as_mut(), &theme);
        self.dirty = true;
        Ok(())
    }

    /// 读取一个控件，不允许引用逃出保留树。
    ///
    /// 回调作用域把结构修改保持在 `UiScene` 控制内，
    /// 避免旧 `widget` API 的裸指针遍历。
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

    /// 通过回调作用域内的借用修改单个控件。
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
        self.block_surface_reuse_for(id);
        if self.surfaces.has_boundaries() || self.surfaces.tracks_embedded_paint() {
            self.surface_composition_dirty = true;
        }
        self.widget_index_dirty = true;
        self.dirty = true;
        if let Some(path) = path {
            return visit_widget_mut_on_path(self.root.as_mut(), &path, visitor);
        }
        visit_widget_mut(self.root.as_mut(), id, visitor)
    }

    /// 修改控件状态而不使稳定控件路径索引失效。
    ///
    /// 访问者不得修改 Widget ID 或子节点结构；控件仍须通过 [`Widget::invalidation`]
    /// 报告合适的 Paint/Layout 失效。用于诊断浮层等高频值更新，避免无关的全树索引重建。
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

    // 单元测试正在迁移到回调作用域访问；
    // 仅供测试的引用辅助函数不进入生产 API 和二进制。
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
        self.update_with_paint_mode(size, input, false)
    }

    /// Update layout and platform state for a scene painted by its embedding renderer.
    /// With delegated surface paint, the returned mesh is empty. `mesh_changed`
    /// reports whether the embedding renderer needs to observe a visual update.
    /// A later ordinary update or render rebuilds the standalone mesh on demand.
    pub fn update_for_embedded_paint(&mut self, size: Vec2, input: UiInput) -> UiFrame {
        self.update_with_paint_mode(size, input, self.surfaces.paint_delegated())
    }

    fn update_with_paint_mode(&mut self, size: Vec2, input: UiInput, defer_paint: bool) -> UiFrame {
        let delta_seconds = input.delta_seconds;
        let mut frame = self.update_transactions_with_paint_mode(
            size,
            vec![UiInputTransaction {
                pointer_move: false,
                accessibility: None,
                input,
                focus: None,
                semantic: None,
            }],
            delta_seconds,
            defer_paint,
            None,
        );
        if defer_paint {
            frame.mesh = SharedUiMesh::default();
        }
        frame
    }

    /// 向嵌入场景传递一个已归一化的语义事件。
    /// 指针和窗口状态仍经普通输入事务处理。
    pub fn update_with_event(&mut self, size: Vec2, input: UiInput, event: UiEventKind) -> UiFrame {
        let delta_seconds = input.delta_seconds;
        self.update_transactions(
            size,
            vec![UiInputTransaction {
                pointer_move: false,
                accessibility: None,
                input,
                focus: None,
                semantic: Some(vec![event]),
            }],
            delta_seconds,
        )
    }

    /// 通过与 UiRuntime 相同的焦点、滚动和保序输入事务路径分发辅助技术动作。
    /// 嵌入场景仍拥有自身控件。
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
                pointer_move: false,
                input,
                focus: None,
                semantic: None,
                accessibility: Some(crate::semantics::QueuedSemanticsAction::plain(request)),
            }],
            delta_seconds,
        )
    }

    /// 按顺序消费同批输入事务，每次交互后落定路由几何，最后推进一次动画并生成帧。
    /// 字体候选无法准备时拒绝余下交互，避免用失败文本几何处理输入。
    pub(crate) fn update_transactions(
        &mut self,
        size: Vec2,
        inputs: Vec<UiInputTransaction>,
        delta_seconds: f32,
    ) -> UiFrame {
        self.update_transactions_with_paint_mode(size, inputs, delta_seconds, false, None)
    }

    pub(crate) fn update_transactions_with_paint_mode(
        &mut self,
        size: Vec2,
        inputs: Vec<UiInputTransaction>,
        delta_seconds: f32,
        defer_paint: bool,
        before_pointer_press: Option<&mut dyn FnMut(&mut UiScene)>,
    ) -> UiFrame {
        let font = self.font.clone();
        super::widget::with_font_measurement_context(&font, || {
            self.update_transactions_inner(
                size,
                inputs,
                delta_seconds,
                defer_paint,
                before_pointer_press,
            )
        })
    }
    fn update_transactions_inner(
        &mut self,
        size: Vec2,
        inputs: Vec<UiInputTransaction>,
        delta_seconds: f32,
        defer_paint: bool,
        mut before_pointer_press: Option<&mut dyn FnMut(&mut UiScene)>,
    ) -> UiFrame {
        if self.font.borrow().last_error().is_some() {
            return self.reject_unpresentable_transactions(&inputs);
        }
        self.refresh_resource_dirtiness();
        self.dirty |= !defer_paint && self.local_paint_deferred;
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
        let observe_embedded_resize =
            defer_paint && size_changed && idle_input && self.surfaces.tracks_embedded_paint();
        if size_changed {
            self.dirty = true;
            self.last_size = Some(size);
        }
        if needs_layout {
            let font = self.font.clone();
            super::widget::with_font_measurement_context(&font, || {
                if observe_embedded_resize && !initial_tree.invalidation.needs_paint() {
                    self.arrange_clean_embedded_root(size);
                } else {
                    self.arrange_root(size);
                }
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
        let mut deferred_capture_surface = None;
        for (transaction_index, transaction) in inputs.iter().enumerate() {
            // 布局可能测量了失败文本；不得对其后备空几何做命中测试，
            // 即使此前事务已重新布局也一样。
            if self.font.borrow().last_error().is_some() {
                return self.reject_unpresentable_transactions(&inputs[transaction_index..]);
            }
            let input = &transaction.input;
            if input.pointer_pressed
                && let Some(prepare) = before_pointer_press.as_mut()
            {
                prepare(self);
            }
            let content_transaction = transaction.accessibility.is_some()
                || transaction.focus.is_some()
                || transaction
                    .semantic
                    .as_ref()
                    .is_some_and(|events| !events.is_empty())
                || !input_is_idle(input, self.last_pointer_position, self.window_focused);
            // A continued resize only reaches the already captured surface.
            // The settled geometry and normal preparation gate are required
            // for every other transaction.
            if content_transaction && deferred_capture_surface.is_none() {
                self.refresh_resource_dirtiness();
                self.dirty |=
                    tree_invalidation(self.root.as_ref()).needs_paint() || pending_paint_requested;
                if self.dirty || self.cached_base_checkpoint.is_none() {
                    // 逻辑测量不准备像素。任何内容事件修改 Widget 前，
                    // 先完成现有 CPU 绘制候选；这不代表 GPU 已呈现，呈现资格仍由宿主负责。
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
            // 每个事务的新绘制请求与累计帧记录分开，
            // 防止已经准备过的拥有者在之后的每个门禁重复触发准备。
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
                    self.root_mut_for_input(),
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
                let position = input.pointer.map(|pointer| pointer.position);
                if !blocking_overlay_path.is_empty() {
                    // 复合输入控件的弹层虽在输入命中边界外，仍属于同一焦点交互；
                    // 保持该后代焦点，直到选项收到 Up。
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
                    if !preserves_pointer_activation_focus(
                        self.root(),
                        &self.widget_index,
                        &blocking_overlay_path,
                        position,
                    ) && self.focus.accepts_path(&blocking_overlay_path)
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
                    if !preserves_pointer_activation_focus(
                        self.root(),
                        &self.widget_index,
                        &hit_path,
                        position,
                    ) && self.focus.accepts_path(&hit_path)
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
                    Some(position),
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
                let hover_path = if deferred_capture_surface.is_some() {
                    // The previous transaction verified that this position
                    // still hits the same captured surface after its resize.
                    self.pointer_hover_path.clone()
                } else if frame.blocking_overlay_path.is_empty() {
                    pointer_event_path(self.root(), pointer.position)
                } else {
                    frame.blocking_overlay_path.clone()
                };
                let previous_hover_path = std::mem::take(&mut self.pointer_hover_path);
                let moved = self
                    .last_pointer_position
                    .map(|last| last.x != pointer.position.x || last.y != pointer.position.y)
                    .unwrap_or(true);
                // `None` 表示保留当前平台光标。只有真实指针事务从 Default 开始，
                // 再由路由控件替换，避免指针静止时动画/统计帧交替显示缩放和默认光标。
                if moved
                    || input.pointer_pressed
                    || input.secondary_pointer_pressed
                    || input.secondary_pointer_released
                    || pointer.released
                    || previous_hover_path != hover_path
                {
                    frame.cursor_icon = Some(CursorIcon::Default);
                }
                frame.boundary_release_owner = self
                    .pointer_capture
                    .as_ref()
                    .filter(|_| self.pointer_capture_button == PointerButton::Primary)
                    .and_then(|path| path.last().copied());
                let index_was_dirty = self.widget_index_dirty;
                dispatch_pointer_boundary_events(
                    self.root_mut_for_input(),
                    &previous_hover_path,
                    &hover_path,
                    pointer,
                    input.modifiers,
                    &mut frame,
                );
                self.pointer_hover_path = hover_path.clone();

                if input.pointer_pressed {
                    // 旧拥有者清理状态后才移交手势。
                    if self.pointer_capture.is_some()
                        && self.pointer_capture_button != PointerButton::Primary
                    {
                        let path = self.pointer_capture.take().unwrap();
                        let button = self.pointer_capture_button;
                        dispatch_pointer_event_on_path(
                            self.root_mut_for_input(),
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
                        self.root_mut_for_input(),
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
                        self.root_mut_for_input(),
                        pointer,
                        PointerButton::Primary,
                        PointerEventKind::Up,
                        &path,
                        input.modifiers,
                        &mut frame,
                    );
                    // 匹配的指针释放结束后不得保留指针捕获。
                    frame.pointer_capture_request = None;
                    self.pointer_capture = None;
                }

                // Down/Up 已携带当前指针位置，
                // 同一输入事务不再合成多余的 Move。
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
                        self.root_mut_for_input(),
                        pointer,
                        button,
                        PointerEventKind::Move,
                        &path,
                        input.modifiers,
                        &mut frame,
                    );
                    if frame.captured_move_layout_surface.is_some()
                        && previous_hover_path == hover_path
                    {
                        // No boundary callbacks ran, and the capture owner
                        // declared that the size change preserves routing.
                        self.widget_index_dirty = index_was_dirty;
                    }
                    if let Some(request) = frame.pointer_capture_request.take() {
                        self.pointer_capture = pointer_capture_path(&path, request);
                    }
                }
                if input.secondary_pointer_pressed {
                    // 旧拥有者清理状态后才移交手势。
                    if self.pointer_capture.is_some()
                        && self.pointer_capture_button != PointerButton::Secondary
                    {
                        let path = self.pointer_capture.take().unwrap();
                        let button = self.pointer_capture_button;
                        dispatch_pointer_event_on_path(
                            self.root_mut_for_input(),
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
                        self.root_mut_for_input(),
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
                        self.root_mut_for_input(),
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
                        self.root_mut_for_input(),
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
                    frame.boundary_release_owner = None;
                    dispatch_pointer_boundary_events(
                        self.root_mut_for_input(),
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
                        let stopped = dispatch_event_along_path(
                            self.root_mut_for_input(),
                            &path,
                            &event,
                            &mut frame,
                        );
                        frame.wheel_consumed |= stopped
                            || scroll_along_path(
                                self.root_mut_for_input(),
                                &path,
                                input.scroll_delta,
                            );
                    }
                }
            }

            // 指针处理器可以原子地启用子节点并聚焦它。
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
                            None,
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
                                self.root_mut_for_input(),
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

            // 事件处理器可能在同一事务中启用已有子节点或创建弹层并请求焦点；
            // 必须按目标当前状态校验。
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

            let capture_surface = frame
                .captured_move_layout_surface
                .take()
                .or(deferred_capture_surface);
            deferred_capture_surface = capture_surface.filter(|surface| {
                transaction.pointer_move
                    && !frame.post_interaction_layout
                    && !frame.event_paint_requested
                    && !self.widget_index_dirty
                    && self.overlays.entries().is_empty()
                    && self.pointer_capture_button == PointerButton::Primary
                    && frame.pointer_capture_request.is_none()
                    && self.pointer_capture.as_deref() == Some(self.pointer_hover_path.as_slice())
                    && self.pointer_hover_path.last() == Some(&surface.0)
                    && inputs.get(transaction_index + 1).is_some_and(|next| {
                        next.pointer_move
                            && next.input.pointer.is_some_and(|pointer| {
                                pointer.pressed
                                    && hits_pending_capture_surface(
                                        self.root(),
                                        pointer.position,
                                        *surface,
                                        &self.pointer_hover_path,
                                    )
                            })
                    })
            });
            frame.post_interaction_layout |=
                capture_surface.is_some() && deferred_capture_surface.is_none();

            // 下一事件之前提交它会读取的交互几何和作用域，
            // 不推进动画时钟，也不生成中间网格。
            let transaction_layout_started = Instant::now();
            if frame.post_interaction_layout {
                let font = self.font.clone();
                super::widget::with_font_measurement_context(&font, || {
                    self.arrange_root_for(size, &frame.layout_request_owners);
                });
                frame.layout_request_owners.clear();
                let viewport = Rect::from_min_max(Vec2::ZERO, size);
                prepare_overlays(self.root.as_mut(), viewport, viewport);
                transaction_layout_passes += 1;
                self.dirty = true;
            }
            if frame.post_interaction_layout
                || self.widget_index_dirty
                || frame.event_paint_requested
            {
                // 滚动和弹层状态变化可能只使绘制失效；
                // 下一次输入前仍须落定它们在源坐标中的视口。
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
            // Escape 和焦点转移可能在没有指针事件时释放捕获。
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
                self.arrange_root_for(size, &frame.layout_request_owners);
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
        let observed_in_overlay_walk = overlay_state_changed
            && observe_embedded_resize
            && !frame.post_interaction_layout
            && !frame.event_paint_requested
            && self.pointer_capture.is_none()
            && self.widget_index.duplicates.is_empty();
        if overlay_state_changed {
            if !frame.post_interaction_layout {
                let viewport = Rect::from_min_max(Vec2::ZERO, size);
                prepare_overlays(self.root.as_mut(), viewport, viewport);
            }
            self.overlays = if observed_in_overlay_walk {
                collect_overlays_for_embedded_resize(self.root.as_ref(), &mut self.surfaces)
            } else {
                collect_overlay_manager(self.root.as_ref())
            };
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
        let paint_owners = pending_paint_requested.then_some(&pending_paint_owners);
        if defer_paint {
            // Focus and capture callbacks may mutate a widget after the overlay
            // walk. Use the ordinary observation if they could have run.
            let observation_current = observed_in_overlay_walk
                && !scope_changed
                && !focus_changed
                && announced_focus == settled_focus
                && paint_owners.is_none();
            self.defer_embedded_paint(paint_owners, observation_current);
        } else {
            frame.mesh = self.render_after_layout(paint_owners);
        }
        frame.mesh_changed = input_mesh_changed || !self.last_mesh_reused;
        frame.timings.mesh_rebuilt = input_mesh_changed || (!defer_paint && frame.mesh_changed);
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
            // 滚动容器在绘制和输入路由时平移保留子节点；
            // 平台输入法候选窗口使用相同坐标空间。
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

/// 向每个浮层拥有者提供最近的活动内容视口。
///
/// Popup 保持在滚动、Tab、Panel、Window 与 Modal 内容区域内，
/// 不跨到兄弟停靠表面；Modal 和 Message 层有意保留完整场景视口。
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

/// 一次树推进收集的失效、动画和访问计数，避免为各状态重复遍历整树。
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

/// 仅绘制的命令刷新可能在上次更新的活动登记落定后开启工作；
/// 此处只发现这些变化，不执行控件代码。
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

/// 只推进活动动画/计时器，并在同次遍历汇总树状态，
/// 避免更新全部控件后再为动画与失效状态各扫描一次全树。
fn advance_widget_frames(
    widget: &mut dyn Widget,
    frame: &mut UiFrame,
    active_widgets: &mut HashSet<WidgetId>,
) -> TreeFrameSummary {
    let widget_id = widget.id();
    let mut widgets_advanced = 0;
    // 状态变化可能在 `needs_frame()` 为 true 前改变动画目标，
    // 例如 reduced-motion Drawer 从稳定状态开始关闭。
    // 先推进脏控件一次以观察新目标；之后纯动画帧仍跳过干净且不活动的控件。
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

/// 推进持久活动动画登记，无需遍历全树。
/// 公开修改 API 会标记 Scene 为脏，因此只有上一帧活动控件是唯一可能变化来源时才走此路径。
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
#[cfg(all(test, feature = "floating-window"))]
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
            pointer_move: false,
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
                pointer_move: false,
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
                pointer_move: false,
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
            // 导出捕获不构成新的普通 Scene 候选；Retainer 的
            // 普通 begin_capture 不启用 recording_widgets，仍计入候选。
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
        let root: WidgetRef = match mode {
            #[cfg(feature = "retainer")]
            "retainer" => Box::new(crate::RetainerPanel::new(Box::new(counter))),
            #[cfg(not(feature = "retainer"))]
            "retainer" => unreachable!("Retainer 字体恢复用例需要 retainer feature"),
            _ => Box::new(counter),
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
        // 独立像素拥有者提供度量参考，不接触 Scene 图集、
        // 失效标记、候选缓存或输入几何。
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
                    pointer_move: false,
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
        // 输入前重新准备候选，或继续使用实际上一候选的后备命中几何；
        // 禁止只切换几何而不更新候选。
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
    #[cfg(feature = "retainer")]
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
    #[cfg(feature = "retainer")]
    fn retainer_export_source_restore_preserves_normal_mesh_hit_geometry() {
        run("retainer", false, true);
    }
    #[test]
    fn portal_export_source_restore_preserves_normal_mesh_hit_geometry() {
        run("portal", false, true);
    }
}
