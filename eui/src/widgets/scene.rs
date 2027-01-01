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
    tree_invalidation,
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
mod update;
use composition::*;
use focus::*;
use index::*;
use lookup::*;
use routing::*;
use update::*;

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
/// 场景图标准备与缓存状态，聚合图标资源准备期的跨帧字段。
struct SceneIconState {
    resources: Option<crate::SharedIconResources>,
    prepared: crate::icon_resources::PreparedIconFrame,
    prepared_viewport: Option<Vec2>,
    prepared_once: bool,
    cached_stamp: crate::IconPaintStamp,
    pending: bool,
    dpr: f32,
}

impl SceneIconState {
    fn new(dpr: f32) -> Self {
        Self {
            resources: None,
            prepared: Default::default(),
            prepared_viewport: None,
            prepared_once: false,
            cached_stamp: Default::default(),
            pending: false,
            dpr,
        }
    }
}

/// 场景资源准备与版本状态：统一管理字体、图片、图标准备态与绘制资源修订号。
struct SceneResourceCache {
    font: SharedFontAtlas,
    images: SharedImageAtlas,
    icon: SceneIconState,
    paint_resource_revision: u64,
    observed_image_limits_revision: u64,
}

impl SceneResourceCache {
    fn new(font: SharedFontAtlas, images: SharedImageAtlas, icon_dpr: f32) -> Self {
        Self {
            font,
            images,
            icon: SceneIconState::new(icon_dpr),
            paint_resource_revision: 0,
            observed_image_limits_revision: 0,
        }
    }
}

/// 场景指针捕获与悬停路径路由器。
struct PointerRouter {
    last_position: Option<Vec2>,
    capture: Option<Vec<WidgetId>>,
    capture_button: PointerButton,
    hover_path: Vec<WidgetId>,
}

impl Default for PointerRouter {
    fn default() -> Self {
        Self {
            last_position: None,
            capture: None,
            capture_button: PointerButton::Primary,
            hover_path: Vec::new(),
        }
    }
}

/// 场景级 GPU Transform-Only 滚动槽位状态（从最近一次 base_mesh 编译结果派生，非第二权威）。
#[derive(Default)]
struct ScrollTransformState {
    bindings: Vec<crate::renderer::ScrollTransformBinding>,
    owners: HashSet<WidgetId>,
    device_scale: f32,
    pending_updates: Vec<(u32, cell_graphics::UiTransformSlot)>,
    last_sent: HashMap<u32, cell_graphics::UiTransformSlot>,
    last_transform_only: bool,
}

impl ScrollTransformState {
    fn reset(&mut self, bindings: Vec<crate::renderer::ScrollTransformBinding>, device_scale: f32) {
        self.owners.clear();
        for binding in &bindings {
            self.owners.insert(binding.owner);
        }
        self.bindings = bindings;
        self.device_scale = device_scale;
        self.pending_updates.clear();
        self.last_sent.clear();
        self.last_transform_only = false;
    }

    fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }
}

/// 单帧保留的最大不相交逻辑脏矩形数量；超出时按最小浪费面积合并。
pub const MAX_DAMAGE_RECTS: usize = 8;
/// 脏矩形默认安全扩张边距（逻辑像素），覆盖抗锯齿羽化与轻阴影边缘。
pub const DAMAGE_SHADOW_MARGIN_PX: f32 = 4.0;
/// 脏区总面积超过视口该比例时自动回退整屏重绘。
pub const DAMAGE_FULL_REPAINT_THRESHOLD: f32 = 0.50;

/// 单帧逻辑像素脏区报告，供宿主/渲染器决定 Scissor 局部重绘或整屏回退。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DamageReport {
    /// `true` 表示必须整屏重绘（首帧、窗口缩放、布局变化、覆盖率超 50% 或浮层/资源变化）。
    pub full_repaint: bool,
    /// `!full_repaint` 时合并且已扩张安全边距的逻辑像素脏矩形列表（空表示无绘制变化）。
    pub rects: Vec<Rect>,
}

/// 将原始脏矩形扩张安全边距、裁剪至视口、合并重叠/超出上限的矩形，并在面积 >50% 时回退整屏。
pub fn merge_damage_rects(
    raw: impl IntoIterator<Item = Rect>,
    viewport: Rect,
    margin: f32,
    max_rects: usize,
) -> DamageReport {
    let vp_w = (viewport.max.x - viewport.min.x).max(0.0);
    let vp_h = (viewport.max.y - viewport.min.y).max(0.0);
    let vp_area = vp_w * vp_h;
    if !vp_area.is_finite() || vp_area <= f32::EPSILON {
        return DamageReport {
            full_repaint: true,
            rects: Vec::new(),
        };
    }
    let m = if margin.is_finite() && margin > 0.0 {
        margin
    } else {
        0.0
    };
    let mut rects: Vec<Rect> = Vec::new();
    for r in raw {
        if !r.min.x.is_finite()
            || !r.min.y.is_finite()
            || !r.max.x.is_finite()
            || !r.max.y.is_finite()
        {
            return DamageReport {
                full_repaint: true,
                rects: Vec::new(),
            };
        }
        let min_x = (r.min.x - m).max(viewport.min.x);
        let min_y = (r.min.y - m).max(viewport.min.y);
        let max_x = (r.max.x + m).min(viewport.max.x);
        let max_y = (r.max.y + m).min(viewport.max.y);
        if max_x > min_x + f32::EPSILON && max_y > min_y + f32::EPSILON {
            rects.push(Rect::from_min_max(
                Vec2::new(min_x, min_y),
                Vec2::new(max_x, max_y),
            ));
        }
    }
    if rects.is_empty() {
        return DamageReport::default();
    }

    // 贪心合并重叠或相接的矩形直到不动点。
    let mut merged = true;
    while merged {
        merged = false;
        let mut i = 0;
        while i < rects.len() {
            let mut j = i + 1;
            while j < rects.len() {
                let a = rects[i];
                let b = rects[j];
                let overlaps = a.min.x <= b.max.x
                    && a.max.x >= b.min.x
                    && a.min.y <= b.max.y
                    && a.max.y >= b.min.y;
                if overlaps {
                    rects[i] = Rect::from_min_max(
                        Vec2::new(a.min.x.min(b.min.x), a.min.y.min(b.min.y)),
                        Vec2::new(a.max.x.max(b.max.x), a.max.y.max(b.max.y)),
                    );
                    rects.swap_remove(j);
                    merged = true;
                } else {
                    j += 1;
                }
            }
            i += 1;
        }
    }

    // 超出最大脏矩形数量上限时，每次合并“新增浪费面积最小”的一对。
    let cap = max_rects.max(1);
    let area = |r: Rect| (r.max.x - r.min.x).max(0.0) * (r.max.y - r.min.y).max(0.0);
    while rects.len() > cap {
        let mut best_pair = (0usize, 1usize);
        let mut best_waste = f32::INFINITY;
        for i in 0..rects.len() {
            let a = rects[i];
            let area_a = area(a);
            for j in (i + 1)..rects.len() {
                let b = rects[j];
                let u = Rect::from_min_max(
                    Vec2::new(a.min.x.min(b.min.x), a.min.y.min(b.min.y)),
                    Vec2::new(a.max.x.max(b.max.x), a.max.y.max(b.max.y)),
                );
                let waste = (area(u) - (area_a + area(b))).max(0.0);
                if waste < best_waste {
                    best_waste = waste;
                    best_pair = (i, j);
                }
            }
        }
        let (i, j) = best_pair;
        let a = rects[i];
        let b = rects[j];
        rects[i] = Rect::from_min_max(
            Vec2::new(a.min.x.min(b.min.x), a.min.y.min(b.min.y)),
            Vec2::new(a.max.x.max(b.max.x), a.max.y.max(b.max.y)),
        );
        rects.swap_remove(j);
    }

    let covered: f32 = rects.iter().copied().map(area).sum();
    if covered > vp_area * DAMAGE_FULL_REPAINT_THRESHOLD {
        DamageReport {
            full_repaint: true,
            rects: Vec::new(),
        }
    } else {
        DamageReport {
            full_repaint: false,
            rects,
        }
    }
}

pub struct UiScene {
    root: WidgetRef,
    widget_index: WidgetTreeIndex,
    widget_index_dirty: bool,
    widget_paths_dirty: bool,
    resources: SceneResourceCache,
    focus: FocusManager,
    overlays: OverlayManager,
    cached_mesh: SharedUiMesh,
    cached_base_mesh: SharedUiMesh,
    cached_overlay_mesh: Option<SharedUiMesh>,
    split_mesh_output: bool,
    cached_base_checkpoint: Option<UiMeshCheckpoint>,
    surfaces: crate::surface::UiSurfaces,
    surface_composition_dirty: bool,
    local_paint_deferred: bool,
    cached_portal_owners: HashSet<WidgetId>,
    portal_owners_scratch: HashSet<WidgetId>,
    surface_hit_revision: u64,
    cached_final_composition: Option<FinalCompositionState>,
    last_mesh_reused: bool,
    last_base_mesh_reused: bool,
    scroll_transform_state: ScrollTransformState,
    last_damage: DamageReport,
    damage_full_repaint_pending: bool,
    animations_active: bool,
    active_widgets: HashSet<WidgetId>,
    dirty: bool,
    pending_keyboard_focus: Option<WidgetId>,
    last_size: Option<Vec2>,
    root_slot_layout: bool,
    pointer_router: PointerRouter,
    theme: Theme,
    window_focused: bool,
    tooltip_last_close: Rc<std::cell::Cell<Option<Instant>>>,
    clipboard: crate::clipboard::ClipboardTransactions,
    clipboard_completions: Vec<crate::ClipboardCompletion>,
    overlay_keyboard_owner: Option<WidgetId>,
    /// 跨运行稳定的测试/语义选择器双向映射（如 XML `id` 或显式 `test_id`）。
    test_ids: HashMap<WidgetId, String>,
    widgets_by_test_id: HashMap<String, WidgetId>,
}

/// 输入状态：由外部系统在每一帧构造，包含指针与键盘信息
#[derive(Clone, Debug, Default)]
pub struct UiInput {
    pub pointer: Option<PointerState>,
    pub pointer_pressed: bool,
    pub secondary_pointer_pressed: bool,
    pub secondary_pointer_released: bool,
    /// 本次中键按压边沿，true 为按下，false 为释放。
    pub middle_pointer: Option<bool>,
    pub activate: bool,
    /// 语义取消请求，通常由 Escape 产生。
    pub cancel: bool,
    pub text_edit: Option<TextEditState>,
    /// 逻辑像素滚动量；正值使内容向右/向下移动。
    pub scroll_delta: Vec2,
    /// 允许控件将本次精确滚动解释为触控板手势。
    pub touchpad_scroll: bool,
    /// 本帧滚动手势开始（手指落上触控板），用于接住正在回弹的弹簧并重置惯性状态。
    pub scroll_started: bool,
    /// 本帧滚动手势已结束/取消（如 macOS 触控板双指抬起），触发触边过冲立即回弹。
    pub scroll_ended: bool,
    /// 当前是否正处于手指按住触控板的直接拖拽期（未收到 `Ended` 前保持紧贴手指）。
    pub scroll_touch_active: bool,
    /// 本帧滚动增量来自系统惯性（macOS `momentumPhase`），触边时不再延迟回弹或死锁。
    pub scroll_momentum: bool,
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
    /// 默认拆分输出模式下独立携带的浮层网格；合并模式（`set_split_mesh_output(false)`）或无可见浮层时为 `None`。
    pub overlay_mesh: Option<SharedUiMesh>,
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
    pub ui_events: Vec<UiEventRecord>,
    pub cursor_icon: Option<CursorIcon>,
    pub ime_position: Option<Vec2>,
    /// 聚焦编辑控件为平台剪贴板生成的文本。
    pub clipboard_text: Option<String>,
    /// 宿主必须恰好执行一次的请求；clipboard_text 仅为旧接口投影。
    pub clipboard_requests: Vec<crate::ClipboardRequest>,
    pub clipboard_reports: Vec<crate::ClipboardReport>,
}

/// 帧内私有路由草稿：仅在 `scene` 子模块事务执行期流转，不暴露给外部帧消费者。
#[derive(Clone, Debug, Default)]
pub(super) struct FrameRoutingScratch {
    bounded_semantics_edges: Option<Vec<(WidgetId, WidgetId, usize)>>,
    /// 指针命中的最高浮层路径。路径之外的控件不会收到本帧指针，避免事件穿透。
    blocking_overlay_path: Vec<WidgetId>,
    /// 滚轮/触控板/缩放事件不得穿透的阻断浮层拥有者（Capture/Bubble 不越过该节点向上分发）。
    wheel_bubble_barrier: Option<WidgetId>,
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
    // 仅在原焦点路径因隐藏、禁用或退出活动树而退役的 FocusOut 期间有效。
    focus_invalidated: bool,
    semantic_path_scratch: Vec<WidgetId>,
    semantic_events_scratch: Vec<UiEventKind>,
}

impl UiFrame {
    /// 返回包含基础层与浮层的合并网格；无独立浮层时零拷贝复用 `mesh`。
    pub fn compose_mesh(&self) -> SharedUiMesh {
        let Some(overlay) = &self.overlay_mesh else {
            return Arc::clone(&self.mesh);
        };
        if overlay.is_empty() && overlay.post_process.effects.is_empty() {
            return Arc::clone(&self.mesh);
        }
        let mut combined = (*self.mesh).clone();
        combined.append(overlay);
        Arc::new(combined)
    }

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
        let empty_mesh = Arc::new(UiMesh::default());
        let mut scene = Self {
            root,
            widget_index: WidgetTreeIndex::default(),
            widget_index_dirty: true,
            widget_paths_dirty: true,
            resources: SceneResourceCache::new(font, images, icon_dpr),
            focus: FocusManager::default(),
            overlays: OverlayManager::default(),
            cached_mesh: Arc::clone(&empty_mesh),
            cached_base_mesh: empty_mesh,
            cached_overlay_mesh: None,
            split_mesh_output: true,
            cached_base_checkpoint: None,
            surfaces: Default::default(),
            surface_composition_dirty: false,
            local_paint_deferred: false,
            cached_portal_owners: HashSet::new(),
            portal_owners_scratch: HashSet::new(),
            surface_hit_revision: 1,
            cached_final_composition: None,
            last_mesh_reused: false,
            last_base_mesh_reused: false,
            scroll_transform_state: ScrollTransformState::default(),
            last_damage: DamageReport {
                full_repaint: true,
                rects: Vec::new(),
            },
            damage_full_repaint_pending: true,
            animations_active: false,
            active_widgets: HashSet::new(),
            dirty: true,
            pending_keyboard_focus: None,
            last_size: None,
            root_slot_layout: false,
            pointer_router: PointerRouter::default(),
            theme,
            window_focused: true,
            tooltip_last_close: Rc::new(std::cell::Cell::new(None)),
            clipboard: Default::default(),
            clipboard_completions: Vec::new(),
            overlay_keyboard_owner: None,
            test_ids: HashMap::new(),
            widgets_by_test_id: HashMap::new(),
        };
        theme.apply_to_subtree(scene.root.as_mut());
        scene.rebuild_widget_index();
        scene
    }

    /// 取出本帧待原地提交到 GPU 的 Transform-Only 槽位更新（纯滚动/拖拽快路径产物）。
    pub fn take_pending_transform_updates(&mut self) -> Vec<(u32, cell_graphics::UiTransformSlot)> {
        std::mem::take(&mut self.scroll_transform_state.pending_updates)
    }

    /// 最近一次帧更新是否命中了零重编 GPU Transform-Only 快路径。
    pub fn last_frame_transform_only(&self) -> bool {
        self.scroll_transform_state.last_transform_only
    }

    /// 获取最近一次绘制产生的逻辑脏区报告（供宿主在保留后台缓冲时启用 Scissor 局部重绘）。
    pub fn last_damage_report(&self) -> &DamageReport {
        &self.last_damage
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
        self.widget_paths_dirty = true;
        self.dirty = true;
    }

    fn rebuild_widget_index(&mut self) {
        self.widget_index.rebuild(self.root.as_ref());
        let removed = self
            .surfaces
            .retain_mounted(|owner| self.widget_index.all_path(owner).is_some());
        self.mark_surface_composition_dirty(removed);
        self.widget_index_dirty = false;
        self.widget_paths_dirty = false;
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
        (self.local_paint_deferred && self.surfaces.paint_delegated()).then_some({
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
            .focus_order_contains(self.focus.active_roots(), widget)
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

    fn has_pending_focus(&self) -> bool {
        self.focus.has_pending_request() || self.pending_keyboard_focus.is_some()
    }

    /// 控件是否正在过渡，或目标已被外部修改、仍需下一次场景更新观察。
    pub fn needs_frame(&self) -> bool {
        if self.dirty
            || self.has_pending_focus()
            || self.surface_composition_dirty
            || !self.clipboard_completions.is_empty()
            || self.resources.images.borrow().limits_revision()
                != self.resources.observed_image_limits_revision
            || self.resources.icon.pending
            || self.resources.icon.resources.as_ref().is_some_and(|i| {
                i.borrow().stamp(self.resources.icon.dpr) != self.resources.icon.prepared.stamp
            })
            || self.animations_active
        {
            return true;
        }
        let summary = summarize_tree(self.root());
        summary.needs_frame || summary.invalidation.needs_paint()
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
        self.has_active_pointer_capture() || routing::blocks_host_pointer_at(self.root(), position)
    }

    pub fn has_active_pointer_capture(&self) -> bool {
        self.pointer_router.capture.as_ref().is_some_and(|path| {
            !path.is_empty()
                && path.iter().all(|id| {
                    self.widget_index
                        .active_state(*id)
                        .is_some_and(WidgetState::accepts_pointer)
                })
        })
    }

    pub fn active_pointer_capture(&self) -> Option<WidgetId> {
        self.has_active_pointer_capture()
            .then(|| {
                self.pointer_router
                    .capture
                    .as_ref()
                    .and_then(|path| path.last().copied())
            })
            .flatten()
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
    /// 登记控件的稳定测试/语义选择器（如 XML `id` 或显式 `test_id`），自动维护双向映射。
    pub fn register_test_id(&mut self, widget: WidgetId, test_id: impl Into<String>) {
        let test_id = test_id.into();
        if test_id.is_empty() {
            self.remove_test_id(widget);
            return;
        }
        if let Some(old_id) = self.test_ids.insert(widget, test_id.clone())
            && old_id != test_id
            && self.widgets_by_test_id.get(&old_id) == Some(&widget)
        {
            self.widgets_by_test_id.remove(&old_id);
        }
        if let Some(old_widget) = self.widgets_by_test_id.insert(test_id, widget)
            && old_widget != widget
        {
            self.test_ids.remove(&old_widget);
        }
    }

    /// 移除控件已登记的稳定选择器。
    pub fn remove_test_id(&mut self, widget: WidgetId) {
        if let Some(old_id) = self.test_ids.remove(&widget)
            && self.widgets_by_test_id.get(&old_id) == Some(&widget)
        {
            self.widgets_by_test_id.remove(&old_id);
        }
    }

    /// 查询控件对应的稳定选择器。
    pub fn test_id_for(&self, widget: WidgetId) -> Option<&str> {
        self.test_ids.get(&widget).map(String::as_str)
    }

    /// 按稳定选择器查找运行 `WidgetId`。
    pub fn widget_by_test_id(&self, test_id: &str) -> Option<WidgetId> {
        self.widgets_by_test_id.get(test_id).copied()
    }

    /// 按稳定选择器读取当前活动语义树中的节点快照。
    pub fn find_semantics_by_test_id(&self, test_id: &str) -> Option<SemanticsNode> {
        let target = self.widget_by_test_id(test_id)?;
        let tree = self.build_semantics_tree()?;
        tree.find(target).cloned()
    }

    /// 按组合条件在当前活动语义树中检索匹配节点。
    pub fn query_semantics(&self, query: &crate::SemanticsQuery<'_>) -> Vec<SemanticsNode> {
        let Some(tree) = self.build_semantics_tree() else {
            return Vec::new();
        };
        let mut results = Vec::new();
        self.collect_matching_semantics(&tree, query, &mut results);
        results
    }

    /// 导出带 `test_id`、几何边界、状态与可执行动作的 JSON 语义树，供 Agent 或诊断工具读取。
    pub fn dump_semantics_json(&self) -> Option<serde_json::Value> {
        let tree = self.build_semantics_tree()?;
        Some(self.semantics_node_to_json(&tree))
    }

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
        if let Some(path) = self.pointer_router.capture.take() {
            let pointer = PointerState {
                position: self.pointer_router.last_position.unwrap_or(Vec2::ZERO),
                ..Default::default()
            };
            let button = self.pointer_router.capture_button;
            let mut cancelled = UiFrame::default();
            let mut scratch = FrameRoutingScratch::default();
            dispatch_pointer_event_on_path(
                self.root_mut_for_input(),
                pointer,
                button,
                PointerEventKind::Cancel,
                &path,
                UiModifiers::default(),
                &mut cancelled,
                &mut scratch,
            );
        }
        self.pointer_router.hover_path.clear();
        self.pointer_router.last_position = None;
        self.tooltip_last_close.set(None);
        self.reset_clipboard_session();
        self.dirty = true;
        self.last_size = None;
    }

    /// 显示输入暂停期间，观察真实宿主焦点事实。
    pub fn observe_suspended_window_focus(&mut self, focused: bool) {
        if self.window_focused != focused {
            self.window_focused = focused;
            if !focused {
                self.tooltip_last_close.set(None);
            }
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
        UiFrame::default()
    }

    /// 克隆共享字体图集句柄，供宿主同步纹理；不复制像素。
    pub fn font_atlas(&self) -> SharedFontAtlas {
        self.resources.font.clone()
    }

    /// 修改场景字体服务，清除依赖它的字形缓存并使布局/绘制失效，
    /// 让新注册应用字体在下一帧生效。
    pub fn configure_fonts<R>(
        &mut self,
        configure: impl FnOnce(&mut crate::FontManager) -> R,
    ) -> R {
        let result = {
            let mut atlas = self.resources.font.borrow_mut();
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
        let changed = self
            .resources
            .font
            .borrow_mut()
            .set_scale_factor(scale_factor);
        let icon_changed = self.resources.icon.dpr != scale_factor;
        if !changed && !icon_changed {
            return false;
        }
        self.resources.icon.dpr = scale_factor;
        self.dirty = true;
        // 非整数 DPI 变化可能影响依赖字体的固有几何。
        self.last_size = None;
        true
    }

    /// 启用后，`UiFrame::mesh` 仅携带基础层，`UiFrame::overlay_mesh` 独立携带浮层，
    /// 浮层动画帧无需在 CPU 侧克隆基础网格（需配合支持双网格的宿主/渲染器使用）。
    pub fn set_split_mesh_output(&mut self, enabled: bool) {
        if self.split_mesh_output != enabled {
            self.split_mesh_output = enabled;
            self.cached_final_composition = None;
            self.dirty = true;
        }
    }

    /// 查询是否启用基础/浮层双网格拆分输出。
    pub fn split_mesh_output(&self) -> bool {
        self.split_mesh_output
    }

    /// 读取图标准备和字体使用的设备像素倍率。
    pub fn scale_factor(&self) -> f32 {
        self.resources.icon.dpr
    }
    /// 安装共享图标资源上下文，标记场景脏并退役基础网格检查点，下次绘制前重新准备图标。
    pub fn set_icon_resources(&mut self, icons: crate::SharedIconResources) {
        self.resources.icon.resources = Some(icons);
        self.resources.icon.prepared_once = false;
        self.resources.paint_resource_revision =
            self.resources.paint_resource_revision.wrapping_add(1);
        self.dirty = true;
        self.cached_base_checkpoint = None;
    }
    /// 克隆当前可选图标资源上下文句柄。
    pub fn icon_resources(&self) -> Option<crate::SharedIconResources> {
        self.resources.icon.resources.clone()
    }

    /// 返回共享的图片图集。
    pub fn image_atlas(&self) -> SharedImageAtlas {
        self.resources.images.clone()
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
        theme.apply_to_subtree(self.root.as_mut());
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
        if !self.widget_paths_dirty {
            if self.widget_index.all_duplicates.contains(&id) {
                return None;
            }
            let path = self.widget_index.all_path(id)?;
            return visit_widget_on_path(self.root(), path, visitor);
        }
        if count_widget_matches(self.root(), id) != 1 {
            return None;
        }
        visit_widget(self.root(), id, visitor)
    }

    fn ensure_widget_paths(&mut self) {
        if self.widget_paths_dirty {
            self.widget_index.rebuild_all_paths(self.root.as_ref());
            self.widget_paths_dirty = false;
        }
    }

    /// 通过回调作用域内的借用修改单个控件。
    ///
    /// 先复用或构建一次路径索引；若被修改节点前后均为叶节点且身份未变，
    /// 保留稳定路径索引以避免连续批量更新退化为 O(K*N) 全树扫描。
    pub fn with_widget_mut<R>(
        &mut self,
        id: WidgetId,
        visitor: impl FnOnce(&mut dyn Widget) -> R,
    ) -> Option<R> {
        self.ensure_widget_paths();
        if self.widget_index.all_duplicates.contains(&id) {
            return None;
        }
        let path = self.widget_index.all_path(id)?.to_vec();
        self.block_surface_reuse_for(id);
        if self.surfaces.has_boundaries() || self.surfaces.tracks_embedded_paint() {
            self.surface_composition_dirty = true;
        }
        self.widget_index_dirty = true;
        self.dirty = true;
        let mut structure_may_have_changed = false;
        let checked_visitor = |widget: &mut dyn Widget| {
            let before_has_children = has_any_child(widget);
            let result = visitor(widget);
            let after_has_children = has_any_child(widget);
            structure_may_have_changed =
                before_has_children || after_has_children || widget.id() != id;
            result
        };
        let result = visit_widget_mut_on_path(self.root.as_mut(), &path, checked_visitor);
        self.widget_paths_dirty |= structure_may_have_changed;
        result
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
        self.ensure_widget_paths();
        if self.widget_index.all_duplicates.contains(&id) {
            return None;
        }
        let path = self.widget_index.all_path(id)?.to_vec();
        self.dirty = true;
        let mut interaction_changed = false;
        let checked_visitor = |widget: &mut dyn Widget| {
            let before = interaction_signature(widget);
            let result = visitor(widget);
            interaction_changed = before != interaction_signature(widget);
            result
        };
        let result = visit_widget_mut_on_path(self.root.as_mut(), &path, checked_visitor);
        self.widget_index_dirty |= interaction_changed;
        result
    }

    /// 按具体控件类型只读访问单个控件；ID 不存在、重复或类型不匹配时返回 `None`。
    pub fn with_widget_as<W: Widget + 'static, R>(
        &self,
        id: WidgetId,
        visitor: impl FnOnce(&W) -> R,
    ) -> Option<R> {
        self.with_widget(id, |widget| {
            widget.as_any().downcast_ref::<W>().map(visitor)
        })
        .flatten()
    }

    /// 按具体控件类型可变访问单个控件；ID 不存在、重复或类型不匹配时返回 `None`。
    pub fn with_widget_mut_as<W: Widget + 'static, R>(
        &mut self,
        id: WidgetId,
        visitor: impl FnOnce(&mut W) -> R,
    ) -> Option<R> {
        self.with_widget_mut(id, |widget| {
            widget.as_any_mut().downcast_mut::<W>().map(visitor)
        })
        .flatten()
    }

    /// 按具体控件类型进行不改变树结构的高频可变访问。
    pub fn with_widget_mut_preserving_structure_as<W: Widget + 'static, R>(
        &mut self,
        id: WidgetId,
        visitor: impl FnOnce(&mut W) -> R,
    ) -> Option<R> {
        self.with_widget_mut_preserving_structure(id, |widget| {
            widget.as_any_mut().downcast_mut::<W>().map(visitor)
        })
        .flatten()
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
        self.widget_paths_dirty = true;
        self.dirty = true;
        find_widget_mut_for_test(self.root.as_mut(), id)
    }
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
mod focus_activation_tests;
#[cfg(test)]
#[path = "scene/host_pointer_tests.rs"]
mod host_pointer_tests;
#[cfg(test)]
#[path = "scene/inline_tests.rs"]
mod inline_tests;
#[cfg(all(test, feature = "floating-window"))]
#[path = "scene/multi_root_scope_tests.rs"]
mod multi_root_scope_tests;
#[cfg(test)]
#[path = "scene/runtime_input_semantics_tests.rs"]
mod runtime_input_semantics_tests;
