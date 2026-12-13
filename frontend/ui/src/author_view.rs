//! UI 作者视图投影；作品事务通过宿主的统一 Project Command 路径执行。
use eui::{WidgetExt, WidgetSurface};
use ui_editor::layout_document::EuiSlotExt;
#[cfg(test)]
use ui_editor::layout_document::IntoStoredSlot;
mod inspector_projection;
#[cfg(test)]
mod plot_binding_tests;
mod plot_bindings;
use inspector_projection::UiInspectorProjection;
pub use inspector_projection::{
    UiInspectorChange, UiInspectorCursor, UiInspectorFrame, UiInspectorSnapshot,
};
#[path = "author_view/preview_semantics.rs"]
pub(super) mod preview_semantics;
#[path = "ui_widget_palette.rs"]
mod widget_palette;
use widget_palette::UiWidgetPalette;

use crate::author_preview::{
    LayoutPreview, PreviewGeneration, PreviewGeometry, PreviewNodeGeometry,
};
use cell_icons::{IconRef, builtin};
use editor_ui_shared::input_intent as editor_input;
use eui::layout::LayoutSupport;
use eui::{
    DeclarativeError, EventContext, Renderer, StrokeStyle, UiEvent, UiEventKind, UiEventPhase,
    UiFocusEventKind, Widget, WidgetDescriptor, WidgetFactoryRegistry, WidgetId,
};
use math::{Color32, Rect, Vec2};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};
#[cfg(test)]
use ui_editor::layout_document::{StoredAlign, StoredDockRegion, StoredDockSize};
#[cfg(test)]
use ui_editor::slot_inspector::slot_field_specs;
use ui_editor::{
    UiNodeId,
    layout_document::{
        LayoutBudget, LayoutDocument, StoredAnchorAxis, StoredItemLayout, StoredLength, StoredSlot,
    },
};

#[derive(Clone, Debug)]
/// 已确认的 UI 编辑或导航请求；由 Host 路由，枚举本身不执行作品写入。
pub enum UiAuthorAction {
    CreatePlotCurve {
        revision: u64,
        catalog_token: Option<u64>,
        curve: ui_editor::plot_authoring::PendingPlotCurve,
    },
    SetPlotCurve {
        revision: u64,
        catalog_token: Option<u64>,
        curve: ui_editor::plot_authoring::PlotCurveBinding,
    },
    RemovePlotCurve {
        node: UiNodeId,
        revision: u64,
        series: ui_editor::plot_authoring::PlotSeriesId,
    },
    ReloadPlotCatalog {
        node: UiNodeId,
        revision: u64,
    },
    Select(Option<UiNodeId>),
    SelectMany {
        primary: Option<UiNodeId>,
        nodes: Vec<UiNodeId>,
    },
    SetSlots {
        edits: Vec<(UiNodeId, StoredSlot)>,
        revision: u64,
        generation: Option<PreviewGeneration>,
    },
    DeleteMany {
        nodes: Vec<UiNodeId>,
        revision: u64,
    },
    SetProperties {
        edits: Vec<ui_editor::author_commands::UiPropertyEdit>,
        revision: u64,
    },
    SetProperty {
        node: UiNodeId,
        revision: u64,
        property: String,
        value: cell_semantics::SemanticValue,
    },
    Create {
        parent: UiNodeId,
        tag: String,
        revision: u64,
    },
    Clone {
        node: UiNodeId,
        revision: u64,
    },
    DuplicateMany {
        nodes: Vec<UiNodeId>,
        revision: u64,
    },
    DuplicateWithSlots {
        edits: Vec<(UiNodeId, StoredSlot)>,
        revision: u64,
        generation: Option<PreviewGeneration>,
    },
    Reorder {
        node: UiNodeId,
        index: usize,
        revision: u64,
    },
    Reparent {
        node: UiNodeId,
        parent: UiNodeId,
        index: usize,
        revision: u64,
        reset_layout: bool,
    },
    Delete {
        node: UiNodeId,
        revision: u64,
    },
    Save {
        root: UiNodeId,
        revision: u64,
    },
    SetSlot {
        node: UiNodeId,
        revision: u64,
        generation: Option<PreviewGeneration>,
        slot: StoredSlot,
    },
    EnsureEventHandler(UiEventHandlerIntent),
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
/// 文档导航表面，与 Design/Preview 交互模式独立。
pub enum UiAuthorSurface {
    #[default]
    Layout,
    Logic,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UiEventHandlerAction {
    #[default]
    Ensure,
    Unbind,
    Bind(cell_semantics::SemanticRef),
    BindEntry {
        event: cell_semantics::SemanticRef,
        entry: cell_semantics::SemanticRef,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
/// 冻结事件操作的项目、资产、目标与版本，供 Host 校验后导航或执行正式命令。
pub struct UiEventHandlerIntent {
    pub project: db::ProjectId,
    pub asset: db::AssetId,
    pub project_revision: cell_project::ProjectRevision,
    pub root: UiNodeId,
    pub revision: u64,
    pub target: Option<UiNodeId>,
    pub host_event: String,
    pub action: UiEventHandlerAction,
}

#[derive(Clone, Debug, PartialEq)]
/// 属性面板中的事件能力投影，包含现有处理器、复用候选及运行支持状态。
pub struct UiBehaviorEvent {
    pub has_handler: bool,
    pub shared_source: bool,
    pub candidates: Vec<(
        String,
        cell_semantics::SemanticPath,
        Option<cell_semantics::SemanticPath>,
    )>,
    pub host_event: String,
    pub target: Option<UiNodeId>,
    pub runtime_supported: bool,
    pub runtime_note: Option<String>,
    pub inputs: cell_semantics::SemanticValue,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// 布局设计与交互预览的切换状态，不改变作品内容。
pub enum UiAuthorMode {
    Design,
    Preview,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiAuthorToolbarAction {
    Save,
    ZoomOut,
    ZoomIn,
    CycleCanvasSize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// 多选控件的对齐与等距分布操作，执行后统一产出单笔原子 `UiAuthorAction::SetSlots`。
pub enum UiAlignOp {
    Left,
    CenterH,
    Right,
    Top,
    CenterV,
    Bottom,
    DistributeH,
    DistributeV,
}

impl UiAlignOp {
    pub const ALIGN_OPS: [Self; 6] = [
        Self::Left,
        Self::CenterH,
        Self::Right,
        Self::Top,
        Self::CenterV,
        Self::Bottom,
    ];
    pub const DISTRIBUTE_OPS: [Self; 2] = [Self::DistributeH, Self::DistributeV];

    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "左对齐",
            Self::CenterH => "水平居中",
            Self::Right => "右对齐",
            Self::Top => "顶对齐",
            Self::CenterV => "垂直居中",
            Self::Bottom => "底对齐",
            Self::DistributeH => "水平等距分布",
            Self::DistributeV => "垂直等距分布",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiCanvasSizeMode {
    Fullscreen,
    Fixed { width: u32, height: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
/// 供宿主标题栏读取的保存能力与画布尺寸展示快照。
pub struct UiAuthorToolbarState {
    pub save_enabled: bool,
    pub canvas_size_label: String,
    pub show_layout_bounds: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
/// 宿主为当前输入批次提供的快捷动作，避免多个作者表面重复处理同一输入。
pub struct UiAuthorInputActions {
    /// 应用依据实际获得焦点的作者表面，仅路由一次作者命令。
    pub author_shortcuts_managed: bool,
    pub confirm: bool,
    pub cancel: bool,
    pub delete: bool,
    pub navigate_up: bool,
    pub navigate_down: bool,
    pub navigate_home: bool,
    pub navigate_end: bool,
}
#[derive(Clone, Copy)]
enum UiAuthorKeyAction {
    Confirm,
    Cancel,
    Delete,
    NavigateUp,
    NavigateDown,
    NavigateHome,
    NavigateEnd,
}
fn key_action(s: &State, event: &UiEvent, action: UiAuthorKeyAction) -> bool {
    let Some(key) = editor_input::key(event) else {
        return false;
    };
    let configured = match action {
        UiAuthorKeyAction::Confirm => s.input_actions.confirm,
        UiAuthorKeyAction::Cancel => s.input_actions.cancel,
        UiAuthorKeyAction::Delete => s.input_actions.delete,
        UiAuthorKeyAction::NavigateUp => s.input_actions.navigate_up,
        UiAuthorKeyAction::NavigateDown => s.input_actions.navigate_down,
        UiAuthorKeyAction::NavigateHome => s.input_actions.navigate_home,
        UiAuthorKeyAction::NavigateEnd => s.input_actions.navigate_end,
    };
    if configured {
        return true;
    }
    #[cfg(test)]
    return matches!(
        (action, key),
        (UiAuthorKeyAction::Confirm, editor_input::KeyIntent::Confirm)
            | (UiAuthorKeyAction::Cancel, editor_input::KeyIntent::Cancel)
            | (UiAuthorKeyAction::Delete, editor_input::KeyIntent::Delete)
            | (
                UiAuthorKeyAction::NavigateUp,
                editor_input::KeyIntent::NavigateUp
            )
            | (
                UiAuthorKeyAction::NavigateDown,
                editor_input::KeyIntent::NavigateDown
            )
            | (
                UiAuthorKeyAction::NavigateHome,
                editor_input::KeyIntent::NavigateHome
            )
            | (
                UiAuthorKeyAction::NavigateEnd,
                editor_input::KeyIntent::NavigateEnd
            )
    );
    #[cfg(not(test))]
    let _ = key;
    #[cfg(not(test))]
    false
}
/// 同文档作者视图共享的展示状态：只读来源、选择、草稿、预览与待交给 Host 的动作。
/// 来源副本仅用于投影；作品接受、修订和历史仍由 ProjectSession 管理。
/// Plot 曲线绑定草稿与函数目录缓存。
#[derive(Default)]
pub(super) struct PlotState {
    pub(super) draft: Option<ui_editor::plot_authoring::PlotBindingDraft>,
    pub(super) catalog: Option<(u64, Arc<ui_editor::plot_authoring::PlotFunctionCatalog>)>,
    pub(super) catalog_error: Option<String>,
}

impl PlotState {
    pub(super) fn clear(&mut self) {
        self.draft = None;
        self.catalog = None;
        self.catalog_error = None;
    }
}

/// 画布视口尺寸、平移缩放与交互代际状态。
pub(super) struct CanvasViewportState {
    pub(super) viewport: Vec2,
    pub(super) size_mode: UiCanvasSizeMode,
    pub(super) show_layout_bounds: bool,
    pub(super) wheel_routed: bool,
    pub(super) pan: Vec2,
    pub(super) pan_inertia: math::PanInertia,
    pub(super) pan_bounce_velocity: Vec2,
    pub(super) pan_target: Option<Vec2>,
    pub(super) pan_dragging: bool,
    pub(super) zoom: f32,
    pub(super) interaction_generation: u64,
    pub(super) origin: Vec2,
    pub(super) bounds: Rect,
    pub(super) viewport_known: bool,
}

impl Default for CanvasViewportState {
    fn default() -> Self {
        Self {
            viewport: Vec2::new(800., 600.),
            size_mode: UiCanvasSizeMode::Fullscreen,
            show_layout_bounds: false,
            wheel_routed: false,
            pan: canvas_ruler_offset(UiAuthorMode::Design),
            pan_inertia: math::PanInertia::default(),
            pan_bounce_velocity: Vec2::ZERO,
            pan_target: None,
            pan_dragging: false,
            zoom: 1.,
            interaction_generation: 0,
            origin: Vec2::ZERO,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            viewport_known: false,
        }
    }
}

/// 预览模式输入焦点与平台剪贴板/光标帧桥接状态。
#[derive(Default)]
pub(super) struct PreviewInputState {
    pub(super) pointer: Option<eui::PointerState>,
    pub(super) modifiers: eui::UiModifiers,
    pub(super) focused: bool,
    pub(super) host_window_focused: bool,
    pub(super) platform: eui::UiFrame,
    pub(super) completions: Vec<eui::ClipboardCompletion>,
}

impl PreviewInputState {
    pub(super) fn reset_for_document(&mut self) {
        self.focused = false;
        self.pointer = None;
        self.modifiers = eui::UiModifiers::default();
        self.platform = eui::UiFrame::default();
        self.completions.clear();
    }
}

/// 渲染图集、主题、组件工厂注册表与调色板标签等共享资源。
pub(super) struct AuthorResources {
    pub(super) registry: WidgetFactoryRegistry,
    pub(super) theme: eui::Theme,
    pub(super) theme_signature: String,
    pub(super) palette: Vec<String>,
    pub(super) font: eui::SharedFontAtlas,
    pub(super) images: eui::SharedImageAtlas,
}

impl Default for AuthorResources {
    fn default() -> Self {
        let registry = ui_editor::layout_document::author_registry();
        let palette = ui_editor::layout_document::author_widget_tags(&registry);
        let theme = eui::Theme::default();
        let theme_signature = format!("{theme:?}");
        Self {
            registry,
            theme,
            theme_signature,
            palette,
            font: Rc::new(RefCell::new(eui::FontAtlas::default())),
            images: Rc::new(RefCell::new(eui::UiTextureAtlas::default())),
        }
    }
}

/// 设计态画布 GPU 网格所需的视口与主题参数快照。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaintedUiCanvasGrid {
    pub image: eui::ExternalImageId,
    pub bounds: Rect,
    pub view_origin: Vec2,
    pub zoom: f32,
    pub minor_color: Color32,
    pub major_color: Color32,
    pub axis_color: Color32,
}

/// 视图挂载标识、画布重绘代际与调色板目标缓存等局部同步状态。
pub(super) struct AuthorChromeState {
    pub(super) view_ids: Vec<WidgetId>,
    pub(super) inspector_name_input: Option<WidgetId>,
    pub(super) palette_parent_cache: Cell<Option<(u64, Option<UiNodeId>)>>,
    pub(super) canvas_paint_epoch: u64,
    pub(super) grid_image: eui::ExternalImageId,
    pub(super) gpu_grid_enabled: Cell<bool>,
    pub(super) painted_canvas_grid: Cell<Option<PaintedUiCanvasGrid>>,
}

impl Default for AuthorChromeState {
    fn default() -> Self {
        Self {
            view_ids: Vec::new(),
            inspector_name_input: None,
            palette_parent_cache: Cell::new(None),
            canvas_paint_epoch: 0,
            grid_image: eui::ExternalImageId::new(),
            gpu_grid_enabled: Cell::new(false),
            painted_canvas_grid: Cell::new(None),
        }
    }
}

pub(super) struct InspectorNumberPreview {
    pub(super) revision: u64,
    pub(super) preview: LayoutPreview,
    pub(super) submitted: bool,
}

pub(super) struct State {
    plot: PlotState,
    canvas: CanvasViewportState,
    preview_input: PreviewInputState,
    resources: AuthorResources,
    chrome: AuthorChromeState,
    document: Option<Arc<LayoutDocument>>,
    revision: u64,
    author_cursor: Option<cell_project::ProjectEditCursor>,
    author_target_generation: u64,
    selected: Option<UiNodeId>,
    selected_nodes: Vec<UiNodeId>,
    read_only: bool,
    busy: bool,
    actions: Vec<UiAuthorAction>,
    mode: UiAuthorMode,
    surface: UiAuthorSurface,
    preview: Option<LayoutPreview>,
    preview_awaits_viewport: bool,
    inspector_number_preview: Option<InspectorNumberPreview>,
    error: Option<String>,
    host_error: Option<String>,
    preset_keep_rect: bool,
    epoch: u64,
    inspector: UiInspectorProjection,
    input_actions: UiAuthorInputActions,
}

#[derive(Clone, Debug, PartialEq)]
/// 编辑开始时冻结的选择、作者修订及几何基线；提交时不能换成另一选择的租约。
pub struct UiInspectorLease {
    pub revision: u64,
    pub selected: UiNodeId,
    pub selected_nodes: Vec<UiNodeId>,
    pub geometry: Option<PreviewGeneration>,
}
impl State {
    fn paint_epochs(&self, kind: Kind) -> (u64, u64) {
        let canvas = match kind {
            Kind::Canvas => self.chrome.canvas_paint_epoch,
            Kind::Hierarchy | Kind::Palette => 0,
        };
        (self.epoch, canvas)
    }

    pub(super) fn author_target_generation(&self) -> u64 {
        self.author_target_generation
    }
    fn palette_parent(&self) -> Option<UiNodeId> {
        if self.surface != UiAuthorSurface::Layout || self.read_only || self.busy {
            return None;
        }
        // Every visible card shares the same target. Resolve parent links and slot
        // capacity once per author context, including when insertion is unavailable.
        if let Some((generation, parent)) = self.chrome.palette_parent_cache.get()
            && generation == self.author_target_generation
        {
            return parent;
        }
        let parent = self
            .document
            .as_ref()?
            .insertion_parent(self.selected, &self.resources.registry);
        self.chrome
            .palette_parent_cache
            .set(Some((self.author_target_generation, parent)));
        parent
    }
    pub(super) fn toolbar_save_enabled(&self) -> bool {
        !self.read_only && !self.busy && self.document.is_some()
    }

    pub(super) fn toolbar_activate(&mut self, index: usize) {
        AuthorView::activate_toolbar(self, index);
    }

    fn collect_platform(&mut self, mut frame: eui::UiFrame) {
        self.preview_input.platform
            .clipboard_requests
            .append(&mut frame.clipboard_requests);
        self.preview_input.platform
            .clipboard_reports
            .append(&mut frame.clipboard_reports);
        self.preview_input.platform.cursor_icon = frame.cursor_icon.or(self.preview_input.platform.cursor_icon);
        self.preview_input.platform.ime_position = frame.ime_position;
        if frame.mesh_changed {
            self.chrome.canvas_paint_epoch = self.chrome.canvas_paint_epoch.wrapping_add(1);
        }
    }
}

fn behavior_events(document: &LayoutDocument, target: Option<UiNodeId>) -> Vec<UiBehaviorEvent> {
    use cell_semantics::SemanticValue;
    let SemanticValue::List(events) = ui_editor::behavior::event_capabilities(document, target)
    else {
        return Vec::new();
    };
    let key = |name: &str| cell_semantics::SemanticName::new(name).expect("static event property");
    events
        .into_iter()
        .filter_map(|value| {
            let SemanticValue::Object(mut values) = value else {
                return None;
            };
            let SemanticValue::Text(host_event) = values.remove(&key("behavior.host_event"))?
            else {
                return None;
            };
            Some(UiBehaviorEvent {
                shared_source: document
                    .attachment
                    .as_ref()
                    .is_some_and(|a| a.inline_definition().is_none()),
                candidates: ui_editor::behavior::event_reuse_paths(document, &host_event, target),
                has_handler: ui_editor::behavior::event_handler_graph(
                    document,
                    &host_event,
                    target,
                )
                .is_some(),
                host_event,
                target,
                runtime_supported: matches!(
                    values.get(&key("behavior.runtime_supported")),
                    Some(SemanticValue::Bool(true))
                ),
                runtime_note: match values.remove(&key("behavior.runtime_note")) {
                    Some(SemanticValue::Text(note)) if !note.is_empty() => Some(note),
                    _ => None,
                },
                inputs: values
                    .remove(&key("behavior.inputs"))
                    .unwrap_or(SemanticValue::List(Vec::new())),
            })
        })
        .collect()
}
/// 同一作者文档的视图协调句柄，克隆时共享选择、临时交互和预览投影。
/// 已确认修改通过动作队列交给 Host；本类型不另建作品事务或历史。
#[derive(Clone)]
pub struct UiAuthorViews {
    state: Rc<RefCell<State>>,
}
impl Default for UiAuthorViews {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Hierarchy,
    Palette,
    Canvas,
}
/// 拖拽与线性重排共享的基线快照，用于校验拖动期间文档与视口是否保持一致。
#[derive(Clone, Debug, PartialEq)]
struct DragBaseline {
    node: UiNodeId,
    revision: u64,
    generation: PreviewGeneration,
    view_pan: Vec2,
    view_bounds: Rect,
    view_zoom: f32,
    view_size_mode: UiCanvasSizeMode,
    view_interaction_generation: u64,
    start: Vec2,
    bounds: Rect,
}

impl DragBaseline {
    fn new(
        node: UiNodeId,
        s: &State,
        generation: PreviewGeneration,
        start: Vec2,
        bounds: Rect,
    ) -> Self {
        Self {
            node,
            revision: s.revision,
            generation,
            view_pan: s.canvas.pan,
            view_bounds: s.canvas.bounds,
            view_zoom: s.canvas.zoom,
            view_size_mode: s.canvas.size_mode,
            view_interaction_generation: s.canvas.interaction_generation,
            start,
            bounds,
        }
    }

    fn matches_state(&self, s: &State) -> bool {
        s.surface == UiAuthorSurface::Layout
            && s.mode == UiAuthorMode::Design
            && !s.read_only
            && !s.busy
            && s.revision == self.revision
            && s.canvas.pan == self.view_pan
            && s.canvas.bounds == self.view_bounds
            && s.canvas.zoom == self.view_zoom
            && s.canvas.size_mode == self.view_size_mode
            && s.canvas.interaction_generation == self.view_interaction_generation
            && s.selected == Some(self.node)
            && s.preview
                .as_ref()
                .and_then(|p| p.geometry())
                .is_some_and(|g| g.generation == self.generation)
    }
}

/// 一次画布拖动的基线与候选 Slot；释放前仅用于临时预览，确认后生成一个编辑请求。
#[derive(Clone, Debug, PartialEq)]
struct Drag {
    base: DragBaseline,
    slot: StoredSlot,
    current: StoredSlot,
    resize: bool,
    resize_handle: Option<ResizeHandle>,
    duplicate: bool,
    duplicate_preview_nodes: Vec<(UiNodeId, UiNodeId)>,
    group: Vec<(UiNodeId, StoredSlot)>,
    group_current: Vec<(UiNodeId, StoredSlot)>,
    selection: Vec<UiNodeId>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MarqueeMode {
    Replace,
    Add,
    Toggle,
}

#[derive(Clone, Debug, PartialEq)]
struct MarqueeSelect {
    start_world: Vec2,
    current_world: Vec2,
    pointer_screen: Vec2,
    mode: MarqueeMode,
    contain_only: bool,
    scope_parent: Option<UiNodeId>,
    initial_selection: Vec<UiNodeId>,
    initial_primary: Option<UiNodeId>,
    active: bool,
}

impl MarqueeSelect {
    fn world_rect(&self) -> Rect {
        Rect::from_min_max(
            Vec2::new(
                self.start_world.x.min(self.current_world.x),
                self.start_world.y.min(self.current_world.y),
            ),
            Vec2::new(
                self.start_world.x.max(self.current_world.x),
                self.start_world.y.max(self.current_world.y),
            ),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CanvasContextAction {
    Clone(UiNodeId),
    ToggleVisible { visible: bool },
    MoveUp(UiNodeId),
    MoveDown(UiNodeId),
    BringToFront(UiNodeId),
    SendToBack(UiNodeId),
    Align(UiAlignOp),
    Delete,
    FitCanvas,
    ResetZoom,
    ToggleLayoutBounds,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CanvasContextItem {
    pub(super) label: String,
    pub(super) action: CanvasContextAction,
    pub(super) enabled: bool,
    pub(super) danger: bool,
    pub(super) separator_before: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct CanvasContextMenu {
    pub(super) anchor: Vec2,
    pub(super) items: Vec<CanvasContextItem>,
    pub(super) hovered_index: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ZoomBarButton {
    ZoomOut,
    ResetZoom,
    ZoomIn,
    FitCanvas,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct InlineTextEdit {
    pub(super) node: UiNodeId,
    pub(super) revision: u64,
    pub(super) original: String,
    pub(super) draft: String,
    pub(super) cursor: usize,
    pub(super) select_all: bool,
    pub(super) preedit: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LinearReorderAxis {
    Vertical,
    Horizontal,
}

/// `VBox` / `HBox` 直接子节点在画布上的拖拽排序草稿；释放前仅绘制预览与插入指示线，确认后产出单笔 `Reorder`。
#[derive(Clone, Debug, PartialEq)]
struct LinearReorderDrag {
    base: DragBaseline,
    parent: UiNodeId,
    axis: LinearReorderAxis,
    original_index: usize,
    target_index: usize,
    current: Vec2,
    parent_bounds: Rect,
    indicator_line: Option<(Vec2, Vec2)>,
    can_drop: bool,
    active: bool,
}

/// 画布的互斥模态交互状态，保证同一时刻最多只有一种活动交互。
#[derive(Clone, Debug, Default, PartialEq)]
enum CanvasInteraction {
    #[default]
    None,
    Drag(Drag),
    ReorderDrag(LinearReorderDrag),
    Marquee(MarqueeSelect),
    ContextMenu(CanvasContextMenu),
    InlineTextEdit(InlineTextEdit),
    PanDrag(Vec2),
}

impl CanvasInteraction {
    fn drag(&self) -> Option<&Drag> {
        match self {
            Self::Drag(d) => Some(d),
            _ => None,
        }
    }

    fn drag_mut(&mut self) -> Option<&mut Drag> {
        match self {
            Self::Drag(d) => Some(d),
            _ => None,
        }
    }

    fn take_drag(&mut self) -> Option<Drag> {
        if matches!(self, Self::Drag(_)) {
            match std::mem::take(self) {
                Self::Drag(d) => Some(d),
                _ => None,
            }
        } else {
            None
        }
    }

    fn reorder_drag(&self) -> Option<&LinearReorderDrag> {
        match self {
            Self::ReorderDrag(d) => Some(d),
            _ => None,
        }
    }

    fn reorder_drag_mut(&mut self) -> Option<&mut LinearReorderDrag> {
        match self {
            Self::ReorderDrag(d) => Some(d),
            _ => None,
        }
    }

    fn take_reorder_drag(&mut self) -> Option<LinearReorderDrag> {
        if matches!(self, Self::ReorderDrag(_)) {
            match std::mem::take(self) {
                Self::ReorderDrag(d) => Some(d),
                _ => None,
            }
        } else {
            None
        }
    }

    fn marquee(&self) -> Option<&MarqueeSelect> {
        match self {
            Self::Marquee(m) => Some(m),
            _ => None,
        }
    }

    fn marquee_mut(&mut self) -> Option<&mut MarqueeSelect> {
        match self {
            Self::Marquee(m) => Some(m),
            _ => None,
        }
    }

    fn take_marquee(&mut self) -> Option<MarqueeSelect> {
        if matches!(self, Self::Marquee(_)) {
            match std::mem::take(self) {
                Self::Marquee(m) => Some(m),
                _ => None,
            }
        } else {
            None
        }
    }

    fn context_menu(&self) -> Option<&CanvasContextMenu> {
        match self {
            Self::ContextMenu(m) => Some(m),
            _ => None,
        }
    }

    fn context_menu_mut(&mut self) -> Option<&mut CanvasContextMenu> {
        match self {
            Self::ContextMenu(m) => Some(m),
            _ => None,
        }
    }

    fn inline_text_edit(&self) -> Option<&InlineTextEdit> {
        match self {
            Self::InlineTextEdit(e) => Some(e),
            _ => None,
        }
    }

    fn inline_text_edit_mut(&mut self) -> Option<&mut InlineTextEdit> {
        match self {
            Self::InlineTextEdit(e) => Some(e),
            _ => None,
        }
    }

    fn take_inline_text_edit(&mut self) -> Option<InlineTextEdit> {
        if matches!(self, Self::InlineTextEdit(_)) {
            match std::mem::take(self) {
                Self::InlineTextEdit(e) => Some(e),
                _ => None,
            }
        } else {
            None
        }
    }

    fn pan_drag(&self) -> Option<Vec2> {
        match self {
            Self::PanDrag(p) => Some(*p),
            _ => None,
        }
    }

    fn pan_drag_mut(&mut self) -> Option<&mut Vec2> {
        match self {
            Self::PanDrag(p) => Some(p),
            _ => None,
        }
    }

    fn clear(&mut self) {
        *self = Self::None;
    }
}

/// 挂载到 EUI 的单个作者视图控件；共享文档展示状态，独立持有局部输入与绘制缓存。
struct AuthorView {
    id: WidgetId,
    bounds: Rect,
    kind: Kind,
    state: Rc<RefCell<State>>,
    interaction: CanvasInteraction,
    last_primary_click: Option<(UiNodeId, Vec2, std::time::Instant)>,
    last_ruler_corner_click: Option<std::time::Instant>,
    palette_controls: Option<UiWidgetPalette>,
    scroll: f32,
    keyboard_row: usize,
    keyboard_revision: Option<u64>,
    hierarchy_anchor: Option<UiNodeId>,
    transient: Option<LayoutPreview>,
    transient_revision: Option<u64>,
    painted_epochs: (u64, u64),
    local_dirty: bool,
    layout_hover_point: Option<Vec2>,
    hovered_node: Option<UiNodeId>,
    hovered_resize_handle: Option<ResizeHandle>,
    hovered_align_op: Option<UiAlignOp>,
    hovered_zoom_button: Option<ZoomBarButton>,
    space_pan_held: bool,
    alt_measure_held: bool,
    suppress_next_escape_parent: bool,
    guides: Vec<AlignmentGuide>,
}

mod canvas_events;
mod canvas_geometry;
mod canvas_inline_edit;
mod canvas_menus;
mod canvas_overlays;
mod canvas_style;
mod command_lowering;
mod views_controls;
mod views_sync;
mod widget_impl;

use canvas_geometry::*;
use canvas_inline_edit::*;
use canvas_style::CanvasStyle;
use command_lowering::*;

pub(crate) use canvas_geometry::author_widget_icon;

#[cfg(test)]
mod tests;
