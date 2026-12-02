//! UI 作者视图投影；作品事务通过宿主的统一 Project Command 路径执行。
#[allow(unused_imports)]
use ui_editor::layout_document::{EuiSlotExt, IntoStoredSlot};
mod inspector_projection;
#[cfg(test)]
mod plot_binding_tests;
mod plot_bindings;
use inspector_projection::UiInspectorProjection;
pub use inspector_projection::{UiInspectorChange, UiInspectorCursor, UiInspectorFrame};
#[path = "author_view/preview_semantics.rs"]
pub(super) mod preview_semantics;
#[path = "ui_widget_palette.rs"]
mod widget_palette;
use widget_palette::UiWidgetPalette;

use crate::author_preview::{
    LayoutPreview, PreviewGeneration, PreviewGeometry, PreviewNodeGeometry,
};
use crate::inspector_schema::{UiInspectorFieldSpec, project_inspector_fields_with_registry};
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

#[allow(dead_code)]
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
pub(super) struct State {
    plot_draft: Option<ui_editor::plot_authoring::PlotBindingDraft>,
    plot_catalog: Option<(u64, Arc<ui_editor::plot_authoring::PlotFunctionCatalog>)>,
    plot_catalog_error: Option<String>,
    document: Option<Arc<LayoutDocument>>,
    revision: u64,
    author_cursor: Option<cell_project::ProjectEditCursor>,
    author_target_generation: u64,
    palette_parent_cache: Cell<Option<(u64, Option<UiNodeId>)>>,
    selected: Option<UiNodeId>,
    selected_nodes: Vec<UiNodeId>,
    read_only: bool,
    busy: bool,
    actions: Vec<UiAuthorAction>,
    mode: UiAuthorMode,
    surface: UiAuthorSurface,
    preview: Option<LayoutPreview>,
    preview_awaits_viewport: bool,
    registry: WidgetFactoryRegistry,
    theme: eui::Theme,
    theme_signature: String,
    viewport: Vec2,
    canvas_size_mode: UiCanvasSizeMode,
    show_layout_bounds: bool,
    canvas_wheel_routed: bool,
    pan: Vec2,
    pan_inertia: math::PanInertia,
    zoom: f32,
    canvas_interaction_generation: u64,
    error: Option<String>,
    host_error: Option<String>,
    preset_keep_rect: bool,
    palette: Vec<String>,
    epoch: u64,
    canvas_paint_epoch: u64,
    view_ids: Vec<WidgetId>,
    inspector_title_widget: Option<WidgetId>,
    inspector: UiInspectorProjection,
    preview_pointer: Option<eui::PointerState>,
    preview_modifiers: eui::UiModifiers,
    preview_focused: bool,
    preview_host_window_focused: bool,
    platform: eui::UiFrame,
    input_actions: UiAuthorInputActions,
    completions: Vec<eui::ClipboardCompletion>,
    canvas_origin: Vec2,
    canvas_bounds: Rect,
    canvas_viewport_known: bool,
    font: eui::SharedFontAtlas,
    images: eui::SharedImageAtlas,
}

#[derive(Clone)]
/// 属性面板的只读选择快照；同时携带字段、事件、可编辑状态和诊断。
pub struct UiInspectorSnapshot {
    pub root: UiNodeId,
    pub revision: u64,
    pub selected: UiNodeId,
    pub selected_nodes: Vec<UiNodeId>,
    pub fields: Vec<UiInspectorFieldSpec>,
    pub events: Vec<UiBehaviorEvent>,
    pub geometry: Option<PreviewGeneration>,
    pub editable: bool,
    /// 宿主命令仍在等待结果；状态文字不代表失败回执。
    pub busy: bool,
    pub error: Option<String>,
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
            Kind::Canvas => self.canvas_paint_epoch,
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
        if let Some((generation, parent)) = self.palette_parent_cache.get()
            && generation == self.author_target_generation
        {
            return parent;
        }
        let parent = self
            .document
            .as_ref()?
            .insertion_parent(self.selected, &self.registry);
        self.palette_parent_cache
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
        self.platform
            .clipboard_requests
            .append(&mut frame.clipboard_requests);
        self.platform
            .clipboard_reports
            .append(&mut frame.clipboard_reports);
        self.platform.cursor_icon = frame.cursor_icon.or(self.platform.cursor_icon);
        self.platform.ime_position = frame.ime_position;
        if frame.mesh_changed {
            self.canvas_paint_epoch = self.canvas_paint_epoch.wrapping_add(1);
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
impl UiAuthorViews {
    pub fn preview_label_text(&self, target: UiNodeId) -> Option<String> {
        let state = self.state.borrow();
        let node = state.document.as_ref()?.nodes.get(&target)?;
        let preview = state.preview.as_ref()?;
        let widget = preview.build_output().id(&node.name)?;
        preview.scene().with_widget(widget, |w| {
            w.as_any()
                .downcast_ref::<eui::Label>()
                .unwrap()
                .text()
                .to_string()
        })
    }
    pub fn new() -> Self {
        let registry = ui_editor::layout_document::author_registry();
        let palette = ui_editor::layout_document::author_widget_tags(&registry);
        Self {
            state: Rc::new(RefCell::new(State {
                plot_draft: None,
                plot_catalog: None,
                plot_catalog_error: None,
                document: None,
                author_cursor: None,
                revision: 0,
                author_target_generation: 0,
                palette_parent_cache: Cell::new(None),
                selected: None,
                selected_nodes: vec![],
                read_only: false,
                busy: false,
                actions: vec![],
                mode: UiAuthorMode::Design,
                surface: UiAuthorSurface::Layout,
                preview: None,
                preview_awaits_viewport: false,
                registry,
                theme: eui::Theme::default(),
                theme_signature: format!("{:?}", eui::Theme::default()),
                viewport: Vec2::new(800., 600.),
                canvas_size_mode: UiCanvasSizeMode::Fullscreen,
                show_layout_bounds: false,
                canvas_wheel_routed: false,
                pan: canvas_ruler_offset(UiAuthorMode::Design),
                pan_inertia: math::PanInertia::default(),
                zoom: 1.,
                canvas_interaction_generation: 0,
                error: None,
                host_error: None,
                preset_keep_rect: true,
                palette,
                epoch: 1,
                canvas_paint_epoch: 0,
                view_ids: vec![],
                inspector_title_widget: None,
                inspector: UiInspectorProjection::default(),
                preview_pointer: None,
                preview_modifiers: eui::UiModifiers::default(),
                preview_focused: false,
                preview_host_window_focused: false,
                platform: eui::UiFrame::default(),
                input_actions: UiAuthorInputActions::default(),
                completions: vec![],
                canvas_origin: Vec2::ZERO,
                canvas_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
                canvas_viewport_known: false,
                font: Rc::new(RefCell::new(eui::FontAtlas::default())),
                images: Rc::new(RefCell::new(eui::UiTextureAtlas::default())),
            })),
        }
    }
    pub fn canvas_widget(&self) -> eui::WidgetRef {
        Box::new(AuthorView::new(Kind::Canvas, self.state.clone()))
    }

    pub fn mode(&self) -> UiAuthorMode {
        self.state.borrow().mode
    }

    pub fn surface(&self) -> UiAuthorSurface {
        self.state.borrow().surface
    }

    /// 与 Design/Preview 正交的作者表面导航，不确认或取消已发送的 Project 请求。
    pub fn set_surface(&self, surface: UiAuthorSurface) -> bool {
        let mut state = self.state.borrow_mut();
        if state.surface == surface {
            return false;
        }
        state.surface = surface;
        state.set_inspector_draft(&[]);
        state.inspector.structure();
        state.author_target_generation = state.author_target_generation.wrapping_add(1);
        state.canvas_interaction_generation = state.canvas_interaction_generation.wrapping_add(1);
        state.pan_inertia.cancel();
        AuthorView::clear_preview_interaction(&mut state);
        state.epoch = state.epoch.wrapping_add(1);
        true
    }

    /// 仅退役画布 Draft 和预览交互，保留已确认的动作队列。
    pub fn cancel_canvas_drafts(&self, scene: &mut eui::UiScene) {
        self.state.borrow_mut().set_inspector_draft(&[]);
        let ids = self.state.borrow().view_ids.clone();
        for id in ids {
            scene.with_widget_mut_preserving_structure(id, |widget| {
                if let Some(view) = widget.as_any_mut().downcast_mut::<AuthorView>()
                    && Rc::ptr_eq(&view.state, &self.state)
                    && matches!(view.kind, Kind::Canvas)
                {
                    view.drag = None;
                    view.clear_transient();
                    view.local_dirty = true;
                }
            });
        }
    }

    pub fn request_event_handler(&self, intent: UiEventHandlerIntent) -> Result<bool, String> {
        let mut state = self.state.borrow_mut();
        let document = state.document.as_ref().ok_or("UI 作者文档未加载")?;
        if state.surface != UiAuthorSurface::Layout || state.mode != UiAuthorMode::Design {
            return Err("当前界面不可创建处理逻辑".into());
        }
        if document.root != intent.root
            || state.revision != intent.revision
            || state.selected.unwrap_or(document.root) != intent.target.unwrap_or(document.root)
            || state.selected_nodes.len() > 1
        {
            return Err("事件入口的原目标或作者版本已变化".into());
        }
        let event = behavior_events(document, intent.target)
            .into_iter()
            .find(|event| event.host_event == intent.host_event)
            .ok_or("目标不支持该事件")?;
        if (intent.action != UiEventHandlerAction::Ensure
            || !event.has_handler && !event.shared_source)
            && (state.read_only || state.busy)
        {
            return Err("当前界面不可创建处理逻辑".into());
        }
        if !event.has_handler && !event.runtime_supported {
            return Err(event
                .runtime_note
                .unwrap_or_else(|| "事件安全宿主尚未接通".into()));
        }
        state
            .actions
            .push(UiAuthorAction::EnsureEventHandler(intent));
        Ok(true)
    }

    pub fn is_design_mode(&self) -> bool {
        self.mode() == UiAuthorMode::Design
    }

    /// 通过现有生命周期切换此文档的呈现模式。
    /// 模式切换属于视图操作，作者文档只读或繁忙时也可执行。
    /// Host 调用本入口前必须校验捕获的 TitleBar 目标。
    pub fn activate_titlebar_mode(&self, mode: UiAuthorMode) -> bool {
        self.state.borrow_mut().toolbar_activate(match mode {
            UiAuthorMode::Design => 0,
            UiAuthorMode::Preview => 1,
        });
        true
    }

    pub fn toolbar_state(&self) -> UiAuthorToolbarState {
        let state = self.state.borrow();
        UiAuthorToolbarState {
            save_enabled: state.toolbar_save_enabled(),
            show_layout_bounds: state.show_layout_bounds,
            canvas_size_label: match state.canvas_size_mode {
                UiCanvasSizeMode::Fullscreen => "全屏 ▾".into(),
                UiCanvasSizeMode::Fixed { width, height } => format!("{width}×{height} ▾"),
            },
        }
    }

    pub fn toggle_layout_bounds(&self) {
        let mut state = self.state.borrow_mut();
        state.show_layout_bounds = !state.show_layout_bounds;
        state.epoch = state.epoch.wrapping_add(1);
    }

    pub fn canvas_size_mode(&self) -> UiCanvasSizeMode {
        self.state.borrow().canvas_size_mode
    }

    pub fn zoom_factor(&self) -> f32 {
        self.state.borrow().zoom
    }

    /// 设置绝对缩放比例，保持画布中心对应的文档位置不动。
    /// 无效比例直接拒绝，不改变作品或视图状态。
    pub fn set_zoom_factor(&self, zoom: f32) -> bool {
        if !zoom.is_finite() || !(0.1..=8.0).contains(&zoom) {
            return false;
        }
        let mut state = self.state.borrow_mut();
        set_view_zoom(&mut state, zoom);
        true
    }

    /// 将宿主尺寸的根或选定的固定查看框适配到可见区域，不修改作品。
    pub fn fit_canvas(&self) -> bool {
        let mut state = self.state.borrow_mut();
        // 标尺覆盖设计画布的顶部和左侧；在剩余客户区内适配并居中，
        // 使用与渲染一致的局部平移。
        let inset = canvas_ruler_offset(state.mode);
        let available =
            Vec2::new(state.canvas_bounds.width(), state.canvas_bounds.height()) - inset;
        if available.x <= 0.
            || available.y <= 0.
            || state.viewport.x <= 0.
            || state.viewport.y <= 0.
        {
            return false;
        }
        let margin = if state.canvas_size_mode == UiCanvasSizeMode::Fullscreen {
            0.
        } else {
            24.
        };
        // 尺寸为正但极小的客户区可能容不下常规留边。
        let zoom = ((available.x - margin * 2.).max(available.x.min(1.)) / state.viewport.x)
            .min((available.y - margin * 2.).max(available.y.min(1.)) / state.viewport.y)
            .min(8.);
        state.zoom = zoom;
        state.canvas_interaction_generation = state.canvas_interaction_generation.wrapping_add(1);
        state.pan = inset + (available - state.viewport * zoom) * 0.5;
        state.pan_inertia.cancel();
        AuthorView::clear_preview_interaction(&mut state);
        state.epoch = state.epoch.wrapping_add(1);
        true
    }

    /// Host 激活动作前重新校验捕获的文档目标。
    /// 保存仍排队原工具使用的同一种绑定修订的作者动作。
    pub fn activate_titlebar_action(&self, action: UiAuthorToolbarAction) -> bool {
        let mut state = self.state.borrow_mut();
        if action == UiAuthorToolbarAction::Save && !state.toolbar_save_enabled() {
            return false;
        }
        state.toolbar_activate(match action {
            UiAuthorToolbarAction::Save => 2,
            UiAuthorToolbarAction::ZoomOut => 3,
            UiAuthorToolbarAction::ZoomIn => 4,
            UiAuthorToolbarAction::CycleCanvasSize => 5,
        });
        true
    }

    pub fn inspector_snapshot(&self) -> Option<UiInspectorSnapshot> {
        let s = self.state.borrow();
        let document = s.document.as_ref()?;
        let selected = s.selected?;
        document.nodes.get(&selected)?;
        Some(UiInspectorSnapshot {
            root: document.root,
            revision: s.revision,
            selected,
            selected_nodes: s.selected_nodes.clone(),
            fields: state_inspector_fields(&s),
            events: if s.selected_nodes.len() > 1 || s.surface != UiAuthorSurface::Layout {
                Vec::new()
            } else {
                behavior_events(document, (selected != document.root).then_some(selected))
            },
            geometry: s
                .preview
                .as_ref()
                .and_then(|preview| preview.geometry())
                .map(|g| g.generation),
            editable: s.surface == UiAuthorSurface::Layout
                && s.mode == UiAuthorMode::Design
                && !s.read_only
                && !s.busy,
            busy: s.busy,
            error: s.host_error.as_ref().or(s.error.as_ref()).cloned(),
        })
    }

    pub fn set_inspector_title_widget(&self, id: Option<WidgetId>) {
        self.state.borrow_mut().inspector_title_widget = id;
    }

    /// 来自 App 当前 Project 查询租约的只读投影。
    pub fn set_plot_function_catalog(
        &self,
        revision: u64,
        token: u64,
        catalog: Arc<ui_editor::plot_authoring::PlotFunctionCatalog>,
    ) -> bool {
        let mut state = self.state.borrow_mut();
        if state.revision != revision
            || state.selected != Some(catalog.target)
            || !state
                .document
                .as_ref()
                .and_then(|d| d.attachment.as_ref())
                .is_some_and(|a| {
                    a.slot_id == catalog.behavior_slot
                        && a.source.definition_id() == catalog.definition
                })
        {
            return false;
        }
        if state
            .plot_catalog
            .as_ref()
            .is_some_and(|(old, value)| *old == token && **value == *catalog)
        {
            return true;
        }
        state.inspector.structure();
        state.plot_catalog = Some((token, catalog));
        state.plot_catalog_error = None;
        state.plot_draft = None;
        state.epoch = state.epoch.wrapping_add(1);
        true
    }
    pub fn clear_plot_function_catalog(&self) {
        let mut state = self.state.borrow_mut();
        let catalog = state.plot_catalog.take();
        let error = state.plot_catalog_error.take();
        if catalog.is_some() || error.is_some() {
            state.inspector.structure();
            state.plot_draft = None;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    pub fn has_plot_function_catalog(&self, token: u64) -> bool {
        let state = self.state.borrow();
        state
            .plot_catalog
            .as_ref()
            .is_some_and(|(current, catalog)| {
                *current == token && state.selected == Some(catalog.target)
            })
    }
    pub fn set_plot_catalog_error(&self, error: String) {
        let mut state = self.state.borrow_mut();
        if state.plot_catalog_error.as_ref() != Some(&error) {
            state.inspector.structure();
            state.plot_catalog = None;
            state.plot_draft = None;
            state.plot_catalog_error = Some(error);
            state.epoch = state.epoch.wrapping_add(1);
        }
    }

    pub fn submit_inspector_field(
        &self,
        lease: UiInspectorLease,
        field_key: &str,
        value: &str,
    ) -> Result<bool, String> {
        let mut s = self.state.borrow_mut();
        if s.revision != lease.revision
            || s.selected != Some(lease.selected)
            || s.selected_nodes != lease.selected_nodes
            || s.surface != UiAuthorSurface::Layout
            || s.mode != UiAuthorMode::Design
            || s.read_only
            || s.busy
            || s.inspector_field(field_key, false).is_none()
        {
            return Ok(false);
        }
        let action = match field_key {
            key if key.starts_with("plot.") => {
                let action = plot_bindings::submit(&mut s, key, value)?;
                s.inspector.structure();
                if let Some(action) = action {
                    s.actions.push(action);
                }
                return Ok(true);
            }
            "anchor.preset_mode" => {
                s.preset_keep_rect = !s.preset_keep_rect;
                s.inspector
                    .record(UiInspectorChange::Fields(vec!["anchor.preset_mode".into()]));
                s.epoch = s.epoch.wrapping_add(1);
                return Ok(true);
            }
            "widget.parent" => Some(reparent_command(&s, value)?),
            "anchor.preset" | "slot.width_unit" | "slot.height_unit" => {
                let label = match field_key {
                    "anchor.preset" => "锚点预设",
                    "slot.width_unit" => "宽度单位",
                    _ => "高度单位",
                };
                let edits = lower_layout_tool(&s, label, value, lease.geometry)?;
                Some(UiAuthorAction::SetSlots {
                    edits,
                    revision: s.revision,
                    generation: lease.geometry,
                })
            }
            "widget.name"
            | "widget.text"
            | "widget.visible"
            | "container.cell_size"
            | "container.columns" => {
                let label = match field_key {
                    "widget.name" => "名称",
                    "widget.text" => "文本",
                    "widget.visible" => "可见",
                    "container.cell_size" => "单元尺寸",
                    _ => "容器列数",
                };
                let (property, value) = property_edit(label, value)
                    .ok_or_else(|| "字段格式无效；原值未变".to_owned())?;
                Some(UiAuthorAction::SetProperty {
                    node: lease.selected,
                    revision: s.revision,
                    property,
                    value,
                })
            }
            key if key.starts_with("attribute.") => Some(UiAuthorAction::SetProperties {
                edits: attribute_edits(&s, key, Some(value))?,
                revision: s.revision,
            }),
            key if key.starts_with("slot.") => {
                let slot_key = key.strip_prefix("slot.").unwrap();
                let doc = s.document.as_ref().ok_or("未打开 UI 文档")?;
                let edits = s
                    .selected_nodes
                    .iter()
                    .map(|node| {
                        let slot = doc.layout(*node)?;
                        Some((
                            *node,
                            ui_editor::slot_inspector::parse_slot_field(*slot, slot_key, value)?,
                        ))
                    })
                    .collect::<Option<Vec<_>>>()
                    .filter(|edits| !edits.is_empty())
                    .ok_or_else(|| "字段格式或布局数值无效；所有选中项均保持原值".to_owned())?;
                Some(UiAuthorAction::SetSlots {
                    edits,
                    revision: s.revision,
                    generation: None,
                })
            }
            _ => return Ok(false),
        };
        if let Some(action) = action {
            s.actions.push(action);
            s.epoch = s.epoch.wrapping_add(1);
        }
        Ok(true)
    }

    pub fn reset_inspector_attribute(
        &self,
        lease: UiInspectorLease,
        key: &str,
    ) -> Result<bool, String> {
        let mut state = self.state.borrow_mut();
        if state.revision != lease.revision
            || state.selected != Some(lease.selected)
            || state.selected_nodes != lease.selected_nodes
            || state.surface != UiAuthorSurface::Layout
            || state.mode != UiAuthorMode::Design
            || state.read_only
            || state.busy
        {
            return Ok(false);
        }
        let edits = attribute_edits(&state, key, None)?;
        let revision = state.revision;
        state
            .actions
            .push(UiAuthorAction::SetProperties { edits, revision });
        state.epoch = state.epoch.wrapping_add(1);
        Ok(true)
    }

    pub fn set_theme(&self, theme: eui::Theme) -> Result<bool, String> {
        let signature = format!("{theme:?}");
        let mut state = self.state.borrow_mut();
        if state.theme_signature == signature {
            return Ok(false);
        }
        theme.validate().map_err(|error| error.to_string())?;
        if let Some(preview) = &mut state.preview {
            preview
                .set_theme(theme)
                .map_err(|error| error.to_string())?;
        }
        state.theme = theme;
        state.theme_signature = signature;
        state.epoch = state.epoch.wrapping_add(1);
        Ok(true)
    }

    /// 观察真实 Host 激活状态，不主动激活操作系统窗口。
    pub fn set_preview_host_window_focused(&self, focused: bool) {
        let mut state = self.state.borrow_mut();
        if state.preview_host_window_focused != focused {
            state.preview_host_window_focused = focused;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }

    pub fn observe_preview_automation(
        &self,
    ) -> Result<
        crate::author_preview::automation::PreviewAutomationObservation,
        eui::layout::LayoutError,
    > {
        let state = self.state.borrow();
        if state.document.is_none() {
            return Err(eui::layout::LayoutError::new(
                "preview",
                "no author document",
            ));
        }
        if state.error.is_some() || state.host_error.is_some() {
            return Err(eui::layout::LayoutError::new(
                "preview",
                "preview has errors",
            ));
        }
        let preview = state
            .preview
            .as_ref()
            .ok_or_else(|| eui::layout::LayoutError::new("preview", "preview unavailable"))?;
        if !preview
            .geometry()
            .is_some_and(|geometry| geometry.document_revision == state.revision)
        {
            return Err(eui::layout::LayoutError::new(
                "preview",
                "preview revision unavailable",
            ));
        }
        preview.observe_automation()
    }

    /// 画布裁剪范围，以及局部平移和绝对逻辑缩放比例。
    pub fn preview_canvas_transform(&self) -> (Rect, Vec2, f32) {
        let state = self.state.borrow();
        (state.canvas_bounds, state.pan, state.zoom)
    }

    pub fn perform_preview_automation(
        &self,
        target: &crate::author_preview::automation::PreviewAutomationTarget,
        action: eui::SemanticsAction,
        host_window_focused: bool,
    ) -> Result<(), eui::layout::LayoutError> {
        let mut state = self.state.borrow_mut();
        if state.surface != UiAuthorSurface::Layout
            || state.mode != UiAuthorMode::Preview
            || state.document.is_none()
            || state.canvas_bounds.width() <= 0.0
            || state.canvas_bounds.height() <= 0.0
        {
            return Err(eui::layout::LayoutError::new(
                "preview",
                "requires Preview mode and an author document",
            ));
        }
        if state.error.is_some() || state.host_error.is_some() {
            return Err(eui::layout::LayoutError::new(
                "preview",
                "preview has errors",
            ));
        }
        if !state
            .preview
            .as_ref()
            .and_then(|preview| preview.geometry())
            .is_some_and(|geometry| geometry.document_revision == state.revision)
        {
            return Err(eui::layout::LayoutError::new(
                "preview",
                "preview revision unavailable",
            ));
        }
        let transfers_focus = action != eui::SemanticsAction::ScrollIntoView;
        let frame = state
            .preview
            .as_mut()
            .ok_or_else(|| eui::layout::LayoutError::new("preview", "preview unavailable"))?
            .perform_automation_with_host_focus(target, action, host_window_focused)?;
        state.preview_host_window_focused = host_window_focused;
        if transfers_focus {
            state.preview_focused = true;
        }
        state.collect_platform(frame);
        state.epoch = state.epoch.wrapping_add(1);
        Ok(())
    }

    pub fn canvas_widget_id(&self, scene: &eui::UiScene) -> Option<WidgetId> {
        self.state.borrow().view_ids.iter().copied().find(|id| {
            scene
                .with_widget(*id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<AuthorView>()
                        .is_some_and(|view| matches!(view.kind, Kind::Canvas))
                })
                .unwrap_or(false)
        })
    }

    /// 仅观察画布局部交互状态；获得焦点的 Inspector 文字由 UiInspectorRows 检查，
    /// 已确认的 Project 动作不计为 Draft。
    pub fn has_unconfirmed_canvas_draft(&self, scene: &eui::UiScene) -> bool {
        self.state.borrow().view_ids.iter().any(|id| {
            scene
                .with_widget(*id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<AuthorView>()
                        .is_some_and(|view| {
                            Rc::ptr_eq(&view.state, &self.state)
                                && matches!(view.kind, Kind::Canvas)
                                && (view.drag.is_some() || view.transient.is_some())
                        })
                })
                .unwrap_or(false)
        })
    }

    /// 活跃的临时作者交互优先于空闲选择命令。
    pub fn has_active_edit(&self, scene: &eui::UiScene) -> bool {
        if scene.focused_widget().is_some_and(|id| {
            scene
                .with_widget(id, |widget| widget.as_any().is::<eui::TextInput>())
                .unwrap_or(false)
        }) {
            return true;
        }
        self.state.borrow().view_ids.iter().any(|id| {
            scene
                .with_widget(*id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<AuthorView>()
                        .is_some_and(|view| view.drag.is_some())
                })
                .unwrap_or(false)
        })
    }

    pub fn begin_rename(&self, scene: &mut eui::UiScene) -> bool {
        let declared_title = {
            let state = self.state.borrow();
            if state.surface != UiAuthorSurface::Layout
                || state.mode != UiAuthorMode::Design
                || state.read_only
                || state.busy
                || state.selected_nodes.len() != 1
            {
                return false;
            }
            state.inspector_title_widget
        };
        if let Some(id) = declared_title
            && scene
                .with_widget_mut_preserving_structure(id, |widget| {
                    let input = widget.as_any_mut().downcast_mut::<eui::TextInput>()?;
                    if input.bounds().width() <= 0. || input.bounds().height() <= 0. {
                        return None;
                    }
                    input.select_all();
                    Some(())
                })
                .flatten()
                .is_some()
        {
            scene.request_focus(id);
            return true;
        }
        false
    }

    pub fn set_input_actions(&self, actions: UiAuthorInputActions) {
        let mut state = self.state.borrow_mut();
        if state.input_actions != actions {
            state.input_actions = actions;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }

    /// 判断屏幕坐标中的点是否位于设计画布内。
    pub fn canvas_point_available(&self, point: Vec2) -> bool {
        let s = self.state.borrow();
        s.surface == UiAuthorSurface::Layout
            && s.mode == UiAuthorMode::Design
            && canvas_content_contains(s.canvas_bounds, point)
    }

    /// 围绕屏幕指针位置执行捏合缩放，保持其对应文档位置不变。
    pub fn zoom_canvas_at(&self, point: Vec2, factor: f32) -> bool {
        if !factor.is_finite() || factor <= 0.0 {
            return false;
        }
        let mut s = self.state.borrow_mut();
        if s.surface != UiAuthorSurface::Layout
            || s.mode != UiAuthorMode::Design
            || !canvas_content_contains(s.canvas_bounds, point)
        {
            return false;
        }
        let old_zoom = s.zoom;
        let new_zoom = (old_zoom * factor).clamp(old_zoom.min(0.1), 8.0);
        if new_zoom == old_zoom {
            return false;
        }
        let local = point - s.canvas_origin;
        let document_point = (local - s.pan) / old_zoom;
        s.zoom = new_zoom;
        s.pan = local - document_point * new_zoom;
        s.pan_inertia.cancel();
        s.epoch = s.epoch.wrapping_add(1);
        true
    }

    /// 当前输入帧已由 Host 路由滚动，画布跳过对应的通用 Wheel 回退。
    pub fn set_canvas_wheel_routed(&self, routed: bool) {
        self.state.borrow_mut().canvas_wheel_routed = routed;
    }

    pub fn pan_canvas_by(&self, delta: Vec2) -> bool {
        if delta == Vec2::ZERO || !delta.x.is_finite() || !delta.y.is_finite() {
            return false;
        }
        let mut state = self.state.borrow_mut();
        state.pan += delta;
        state.pan_inertia.push(delta, 1. / 60.);
        state.epoch = state.epoch.wrapping_add(1);
        true
    }

    /// 推进设计画布松手后的惯性运动，返回是否仍需下一帧。
    pub fn tick_pan_inertia(&self, delta_seconds: f32) -> bool {
        let mut s = self.state.borrow_mut();
        if s.surface != UiAuthorSurface::Layout || s.mode != UiAuthorMode::Design {
            s.pan_inertia.cancel();
            return false;
        }
        let delta = s.pan_inertia.advance(delta_seconds);
        if delta == Vec2::ZERO {
            return s.pan_inertia.is_active();
        }
        s.pan += delta;
        s.epoch = s.epoch.wrapping_add(1);
        true
    }

    pub fn pan_inertia_active(&self) -> bool {
        self.state.borrow().pan_inertia.is_active()
    }

    pub fn rebind_sidebars(&self, scene: &mut eui::UiScene, ids: &[WidgetId]) {
        let focused = scene.focused_widget();
        for id in ids {
            let rebind = scene
                .with_widget(*id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<AuthorView>()
                        .is_some_and(|view| {
                            !matches!(view.kind, Kind::Canvas)
                                && !Rc::ptr_eq(&view.state, &self.state)
                        })
                })
                .unwrap_or(false);
            if !rebind {
                continue;
            }
            let focus_owner = scene
                .with_widget_mut(*id, |widget| {
                    let Some(view) = widget.as_any_mut().downcast_mut::<AuthorView>() else {
                        return false;
                    };
                    if matches!(view.kind, Kind::Canvas) || Rc::ptr_eq(&view.state, &self.state) {
                        return false;
                    }
                    let focus_owner = view
                        .palette_controls
                        .as_ref()
                        .is_some_and(|palette| focused == Some(palette.input_id()));
                    view.state.borrow_mut().view_ids.retain(|entry| entry != id);
                    let bounds = view.bounds;
                    let mut replacement = AuthorView::new(view.kind, self.state.clone());
                    let generated_id = replacement.id;
                    replacement.id = *id;
                    replacement.bounds = bounds;
                    {
                        let mut state = self.state.borrow_mut();
                        state
                            .view_ids
                            .retain(|entry| *entry != generated_id && entry != id);
                        state.view_ids.push(*id);
                        state.epoch = state.epoch.wrapping_add(1);
                    }
                    *view = replacement;
                    focus_owner
                })
                .unwrap_or(false);
            if focus_owner {
                scene.request_focus(*id);
            }
        }
    }

    pub fn register_factories(
        &self,
        registry: &mut WidgetFactoryRegistry,
    ) -> Result<(), DeclarativeError> {
        for (tag, kind) in [
            ("UiAuthorHierarchy", Kind::Hierarchy),
            ("UiAuthorPalette", Kind::Palette),
            ("UiAuthorCanvas", Kind::Canvas),
        ] {
            let state = self.state.clone();
            registry
                .register_composite_descriptor(WidgetDescriptor::custom(tag), move |_, _, _| {
                    Ok(Box::new(AuthorView::new(kind, state.clone())))
                })?;
            registry.register_layout_descriptor(
                tag,
                eui::WidgetLayoutDescriptor {
                    capability: eui::WidgetLayoutCapability::Slot,
                    ..Default::default()
                },
            )?;
        }
        Ok(())
    }
    pub fn apply_property_receipt(&self, receipt: &crate::UiPropertyReceipt) -> bool {
        let mut state = self.state.borrow_mut();
        if state.author_cursor == Some(receipt.after_cursor)
            && state.revision == receipt.after_revision
        {
            return state.document.as_ref().is_some_and(|document| {
                receipt
                    .nodes
                    .iter()
                    .all(|patch| document.nodes.get(&patch.after.id) == Some(&patch.after))
            });
        }
        if state.revision != receipt.before_revision
            || state
                .author_cursor
                .is_some_and(|cursor| cursor != receipt.before_cursor)
        {
            return false;
        }
        let Some(mut document) = state.document.take() else {
            return false;
        };
        // 这是单一所有者的呈现缓存；修补一个小字段时，
        // 不应复制完整 LayoutDocument 及其内联 Blueprint。
        if !receipt.nodes.is_empty() && Arc::get_mut(&mut document).is_none()
            || receipt.nodes.iter().any(|patch| {
                !patch.local_structure()
                    || document.nodes.get(&patch.before.id) != Some(&patch.before)
            })
        {
            state.document = Some(document);
            return false;
        }
        let State {
            preview, registry, ..
        } = &mut *state;
        let projected = preview
            .as_mut()
            .is_some_and(|preview| preview.apply_property_receipt(receipt, registry).is_ok());
        if !projected {
            state.document = Some(document);
            // 样式适配或布局可能在部分设置已执行后失败。退役这份不完整呈现，
            // 已接受的作者根不受影响，Host 可从其精确来源重建。
            state.preview = None;
            state.error = Some("已接受，预览等待重新投影".into());
            return false;
        }
        state.note_inspector_receipt(&document, receipt);
        for patch in &receipt.nodes {
            Arc::get_mut(&mut document)
                .expect("exclusive presentation cache")
                .nodes
                .insert(patch.after.id, patch.after.clone());
        }
        state.document = Some(document);
        state.revision = receipt.after_revision;
        state.author_cursor = Some(receipt.after_cursor);
        // 普通 UI 字段不改变 Plot 声明合同。
        if let Some((revision, _)) = state.plot_catalog.as_mut() {
            *revision = receipt.after_revision;
        }
        state.author_target_generation = state.author_target_generation.wrapping_add(1);
        state.epoch = state.epoch.wrapping_add(1);
        true
    }
    pub(crate) fn bind_author_cursor(&self, cursor: Option<cell_project::ProjectEditCursor>) {
        self.state.borrow_mut().author_cursor = cursor;
    }
    pub fn apply_embedded_content_receipt(
        &self,
        receipt: &crate::UiEmbeddedContentReceipt,
    ) -> bool {
        let mut ids = std::collections::BTreeSet::new();
        if !receipt
            .nodes
            .iter()
            .all(|patch| patch.before.id == patch.after.id && ids.insert(patch.before.id))
        {
            return false;
        }
        let mut state = self.state.borrow_mut();
        let after = state.author_cursor == Some(receipt.after_cursor)
            && state.revision == receipt.after_revision;
        if !after
            && (state.author_cursor != Some(receipt.before_cursor)
                || state.revision != receipt.before_revision)
        {
            return false;
        }
        let Some(mut document) = state.document.take() else {
            return false;
        };
        let graph = document
            .attachment
            .as_ref()
            .and_then(|attachment| attachment.inline_definition())
            .filter(|definition| definition.id == receipt.definition)
            .and_then(|definition| {
                definition
                    .graphs
                    .iter()
                    .find(|graph| graph.id == receipt.graph)
            });
        let valid = graph.is_some_and(|graph| {
            receipt.nodes.iter().all(|patch| {
                graph
                    .data
                    .nodes
                    .iter()
                    .find(|node| node.id == patch.before.id)
                    == Some(if after { &patch.after } else { &patch.before })
            })
        });
        if !valid || (!after && Arc::get_mut(&mut document).is_none()) {
            state.document = Some(document);
            return false;
        }
        if !after {
            state.set_inspector_draft(&[]);
            let document = Arc::get_mut(&mut document).expect("exclusive display");
            let ui_editor::blueprint_incremental::BehaviorSource::Inline { definition } =
                &mut document
                    .attachment
                    .as_mut()
                    .expect("checked attachment")
                    .source
            else {
                unreachable!()
            };
            let graph = definition
                .graphs
                .iter_mut()
                .find(|graph| graph.id == receipt.graph)
                .expect("checked graph");
            for patch in &receipt.nodes {
                *graph
                    .data
                    .nodes
                    .iter_mut()
                    .find(|node| node.id == patch.after.id)
                    .expect("checked node") = patch.after.clone();
            }
            let empty = crate::UiPropertyReceipt {
                project: receipt.project,
                asset: receipt.asset,
                project_revision: receipt.project_revision,
                before_revision: receipt.before_revision,
                after_revision: receipt.after_revision,
                before_cursor: receipt.before_cursor,
                after_cursor: receipt.after_cursor,
                nodes: Vec::new(),
            };
            // 作者预览仅提供 Plot 来源选择表单和控件，不编译或求值 Blueprint 函数；
            // 运行准备阶段独立读取当前 Project 来源。
            let State {
                preview, registry, ..
            } = &mut *state;
            if preview
                .as_mut()
                .is_some_and(|preview| preview.apply_property_receipt(&empty, registry).is_err())
            {
                state.preview = None;
            }
            state.revision = receipt.after_revision;
            state.author_cursor = Some(receipt.after_cursor);
            if state
                .selected
                .and_then(|id| document.nodes.get(&id))
                .is_some_and(|node| node.tag == "Plot")
            {
                state.inspector.structure();
            }
            if let Some((revision, _)) = state.plot_catalog.as_mut() {
                *revision = receipt.after_revision;
            }
            state.epoch = state.epoch.wrapping_add(1);
        }
        state.document = Some(document);
        true
    }

    pub fn apply_font_receipt(&self, receipt: &crate::UiFontReceipt) -> bool {
        let mut s = self.state.borrow_mut();
        if s.revision == receipt.after_revision
            && s.document
                .as_ref()
                .is_some_and(|doc| receipt.patch.is_applied_to(doc))
        {
            return true;
        }
        if s.revision != receipt.before_revision {
            return false;
        }
        let Some(document) = s.document.take() else {
            return false;
        };
        if receipt.patch.validate(&document).is_err() {
            s.document = Some(document);
            return false;
        }
        let result = s
            .preview
            .as_mut()
            .ok_or_else(|| "missing preview".to_owned())
            .and_then(|preview| {
                preview
                    .apply_label_font_patch(
                        &document,
                        &receipt.patch,
                        receipt.before_revision,
                        receipt.after_revision,
                    )
                    .map_err(|e| e.to_string())
            });
        if result.is_err() {
            s.document = Some(document);
            return false;
        }
        s.set_inspector_draft(&[]);
        let mut document = document;
        receipt
            .patch
            .apply(Arc::make_mut(&mut document))
            .expect("validated font patch");
        s.document = Some(document);
        if s.selected == Some(receipt.patch.target)
            || s.selected_nodes.contains(&receipt.patch.target)
        {
            s.inspector.record(UiInspectorChange::Fields(vec![
                "attribute.font-size".into(),
            ]));
        }
        s.revision = receipt.after_revision;
        s.author_target_generation = s.author_target_generation.wrapping_add(1);
        s.epoch = s.epoch.wrapping_add(1);
        true
    }

    pub fn set_document(&self, document: Option<Arc<LayoutDocument>>, revision: u64) {
        let mut s = self.state.borrow_mut();
        if s.revision == revision
            && match (&s.document, &document) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
        {
            return;
        }
        s.note_inspector_document(document.as_deref());
        s.author_target_generation = s.author_target_generation.wrapping_add(1);
        s.author_cursor = None;
        s.plot_draft = None;
        s.plot_catalog = None;
        s.plot_catalog_error = None;
        s.epoch = s.epoch.wrapping_add(1);
        s.preview = None;
        s.preview_awaits_viewport = false;
        s.pan_inertia.cancel();
        s.preview_focused = false;
        s.preview_pointer = None;
        s.preview_modifiers = eui::UiModifiers::default();
        s.platform = eui::UiFrame::default();
        s.completions.clear();
        s.error = None;
        if let Some(doc) = &document {
            mount_preview(&mut s, doc, revision);
        }
        s.document = document;
        s.revision = revision;
        if s.document.is_none() {
            s.inspector_title_widget = None;
        }
        if s.selected.is_some_and(|id| {
            !s.document
                .as_ref()
                .is_some_and(|d| d.nodes.contains_key(&id))
        }) {
            s.selected = None;
        }
        let document = s.document.clone();
        s.selected_nodes.retain(|id| {
            document
                .as_ref()
                .is_some_and(|doc| doc.nodes.contains_key(id))
        });
        if s.selected.is_none() {
            s.selected = s.selected_nodes.first().copied();
        }
    }
    /// 与所在 Workbench 场景共享测量及渲染资源。
    pub fn set_resources(&self, font: eui::SharedFontAtlas, images: eui::SharedImageAtlas) {
        let mut s = self.state.borrow_mut();
        if Rc::ptr_eq(&s.font, &font) && Rc::ptr_eq(&s.images, &images) {
            return;
        }
        s.font = font;
        s.images = images;
        s.platform = eui::UiFrame::default();
        s.completions.clear();
        s.epoch = s.epoch.wrapping_add(1);
        if let Some(doc) = s.document.clone() {
            let revision = s.revision;
            mount_preview(&mut s, &doc, revision);
        }
    }
    #[allow(dead_code)]
    pub fn set_selection(&self, selected: Option<UiNodeId>) {
        self.set_selections(selected, selected.into_iter().collect());
    }
    pub fn set_selections(&self, primary: Option<UiNodeId>, mut nodes: Vec<UiNodeId>) {
        nodes.sort();
        nodes.dedup();
        let mut s = self.state.borrow_mut();
        if s.selected != primary || s.selected_nodes != nodes {
            s.author_target_generation = s.author_target_generation.wrapping_add(1);
            s.set_inspector_draft(&[]);
            s.inspector.structure();
            s.selected = primary;
            s.selected_nodes = nodes;
            s.inspector_title_widget = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
    pub fn set_read_only(&self, value: bool) {
        let mut s = self.state.borrow_mut();
        if s.read_only != value {
            s.author_target_generation = s.author_target_generation.wrapping_add(1);
            s.read_only = value;
            if value {
                s.set_inspector_draft(&[]);
            }
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
    pub fn set_busy(&self, value: bool) {
        let mut s = self.state.borrow_mut();
        if s.busy != value {
            s.author_target_generation = s.author_target_generation.wrapping_add(1);
            s.busy = value;
            if value && !s.inspector.pending_canvas() {
                s.set_inspector_draft(&[]);
            }
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
    /// 外部快照变化后通知保留式宿主。UiScene 在空闲帧会跳过树遍历，
    /// 因此共享状态变化需通过本入口传递。
    /// 未变投影不进入可变遍历，保留宿主缓存。
    pub fn invalidate_changed_views(&self, scene: &mut eui::UiScene) {
        let ids = self.state.borrow().view_ids.clone();
        for id in ids {
            if scene.with_widget(id, |w| w.is_dirty()).unwrap_or(false) {
                scene.with_widget_mut_preserving_structure(id, |_| {});
            }
        }
    }
    pub fn clipboard_context(
        &self,
    ) -> Option<(
        eui::ClipboardSessionId,
        eui::ClipboardTarget,
        eui::ClipboardSnapshot,
    )> {
        let s = self.state.borrow();
        if s.surface != UiAuthorSurface::Layout
            || s.mode != UiAuthorMode::Preview
            || !s.preview_focused
            || !s.preview_host_window_focused
            || s.canvas_bounds.width() <= 0.0
            || s.canvas_bounds.height() <= 0.0
        {
            return None;
        }
        let scene = s.preview.as_ref()?.scene();
        scene
            .clipboard_offer()
            .map(|(target, snapshot)| (scene.clipboard_session(), target, snapshot))
    }
    pub fn complete_clipboard(&self, completion: eui::ClipboardCompletion) -> bool {
        let mut s = self.state.borrow_mut();
        if !s
            .preview
            .as_ref()
            .is_some_and(|p| p.scene().clipboard_session() == completion.session)
        {
            return false;
        }
        s.completions.push(completion);
        true
    }
    /// 外层焦点与输入变化全部处理后，取出平台效果。
    /// 运行用户动作保留在预览内部，不进入项目命令调度。
    pub fn merge_platform_frame(&self, frame: &mut eui::UiFrame) {
        let mut s = self.state.borrow_mut();
        let epoch_before = s.canvas_paint_epoch;
        let completions = std::mem::take(&mut s.completions);
        let viewport = s.viewport;
        let active = s.preview_focused
            && s.preview_host_window_focused
            && s.surface == UiAuthorSurface::Layout
            && s.mode == UiAuthorMode::Preview
            && s.canvas_bounds.width() > 0.0
            && s.canvas_bounds.height() > 0.0;
        if let Some(preview) = s.preview.as_mut()
            && !completions.is_empty()
        {
            preview.with_scene_mut(|scene| {
                for completion in completions {
                    scene.complete_clipboard(completion);
                }
            });
            if let Ok(inner) = preview.update(
                viewport,
                eui::UiInput {
                    window_focused: Some(active),
                    ..Default::default()
                },
            ) {
                s.collect_platform(inner);
            }
        }
        // 完成回调可能在外层绘制后改变内层网格；再安排一次绘制，
        // 随后保留式代际恢复为干净状态。
        frame.animations_active |= s.canvas_paint_epoch != epoch_before;
        frame
            .clipboard_requests
            .append(&mut s.platform.clipboard_requests);
        frame
            .clipboard_reports
            .append(&mut s.platform.clipboard_reports);
        if active {
            if let Some(cursor) = s.platform.cursor_icon {
                frame.cursor_icon = Some(cursor);
            }
            frame.ime_position = s
                .platform
                .ime_position
                .map(|point| s.canvas_origin + s.pan + point * s.zoom);
        }
    }
    pub fn drain_actions(&self) -> Vec<UiAuthorAction> {
        std::mem::take(&mut self.state.borrow_mut().actions)
    }
    pub fn geometry_generation(&self) -> Option<PreviewGeneration> {
        self.state
            .borrow()
            .preview
            .as_ref()?
            .geometry()
            .map(|g| g.generation)
    }
    pub fn set_error(&self, error: Option<String>) {
        let mut s = self.state.borrow_mut();
        if s.host_error != error {
            s.host_error = error;
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
}
#[derive(Clone, Copy)]
enum Kind {
    Hierarchy,
    Palette,
    Canvas,
}
/// 一次画布拖动的基线与候选 Slot；释放前仅用于临时预览，确认后生成一个编辑请求。
struct Drag {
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
    slot: StoredSlot,
    current: StoredSlot,
    resize: bool,
    group: Vec<(UiNodeId, StoredSlot)>,
    group_current: Vec<(UiNodeId, StoredSlot)>,
    selection: Vec<UiNodeId>,
}
/// 挂载到 EUI 的单个作者视图控件；共享文档展示状态，独立持有局部输入与绘制缓存。
struct AuthorView {
    id: WidgetId,
    bounds: Rect,
    kind: Kind,
    state: Rc<RefCell<State>>,
    drag: Option<Drag>,
    palette_controls: Option<UiWidgetPalette>,
    scroll: f32,
    keyboard_row: usize,
    keyboard_revision: Option<u64>,
    transient: Option<LayoutPreview>,
    transient_revision: Option<u64>,
    painted_epochs: (u64, u64),
    local_dirty: bool,
    layout_hover_point: Option<Vec2>,
}

const CANVAS_RULER_SIZE: f32 = 24.0;

fn canvas_ruler_offset(mode: UiAuthorMode) -> Vec2 {
    match mode {
        UiAuthorMode::Design => Vec2::splat(CANVAS_RULER_SIZE),
        UiAuthorMode::Preview => Vec2::ZERO,
    }
}

fn canvas_content_contains(bounds: Rect, point: Vec2) -> bool {
    point.x >= bounds.min.x + CANVAS_RULER_SIZE
        && point.y >= bounds.min.y + CANVAS_RULER_SIZE
        && point.x < bounds.max.x
        && point.y < bounds.max.y
}

fn canvas_grid_step(zoom: f32) -> f32 {
    if !zoom.is_finite() || zoom <= 0.0 {
        return 1.0;
    }
    let target_world = (24.0 / zoom).min(f32::MAX / 10.0);
    let exponent = target_world.log10().floor();
    let base = 10.0_f32.powf(exponent);
    let normalized = target_world / base;
    let factor = if normalized < 1.5 {
        1.0
    } else if normalized < 3.5 {
        2.0
    } else if normalized < 7.5 {
        5.0
    } else {
        10.0
    };
    (base * factor).max(0.001)
}

fn canvas_ruler_value(value: f32) -> String {
    if value.abs() < 0.0001 {
        return "0".into();
    }
    if value.fract().abs() < 0.0001 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    }
}

fn draw_canvas_ruler_label(r: &mut Renderer, origin: Vec2, value: f32, color: Color32, width: f32) {
    let text = canvas_ruler_value(value);
    let layout = r.layout_text_with_font(&text, 9.0, Vec2::ZERO, None, eui::FontId::default());
    let size = 9.0 * (width / layout.bounds.width().max(1.0)).min(1.0);
    // 精确坐标保持单行显示，并复用固定的字形光栅 LOD。
    r.draw_text_with_raster_lod(origin, &text, color, size, None, 9.0);
}

pub(crate) fn author_widget_icon(tag: &str) -> IconRef {
    match tag {
        "Canvas" | "CanvasPanel" => builtin::widgets::CANVAS,
        "Panel" => builtin::widgets::PANEL,
        "Frame" | "FrameContainer" => builtin::widgets::FRAME,
        "AnchorPanel" => builtin::widgets::ANCHOR_PANEL,
        "OverlayPanel" => builtin::widgets::OVERLAY_PANEL,
        "SizeBox" => builtin::widgets::SIZE_BOX,
        "Visibility" => builtin::widgets::VISIBILITY,
        "DockPanel" => builtin::widgets::DOCK_PANEL,
        "GridPanel" => builtin::widgets::GRID_PANEL,
        "UniformGridPanel" => builtin::widgets::UNIFORM_GRID_PANEL,
        "WrapBox" => builtin::widgets::WRAP_BOX,
        "ScrollView" => builtin::widgets::SCROLL_VIEW,
        "VBox" | "VerticalBox" => builtin::widgets::VBOX,
        "HBox" | "HorizontalBox" => builtin::widgets::HBOX,
        "Label" | "Text" | "Typography" | "MathFormula" => builtin::widgets::LABEL,
        "Button" => builtin::widgets::BUTTON,
        "BorderBeam" => builtin::widgets::BORDER_BEAM,
        "ColorPicker" => builtin::widgets::COLOR_PICKER,
        "ProgressBar" => builtin::widgets::PROGRESS_BAR,
        "TextInput" => builtin::widgets::TEXT_INPUT,
        "TimePicker" => builtin::widgets::CLOCK,
        "InputNumber" => builtin::widgets::INPUT_NUMBER,
        "Checkbox" => builtin::widgets::CHECKBOX,
        "Switch" => builtin::widgets::SWITCH,
        "Slider" => builtin::widgets::SLIDER,
        _ => builtin::editor::NODE,
    }
}

impl AuthorView {
    fn hierarchy_row_icons(&self, state: &State) -> Vec<IconRef> {
        if matches!(self.kind, Kind::Palette) {
            return state
                .palette
                .iter()
                .map(|tag| author_widget_icon(tag))
                .collect();
        }
        if !matches!(self.kind, Kind::Hierarchy) {
            return Vec::new();
        }
        let mut icons = self
            .rows(state)
            .iter()
            .map(|(_, id)| {
                id.and_then(|id| state.document.as_ref()?.nodes.get(&id))
                    .map(|node| author_widget_icon(&node.tag))
                    .unwrap_or(builtin::editor::NODE)
            })
            .collect::<Vec<_>>();
        icons.extend([
            builtin::actions::COPY,
            builtin::navigation::UP,
            builtin::navigation::CHEVRON_DOWN,
        ]);

        icons
    }

    fn row_icon_bounds(&self, index: usize) -> Rect {
        let min = self.bounds.min + Vec2::new(12., 43. + index as f32 * 26. - self.scroll);
        Rect::from_min_max(min, min + Vec2::splat(16.))
    }

    fn clear_preview_interaction(s: &mut State) {
        s.preview_focused = false;
        s.preview_pointer = None;
        s.preview_modifiers = eui::UiModifiers::default();
        let viewport = s.viewport;
        let frame = s.preview.as_mut().and_then(|preview| {
            preview
                .update(
                    viewport,
                    eui::UiInput {
                        window_focused: Some(false),
                        ..Default::default()
                    },
                )
                .ok()
        });
        if let Some(frame) = frame {
            s.collect_platform(frame);
        }
    }
    fn activate_toolbar(s: &mut State, index: usize) {
        match index {
            0 => {
                set_view_mode(s, UiAuthorMode::Design);
                s.pan_inertia.cancel();
                Self::clear_preview_interaction(s);
                if let Some(preview) = &mut s.preview {
                    preview.reset_clipboard_session();
                }
            }
            1 => {
                set_view_mode(s, UiAuthorMode::Preview);
                s.pan_inertia.cancel();
                Self::clear_preview_interaction(s);
            }
            2 => {
                if !s.read_only
                    && !s.busy
                    && let Some(root) = s.document.as_ref().map(|d| d.root)
                {
                    let revision = s.revision;
                    s.actions.push(UiAuthorAction::Save { root, revision });
                }
            }
            3 => {
                let zoom = (s.zoom / 1.25).max(s.zoom.min(0.1));
                set_view_zoom(s, zoom);
            }
            4 => {
                let zoom = (s.zoom * 1.25).min(8.);
                set_view_zoom(s, zoom);
            }
            5 => cycle_viewport(s),
            _ => {}
        }
        s.epoch = s.epoch.wrapping_add(1);
    }
    fn header_icons(&self) -> Vec<(IconRef, Rect)> {
        let placements = match self.kind {
            Kind::Canvas => Vec::new(),
            Kind::Hierarchy => vec![(builtin::editor::UI_HIERARCHY, 12.)],
            Kind::Palette => vec![(builtin::editor::NODE_ADD, 12.)],
        };
        placements
            .into_iter()
            .map(|(icon, x)| {
                let min = self.bounds.min + Vec2::new(x, 9.);
                (icon, Rect::from_min_max(min, min + Vec2::splat(16.)))
            })
            .collect()
    }
    fn new(kind: Kind, state: Rc<RefCell<State>>) -> Self {
        let id = WidgetId::new_v4();
        state.borrow_mut().view_ids.push(id);
        Self {
            id,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            kind,
            state: state.clone(),
            drag: None,
            palette_controls: matches!(kind, Kind::Palette)
                .then(|| UiWidgetPalette::new(state.clone())),
            transient: None,
            transient_revision: None,
            painted_epochs: (0, 0),
            local_dirty: true,
            layout_hover_point: None,
            scroll: 0.,
            keyboard_row: 0,
            keyboard_revision: None,
        }
    }
    fn reveal_row(&mut self, row: usize) {
        let top = 42. + row as f32 * 26.;
        let available = self.bounds.height().max(68.);
        if top - self.scroll < 42. {
            self.scroll = top - 42.;
        }
        if top + 26. - self.scroll > available {
            self.scroll = top + 26. - available;
        }
        self.local_dirty = true;
    }
    fn rows(&self, s: &State) -> Vec<(String, Option<UiNodeId>)> {
        let mut rows = vec![];
        if let Some(d) = &s.document {
            fn walk(
                d: &LayoutDocument,
                id: UiNodeId,
                depth: usize,
                rows: &mut Vec<(String, Option<UiNodeId>)>,
            ) {
                if let Some(n) = d.nodes.get(&id) {
                    rows.push((
                        format!("{}{} · {}", "  ".repeat(depth), n.name, n.tag),
                        Some(id),
                    ));
                    for c in &n.children {
                        walk(d, c.child, depth + 1, rows);
                    }
                }
            }
            walk(d, d.root, 0, &mut rows);
        }
        rows
    }
    fn point(&self, p: Vec2, s: &State) -> Vec2 {
        (p - self.bounds.min - s.pan) / s.zoom
    }
    fn is_layout_container(state: &State, node: &ui_editor::layout_document::UiLayoutNode) -> bool {
        state
            .registry
            .descriptor_ref(&node.tag)
            .is_some_and(|descriptor| descriptor.child_policy != eui::WidgetChildPolicy::None)
    }

    fn hit_preview<'geometry>(
        document: &LayoutDocument,
        geometry: &'geometry PreviewGeometry,
        id: UiNodeId,
        point: Vec2,
    ) -> Option<&'geometry PreviewNodeGeometry> {
        for child in document.nodes.get(&id)?.children.iter().rev() {
            if let Some(hit) = Self::hit_preview(document, geometry, child.child, point) {
                return Some(hit);
            }
        }
        geometry
            .nodes
            .get(&id)
            .filter(|node| node.contains_visible_point(point))
    }

    fn hovered_layout_container(
        &self,
        state: &State,
        preview: &LayoutPreview,
        geometry: &PreviewGeometry,
        point: Option<Vec2>,
    ) -> Option<UiNodeId> {
        let point = point.filter(|point| canvas_content_contains(self.bounds, *point))?;
        let document = state.document.as_ref()?;
        let hit = Self::hit_preview(document, geometry, document.root, self.point(point, state))?;
        std::iter::successors(Some(hit.node), |id| preview.parent_of(*id))
            .take_while(|id| *id != document.root)
            .find(|id| {
                document
                    .nodes
                    .get(id)
                    .is_some_and(|node| Self::is_layout_container(state, node))
                    && geometry.nodes.get(id).is_some_and(|node| node.visible)
            })
    }

    fn draw_dashed_segment(r: &mut Renderer, start: Vec2, end: Vec2, color: Color32) {
        let delta = end - start;
        let length = delta.length();
        if !length.is_finite() || length <= f32::EPSILON {
            return;
        }
        let direction = delta / length;
        let mut offset = 0.0;
        while offset < length && offset < 4096.0 {
            let dash_end = (offset + 6.0).min(length);
            r.draw_polyline_aa(
                &[start + direction * offset, start + direction * dash_end],
                StrokeStyle::new(color, 1.0),
            );
            offset += 10.0;
        }
    }
    fn draw_dashed_rect(r: &mut Renderer, bounds: Rect, color: Color32) {
        if bounds.width() <= 0.0 || bounds.height() <= 0.0 {
            return;
        }
        Self::draw_dashed_segment(r, bounds.min, Vec2::new(bounds.max.x, bounds.min.y), color);
        Self::draw_dashed_segment(r, Vec2::new(bounds.max.x, bounds.min.y), bounds.max, color);
        Self::draw_dashed_segment(r, bounds.max, Vec2::new(bounds.min.x, bounds.max.y), color);
        Self::draw_dashed_segment(r, Vec2::new(bounds.min.x, bounds.max.y), bounds.min, color);
    }
    fn render_canvas_grid(&self, r: &mut Renderer, s: &State) {
        let viewport = self.bounds;
        let zoom = s.zoom;
        if !zoom.is_finite() || zoom <= 0.0 {
            return;
        }
        let step = canvas_grid_step(zoom);
        let world_min = Vec2::new(-s.pan.x / zoom, -s.pan.y / zoom);
        let world_max = Vec2::new(
            (viewport.width() - s.pan.x) / zoom,
            (viewport.height() - s.pan.y) / zoom,
        );
        let first_x = (world_min.x / step).floor() - 1.0;
        let first_y = (world_min.y / step).floor() - 1.0;
        let count_x = ((world_max.x / step).ceil() - first_x)
            .clamp(0.0, 512.0)
            .ceil() as usize;
        let count_y = ((world_max.y / step).ceil() - first_y)
            .clamp(0.0, 512.0)
            .ceil() as usize;
        let origin = viewport.min + s.pan;
        let minor = Color32::from_rgb(46, 53, 64).with_alpha(120);
        let major = Color32::from_rgb(66, 77, 93).with_alpha(170);
        let axis = Color32::from_rgb(71, 124, 169).with_alpha(190);
        r.push_clip(viewport);
        for index in 0..=count_x {
            let grid_index = first_x + index as f32;
            let x = origin.x + grid_index * step * zoom;
            let is_axis = grid_index.abs() < 0.001;
            let is_major = (grid_index.rem_euclid(5.0)).abs() < 0.001;
            let color = if is_axis {
                axis
            } else if is_major {
                major
            } else {
                minor
            };
            let width = if is_axis {
                1.5
            } else if is_major {
                1.0
            } else {
                0.7
            };
            r.draw_rect(
                Rect::from_min_max(
                    Vec2::new(x - width * 0.5, viewport.min.y),
                    Vec2::new(x + width * 0.5, viewport.max.y),
                ),
                Some(color),
                None,
            );
        }
        for index in 0..=count_y {
            let grid_index = first_y + index as f32;
            let y = origin.y + grid_index * step * zoom;
            let is_axis = grid_index.abs() < 0.001;
            let is_major = (grid_index.rem_euclid(5.0)).abs() < 0.001;
            let color = if is_axis {
                axis
            } else if is_major {
                major
            } else {
                minor
            };
            let height = if is_axis {
                1.5
            } else if is_major {
                1.0
            } else {
                0.7
            };
            r.draw_rect(
                Rect::from_min_max(
                    Vec2::new(viewport.min.x, y - height * 0.5),
                    Vec2::new(viewport.max.x, y + height * 0.5),
                ),
                Some(color),
                None,
            );
        }
        r.pop_clip();
    }
    fn render_canvas_rulers(&self, r: &mut Renderer, s: &State) {
        let viewport = self.bounds;
        let zoom = s.zoom;
        if !zoom.is_finite() || zoom <= 0.0 {
            return;
        }
        let step = canvas_grid_step(zoom);
        let origin = viewport.min + s.pan;
        let top = Rect::from_min_max(
            viewport.min,
            Vec2::new(viewport.max.x, viewport.min.y + CANVAS_RULER_SIZE),
        );
        let left = Rect::from_min_max(
            viewport.min,
            Vec2::new(viewport.min.x + CANVAS_RULER_SIZE, viewport.max.y),
        );
        let ruler_fill = Color32::from_rgb(31, 35, 43);
        let ruler_line = Color32::from_rgb(76, 87, 103).with_alpha(180);
        let tick = Color32::from_rgb(136, 148, 166).with_alpha(190);
        let text = Color32::from_rgb(160, 171, 188);
        r.push_clip(viewport);
        r.draw_rect(top, Some(ruler_fill), None);
        r.draw_rect(left, Some(ruler_fill), None);
        r.draw_rect(
            Rect::from_min_max(
                Vec2::new(viewport.min.x, viewport.min.y + CANVAS_RULER_SIZE - 1.0),
                Vec2::new(viewport.max.x, viewport.min.y + CANVAS_RULER_SIZE),
            ),
            Some(ruler_line),
            None,
        );
        r.draw_rect(
            Rect::from_min_max(
                Vec2::new(viewport.min.x + CANVAS_RULER_SIZE - 1.0, viewport.min.y),
                Vec2::new(viewport.min.x + CANVAS_RULER_SIZE, viewport.max.y),
            ),
            Some(ruler_line),
            None,
        );
        let world_min_x = (-s.pan.x + CANVAS_RULER_SIZE) / zoom;
        let world_max_x = (viewport.width() - s.pan.x) / zoom;
        let first_x = (world_min_x / step).floor() - 1.0;
        let count_x = ((world_max_x / step).ceil() - first_x)
            .clamp(0.0, 512.0)
            .ceil() as usize;
        for index in 0..=count_x {
            let grid_index = first_x + index as f32;
            let x = origin.x + grid_index * step * zoom;
            if x < viewport.min.x + CANVAS_RULER_SIZE || x > viewport.max.x {
                continue;
            }
            let is_major = grid_index.rem_euclid(5.0).abs() < 0.001;
            let length = if is_major { 9.0 } else { 5.0 };
            r.draw_rect(
                Rect::from_min_max(
                    Vec2::new(x - 0.5, top.max.y - length),
                    Vec2::new(x + 0.5, top.max.y),
                ),
                Some(tick),
                None,
            );
            if is_major && x + 3.0 < viewport.max.x {
                draw_canvas_ruler_label(
                    r,
                    Vec2::new(x + 3.0, viewport.min.y + 4.0),
                    grid_index * step,
                    text,
                    44.0,
                );
            }
        }
        let world_min_y = (-s.pan.y + CANVAS_RULER_SIZE) / zoom;
        let world_max_y = (viewport.height() - s.pan.y) / zoom;
        let first_y = (world_min_y / step).floor() - 1.0;
        let count_y = ((world_max_y / step).ceil() - first_y)
            .clamp(0.0, 512.0)
            .ceil() as usize;
        for index in 0..=count_y {
            let grid_index = first_y + index as f32;
            let y = origin.y + grid_index * step * zoom;
            if y < viewport.min.y + CANVAS_RULER_SIZE || y > viewport.max.y {
                continue;
            }
            let is_major = grid_index.rem_euclid(5.0).abs() < 0.001;
            let length = if is_major { 9.0 } else { 5.0 };
            r.draw_rect(
                Rect::from_min_max(
                    Vec2::new(left.max.x - length, y - 0.5),
                    Vec2::new(left.max.x, y + 0.5),
                ),
                Some(tick),
                None,
            );
            if is_major && y + 12.0 < viewport.max.y {
                draw_canvas_ruler_label(
                    r,
                    Vec2::new(viewport.min.x + 4.0, y + 2.0),
                    grid_index * step,
                    text,
                    CANVAS_RULER_SIZE - 6.0,
                );
            }
        }
        r.pop_clip();
    }
    fn select(s: &mut State, id: Option<UiNodeId>, modifiers: eui::UiModifiers) {
        let mut nodes = s.selected_nodes.clone();
        if let Some(id) = id {
            if modifiers.control || modifiers.command {
                if nodes.contains(&id) {
                    nodes.retain(|node| *node != id);
                } else {
                    nodes.push(id);
                }
            } else if modifiers.shift {
                if !nodes.contains(&id) {
                    nodes.push(id);
                }
            } else if !nodes.contains(&id) {
                nodes = vec![id];
            }
        } else {
            nodes.clear();
        }
        nodes.sort();
        nodes.dedup();
        let primary = id
            .filter(|id| nodes.contains(id))
            .or_else(|| nodes.first().copied());
        if s.selected != primary || s.selected_nodes != nodes {
            s.author_target_generation = s.author_target_generation.wrapping_add(1);
            s.set_inspector_draft(&[]);
            s.inspector.structure();
        }
        s.selected = primary;
        s.selected_nodes = nodes.clone();
        s.actions
            .push(UiAuthorAction::SelectMany { primary, nodes });
    }
    fn valid_drag(s: &State, d: &Drag) -> bool {
        s.surface == UiAuthorSurface::Layout
            && s.mode == UiAuthorMode::Design
            && !s.read_only
            && !s.busy
            && s.revision == d.revision
            && s.pan == d.view_pan
            && s.canvas_bounds == d.view_bounds
            && s.zoom == d.view_zoom
            && s.canvas_size_mode == d.view_size_mode
            && s.canvas_interaction_generation == d.view_interaction_generation
            && s.selected == Some(d.node)
            && s.selected_nodes == d.selection
            && s.document
                .as_ref()
                .is_some_and(|doc| doc.nodes.contains_key(&d.node))
            && s.preview
                .as_ref()
                .and_then(|p| p.geometry())
                .is_some_and(|g| g.generation == d.generation)
    }
    fn clear_transient(&mut self) {
        self.transient = None;
        self.transient_revision = None;
    }
}
fn selected_move_roots(s: &State) -> Vec<(UiNodeId, StoredSlot)> {
    let Some(doc) = &s.document else {
        return vec![];
    };
    s.selected_nodes
        .iter()
        .filter(|id| {
            let mut parent = doc.parent_of(**id);
            while let Some(p) = parent {
                if s.selected_nodes.contains(&p) {
                    return false;
                }
                parent = doc.parent_of(p);
            }
            true
        })
        .map(|id| doc.layout(*id).copied().map(|slot| (*id, slot)))
        .collect::<Option<Vec<_>>>()
        .filter(|edits| {
            edits
                .iter()
                .all(|(_, slot)| matches!(slot, StoredSlot::Anchor { .. }))
                || s.selected_nodes.len() == 1
        })
        .unwrap_or_default()
}
fn translated_slot(mut slot: StoredSlot, delta: Vec2) -> StoredSlot {
    if let StoredSlot::Anchor { x, y, .. } = &mut slot {
        for (axis, distance) in [(x, delta.x), (y, delta.y)] {
            match axis {
                StoredAnchorAxis::Point { offset, .. } => *offset += distance,
                StoredAnchorAxis::Stretch {
                    start_inset,
                    end_inset,
                    ..
                } => {
                    *start_inset += distance;
                    *end_inset -= distance;
                }
            }
        }
    }
    slot
}
fn set_view_mode(state: &mut State, mode: UiAuthorMode) {
    if state.mode != mode {
        state.pan += canvas_ruler_offset(mode) - canvas_ruler_offset(state.mode);
        state.mode = mode;
        state.set_inspector_draft(&[]);
        state.canvas_interaction_generation = state.canvas_interaction_generation.wrapping_add(1);
    }
}

fn set_view_zoom(state: &mut State, zoom: f32) {
    state.canvas_interaction_generation = state.canvas_interaction_generation.wrapping_add(1);
    let center = Vec2::new(state.canvas_bounds.width(), state.canvas_bounds.height()) * 0.5;
    let document_point = (center - state.pan) / state.zoom;
    state.pan = center - document_point * zoom;
    state.zoom = zoom;
    state.pan_inertia.cancel();
    AuthorView::clear_preview_interaction(state);
    state.epoch = state.epoch.wrapping_add(1);
}

fn mount_preview(state: &mut State, document: &LayoutDocument, revision: u64) {
    let preview = LayoutPreview::build_with_shared_resources_and_theme(
        document,
        revision,
        &state.registry,
        LayoutBudget::default(),
        state.font.clone(),
        state.images.clone(),
        state.theme,
    );
    state.preview_awaits_viewport = false;
    state.preview = match preview {
        Ok(mut preview) => {
            // A newly mounted fullscreen canvas does not yet have a host slot.
            // Its first positive arrangement supplies both the real viewport
            // and the geometry used for editing and painting.
            state.preview_awaits_viewport = state.canvas_size_mode == UiCanvasSizeMode::Fullscreen
                && !state.canvas_viewport_known;
            if !state.preview_awaits_viewport
                && let Err(error) = preview.arrange(state.viewport)
            {
                state.error = Some(error.to_string());
            }
            Some(preview)
        }
        Err(error) => {
            state.error = Some(error.to_string());
            None
        }
    };
}

fn update_viewport(state: &mut State, viewport: Vec2) -> bool {
    let initial = state.preview_awaits_viewport;
    if state.viewport == viewport && !initial {
        return true;
    }
    state.preview_awaits_viewport = false;
    if let Some(preview) = &mut state.preview {
        match preview.update(
            viewport,
            eui::UiInput {
                window_focused: Some(false),
                ..Default::default()
            },
        ) {
            Ok(frame) => state.collect_platform(frame),
            Err(error) => {
                state.error = Some(error.to_string());
                return false;
            }
        }
    }
    state.viewport = viewport;
    state.pan_inertia.cancel();
    state.preview_pointer = None;
    state.preview_focused = false;
    state.canvas_paint_epoch = state.canvas_paint_epoch.wrapping_add(1);
    true
}

/// 查看预设属于会话视图状态；根节点始终接收查看宿主的尺寸。
fn cycle_viewport(state: &mut State) {
    let next = match state.canvas_size_mode {
        UiCanvasSizeMode::Fullscreen => UiCanvasSizeMode::Fixed {
            width: 800,
            height: 600,
        },
        UiCanvasSizeMode::Fixed {
            width: 800,
            height: 600,
        } => UiCanvasSizeMode::Fixed {
            width: 1024,
            height: 768,
        },
        UiCanvasSizeMode::Fixed {
            width: 1024,
            height: 768,
        } => UiCanvasSizeMode::Fixed {
            width: 390,
            height: 844,
        },
        _ => UiCanvasSizeMode::Fullscreen,
    };
    let viewport = match next {
        UiCanvasSizeMode::Fullscreen => {
            Vec2::new(state.canvas_bounds.width(), state.canvas_bounds.height())
        }
        UiCanvasSizeMode::Fixed { width, height } => Vec2::new(width as f32, height as f32),
    };
    if update_viewport(state, viewport) {
        state.canvas_size_mode = next;
        state.canvas_interaction_generation = state.canvas_interaction_generation.wrapping_add(1);
        state.epoch = state.epoch.wrapping_add(1);
    }
}
fn palette_command(s: &State, index: usize) -> Option<UiAuthorAction> {
    Some(UiAuthorAction::Create {
        parent: s.palette_parent()?,
        tag: s.palette.get(index)?.clone(),
        revision: s.revision,
    })
}

const AUTHOR_COMMANDS: [&str; 3] = ["复制选中节点", "上移节点", "下移节点"];
fn hierarchy_command(s: &State, command: usize) -> Option<UiAuthorAction> {
    if s.surface != UiAuthorSurface::Layout || s.read_only || s.busy || s.selected_nodes.len() != 1
    {
        return None;
    }
    let node = s.selected?;
    let doc = s.document.as_ref()?;
    let parent = doc.parent_of(node)?;
    let siblings = &doc.nodes.get(&parent)?.children;
    let old = siblings.iter().position(|link| link.child == node)?;
    let revision = s.revision;
    match command {
        0 => Some(UiAuthorAction::Clone { node, revision }),
        1 if old > 0 => Some(UiAuthorAction::Reorder {
            node,
            index: old - 1,
            revision,
        }),
        2 if old + 1 < siblings.len() => Some(UiAuthorAction::Reorder {
            node,
            index: old + 1,
            revision,
        }),
        _ => None,
    }
}
fn reparent_command(s: &State, name: &str) -> Result<UiAuthorAction, String> {
    if s.surface != UiAuthorSurface::Layout || s.read_only || s.busy || s.selected_nodes.len() != 1
    {
        return Err("仅可在可写状态移动一个选中节点".into());
    }
    let node = s.selected.ok_or("未选择节点")?;
    let doc = s.document.as_ref().ok_or("未打开文档")?;
    let matches: Vec<_> = doc
        .nodes
        .values()
        .filter(|n| n.name == name.trim())
        .collect();
    let [parent] = matches.as_slice() else {
        return Err("父容器名称必须唯一且存在".into());
    };
    if s.registry
        .descriptor(&parent.tag)
        .is_none_or(|d| d.child_policy == eui::WidgetChildPolicy::None)
    {
        return Err("目标不是可接收子节点的容器".into());
    }
    if doc.parent_of(node) == Some(parent.id) {
        return Err("目标已经是当前父容器".into());
    }
    let index = parent.children.len();
    let mut draft = (**doc).clone();
    draft
        .reparent(
            node,
            parent.id,
            index,
            ui_editor::layout_document::ReparentLayout::Reset,
            &s.registry,
            LayoutBudget::default(),
        )
        .map_err(|e| e.to_string())?;
    Ok(UiAuthorAction::Reparent {
        node,
        parent: parent.id,
        index,
        revision: s.revision,
        reset_layout: true,
    })
}
fn state_inspector_fields(s: &State) -> Vec<UiInspectorFieldSpec> {
    let Some(document) = s.document.as_ref() else {
        return vec![];
    };
    let mut fields = project_inspector_fields_with_registry(
        document,
        s.selected,
        &s.selected_nodes,
        s.preset_keep_rect,
        &s.registry,
    );
    fields.extend(plot_bindings::fields(s));
    fields
}
#[cfg(test)]
fn inspector_fields(s: &State) -> Vec<(String, String)> {
    let Some(document) = s.document.as_ref() else {
        return Vec::new();
    };
    project_inspector_fields_with_registry(
        document,
        s.selected,
        &s.selected_nodes,
        s.preset_keep_rect,
        &s.registry,
    )
    .into_iter()
    .map(|field| (field.label, field.value))
    .collect()
}
/// 仅将持有本地有效租约的运行几何转换为显式领域 Slot。
fn lower_layout_tool(
    s: &State,
    key: &str,
    value: &str,
    lease: Option<PreviewGeneration>,
) -> Result<Vec<(UiNodeId, StoredSlot)>, String> {
    let fail = || "布局几何已过期、父基准未定或转换无法保持矩形；原值未变".to_string();
    if s.read_only || s.busy || s.selected_nodes.is_empty() {
        return Err(fail());
    }
    let doc = s.document.as_ref().ok_or_else(fail)?;
    let geometry = s
        .preview
        .as_ref()
        .and_then(|p| p.geometry())
        .ok_or_else(fail)?;
    if Some(geometry.generation) != lease
        || geometry.document_revision != s.revision
        || geometry.viewport != s.viewport
    {
        return Err(fail());
    }
    let preset = match value.trim() {
        "左上" => Some([Some(0.), Some(0.)]),
        "上中" => Some([Some(0.5), Some(0.)]),
        "右上" => Some([Some(1.), Some(0.)]),
        "左中" => Some([Some(0.), Some(0.5)]),
        "居中" => Some([Some(0.5), Some(0.5)]),
        "右中" => Some([Some(1.), Some(0.5)]),
        "左下" => Some([Some(0.), Some(1.)]),
        "下中" => Some([Some(0.5), Some(1.)]),
        "右下" => Some([Some(1.), Some(1.)]),
        "横拉伸" => Some([None, Some(0.5)]),
        "纵拉伸" => Some([Some(0.5), None]),
        "全拉伸" => Some([None, None]),
        _ => None,
    };
    let mut edits = Vec::new();
    for id in &s.selected_nodes {
        let mut slot = *doc.layout(*id).ok_or_else(fail)?;
        let node = geometry
            .nodes
            .get(id)
            .filter(|node| node.visible)
            .ok_or_else(fail)?;
        let parent = node.parent_content_rect;
        let bounds = node.actual_bounds;
        if ![bounds.width(), bounds.height()]
            .iter()
            .all(|v| v.is_finite() && *v >= 0.)
            || parent.is_some_and(|rect| {
                ![rect.width(), rect.height()]
                    .iter()
                    .all(|v| v.is_finite() && *v >= 0.)
            })
        {
            return Err(fail());
        }
        if key == "锚点预设" {
            let parent = parent.ok_or_else(fail)?;
            let StoredSlot::Anchor { item, x, y, pivot } = &mut slot else {
                return Err("锚点预设仅支持 Anchor 父容器".into());
            };
            let axes = preset.ok_or_else(|| "请输入列出的九点锚点或拉伸预设名称".to_string())?;
            for (index, axis) in [(0, x), (1, y)] {
                let (begin, size, origin, basis) = if index == 0 {
                    (bounds.min.x, bounds.width(), parent.min.x, parent.width())
                } else {
                    (bounds.min.y, bounds.height(), parent.min.y, parent.height())
                };
                if basis <= 0. {
                    return Err(fail());
                }
                let margin_start = item.margin[index];
                let margin_end = item.margin[index + 2];
                *axis = if let Some(at) = axes[index] {
                    pivot[index] = at;
                    StoredAnchorAxis::Point {
                        at,
                        offset: if s.preset_keep_rect {
                            begin - origin - at * basis + at * (size + margin_start + margin_end)
                                - margin_start
                        } else {
                            0.
                        },
                    }
                } else {
                    pivot[index] = 0.5;
                    StoredAnchorAxis::Stretch {
                        min: 0.,
                        max: 1.,
                        start_inset: if s.preset_keep_rect {
                            begin - origin - margin_start
                        } else {
                            0.
                        },
                        end_inset: if s.preset_keep_rect {
                            origin + basis - begin - size - margin_end
                        } else {
                            0.
                        },
                    }
                };
                let length = if index == 0 {
                    &mut item.width
                } else {
                    &mut item.height
                };
                *length = if axes[index].is_none() {
                    StoredLength::Auto
                } else if s.preset_keep_rect {
                    StoredLength::Pixels(size)
                } else {
                    *length
                };
            }
        } else {
            let width = key == "宽度单位";
            if let StoredSlot::Anchor { x, y, .. } = &slot
                && matches!(if width { x } else { y }, StoredAnchorAxis::Stretch { .. })
            {
                return Err("拉伸轴由锚点决定尺寸，请先切换为单点锚点".into());
            }
            if let StoredSlot::Linear { grow, .. } = slot {
                let parent_tag = doc
                    .parent_of(*id)
                    .and_then(|parent| doc.node(parent))
                    .map(|parent| parent.tag.as_str());
                if grow > 0.
                    && !value.trim().eq_ignore_ascii_case("auto")
                    && ((width && parent_tag == Some("HBox"))
                        || (!width && parent_tag == Some("VBox")))
                {
                    return Err(
                        "Grow 权重与固定主轴尺寸冲突，请先把扩展权重设为 0；原值未变".into(),
                    );
                }
            }
            let item =
                item_mut(&mut slot).ok_or_else(|| "Content Slot 没有可转换尺寸".to_string())?;
            let (length, size, basis) = if width {
                (
                    &mut item.width,
                    bounds.width(),
                    parent.map(|rect| rect.width()),
                )
            } else {
                (
                    &mut item.height,
                    bounds.height(),
                    parent.map(|rect| rect.height()),
                )
            };
            *length = match value.trim().to_ascii_lowercase().as_str() {
                "auto" => StoredLength::Auto,
                "px" => StoredLength::Pixels(size),
                "%" => StoredLength::Percent(
                    size / basis.filter(|basis| *basis > 0.).ok_or_else(fail)?,
                ),
                _ => return Err("单位必须是 px、% 或 Auto；零或未定父基准无法转换".into()),
            };
        }
        slot.to_eui().map_err(|_| fail())?;
        edits.push((*id, slot));
    }
    // 每个候选都由真实布局引擎校验，包括线性布局对兄弟节点的影响。
    let mut candidate = (**doc).clone();
    candidate
        .set_layouts(edits.clone(), &s.registry, LayoutBudget::default())
        .map_err(|error| error.to_string())?;
    let mut preview = LayoutPreview::build_with_shared_resources_and_theme(
        &candidate,
        s.revision,
        &s.registry,
        LayoutBudget::default(),
        s.font.clone(),
        s.images.clone(),
        s.theme,
    )
    .map_err(|error| error.to_string())?;
    preview
        .arrange(s.viewport)
        .map_err(|error| error.to_string())?;
    if (key == "锚点预设" && s.preset_keep_rect)
        || (key != "锚点预设" && !value.trim().eq_ignore_ascii_case("auto"))
    {
        let after = preview.geometry().ok_or_else(fail)?;
        for id in &s.selected_nodes {
            let before = geometry.nodes.get(id).ok_or_else(fail)?.actual_bounds;
            let after = after.nodes.get(id).ok_or_else(fail)?.actual_bounds;
            if (after.min - before.min).length() > 0.02 || (after.max - before.max).length() > 0.02
            {
                return Err(fail());
            }
        }
    }
    Ok(edits)
}
fn attribute_edits(
    state: &State,
    field: &str,
    value: Option<&str>,
) -> Result<Vec<ui_editor::author_commands::UiPropertyEdit>, String> {
    use ui_editor::author_commands::{MAX_PROPERTY_EDITS, UiPropertyEdit};
    use ui_editor::{LayoutProperty, LayoutPropertyDelta, LayoutPropertyValue};
    let key = field.strip_prefix("attribute.").ok_or("不是控件属性")?;
    let document = state.document.as_ref().ok_or("未打开 UI 文档")?;
    let targets = if state.selected_nodes.is_empty() {
        vec![state.selected.ok_or("未选择控件")?]
    } else {
        state.selected_nodes.clone()
    };
    let mut candidate = (**document).clone();
    let mut edits = Vec::new();
    for target in targets {
        let node = document.nodes.get(&target).ok_or("控件目标已失效")?;
        if !crate::inspector_schema::attribute_is_supported(&state.registry, &node.tag, key) {
            return Err("所选控件不共同支持此属性".into());
        }
        let new_value = value.map(str::to_owned);
        LayoutPropertyDelta::prepare(
            &candidate,
            target,
            LayoutProperty::Attribute(key.into()),
            LayoutPropertyValue::Attribute(new_value.clone()),
        )
        .map_err(|error| error.to_string())?
        .apply(&mut candidate)
        .map_err(|error| error.to_string())?;
        edits.push(UiPropertyEdit {
            node: target,
            property: format!("attribute.{key}"),
            value: new_value.map_or(
                cell_semantics::SemanticValue::Null,
                cell_semantics::SemanticValue::Text,
            ),
        });
    }
    if edits.len() > MAX_PROPERTY_EDITS {
        return Err("本次属性修改超过 256 项预算".into());
    }
    let lowered = candidate
        .to_ir(&state.registry, LayoutBudget::default())
        .map_err(|error| error.to_string())?;
    let styles =
        eui::StyleSheet::parse(&candidate.stylesheet).map_err(|error| error.to_string())?;
    lowered
        .document
        .build_with_theme(&styles, &state.registry, &state.theme)
        .map_err(|error| error.to_string())?;
    Ok(edits)
}

fn property_edit(key: &str, value: &str) -> Option<(String, cell_semantics::SemanticValue)> {
    use cell_semantics::SemanticValue;
    Some(match key {
        "名称" => ("name".into(), SemanticValue::Text(value.into())),
        "文本" => ("text".into(), SemanticValue::Text(value.into())),
        "单元尺寸" => {
            let raw = value.trim();
            if raw.eq_ignore_ascii_case("auto") {
                ("attribute.cell-size".into(), SemanticValue::Null)
            } else {
                let parts = raw
                    .split_whitespace()
                    .map(str::parse::<f32>)
                    .collect::<Result<Vec<_>, _>>()
                    .ok()?;
                if parts.len() != 2 || !parts.iter().all(|v| v.is_finite() && *v >= 0.) {
                    return None;
                }
                (
                    "attribute.cell-size".into(),
                    SemanticValue::Text(format!("{} {}", parts[0], parts[1])),
                )
            }
        }
        "容器列数" => {
            let columns = value.trim().parse::<u32>().ok()?;
            if !(1..=65536).contains(&columns) {
                return None;
            }
            (
                "attribute.columns".into(),
                SemanticValue::Text(columns.to_string()),
            )
        }
        "可见" => (
            "visible".into(),
            SemanticValue::Bool(match value.trim() {
                "true" | "是" => true,
                "false" | "否" => false,
                _ => return None,
            }),
        ),
        _ => return None,
    })
}
fn incoming(s: &State) -> Option<StoredSlot> {
    let d = s.document.as_ref()?;
    let id = s.selected?;
    let parent = d.parent_of(id)?;
    d.nodes
        .get(&parent)?
        .children
        .iter()
        .find(|c| c.child == id)
        .map(|c| c.slot)
}
fn item_mut(slot: &mut StoredSlot) -> Option<&mut StoredItemLayout> {
    match slot {
        StoredSlot::Content {} => None,
        StoredSlot::Anchor { item, .. }
        | StoredSlot::Overlay { item, .. }
        | StoredSlot::Linear { item, .. }
        | StoredSlot::Grid { item, .. }
        | StoredSlot::Wrap { item }
        | StoredSlot::Dock { item, .. } => Some(item),
    }
}
#[cfg(test)]
fn edit_field(slot: StoredSlot, label: &str, value: &str) -> Option<StoredSlot> {
    let field = slot_field_specs(slot)
        .into_iter()
        .find(|field| field.label == label)?;
    ui_editor::slot_inspector::parse_slot_field(slot, &field.key, value)
}
impl Widget for AuthorView {
    fn collect_icon_requests(&self, collector: &mut eui::IconRequestCollector) {
        if self.palette_controls.is_some() {
            return;
        }
        for (icon, bounds) in self.header_icons() {
            collector.request(&icon, bounds);
        }
        let state = self.state.borrow();
        for (index, icon) in self.hierarchy_row_icons(&state).iter().enumerate() {
            let bounds = self.row_icon_bounds(index);
            if bounds.max.y > self.bounds.min.y + 36. && bounds.min.y < self.bounds.max.y {
                collector.request(icon, bounds);
            }
        }
    }

    fn apply_theme(&mut self, theme: &eui::Theme) {
        if let Err(error) = (UiAuthorViews {
            state: self.state.clone(),
        })
        .set_theme(*theme)
        {
            self.state.borrow_mut().error = Some(error);
        }
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(260., 500.)
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn layout_support(&self) -> LayoutSupport {
        LayoutSupport::Slot
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.local_dirty = true;
        }
        if let Some(palette) = &mut self.palette_controls {
            palette.arrange_in_slot(rect);
        }
        if matches!(self.kind, Kind::Canvas) {
            let mut state = self.state.borrow_mut();
            state.canvas_origin = rect.min;
            state.canvas_bounds = rect;
            // 容器在最终布局前可能先产生尺寸为零的中间 Slot。确定正的最终尺寸前，
            // 保留内层视口及剪贴板租约；实际隐藏边界仍限制所有运行输入。
            if rect.width() > 0.0 && rect.height() > 0.0 {
                state.canvas_viewport_known = true;
                if state.canvas_size_mode == UiCanvasSizeMode::Fullscreen {
                    update_viewport(&mut state, Vec2::new(rect.width(), rect.height()));
                }
            }
        }
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(palette) = &self.palette_controls {
            visitor(palette);
        }
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(palette) = &mut self.palette_controls {
            visitor(palette);
        }
    }
    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.bounds)
    }
    fn semantics(&self) -> eui::WidgetSemantics {
        let s = self.state.borrow();
        let (role, label, description) = match self.kind {
            Kind::Hierarchy => (
                eui::SemanticsRole::Tree,
                "UI 层级",
                "上下方向键选择节点；Home 和 End 选择首末节点",
            ),
            Kind::Palette => (
                eui::SemanticsRole::List,
                "UI 组件库",
                "上下方向键选择组件，Enter 添加到选中容器",
            ),
            Kind::Canvas => (eui::SemanticsRole::Group, "UI 画布", "UI 作者画布"),
        };
        eui::WidgetSemantics {
            role,
            label: Some(label.into()),
            description: Some(description.into()),
            read_only: s.read_only || s.busy,
            ..Default::default()
        }
    }
    fn semantics_children(&self) -> Vec<eui::SemanticsNode> {
        if matches!(self.kind, Kind::Canvas) {
            return preview_semantics::children(self);
        }

        if self.palette_controls.is_some() {
            return Vec::new();
        }
        let s = self.state.borrow();
        let mut rows: Vec<_> = match self.kind {
            Kind::Hierarchy => self
                .rows(&s)
                .into_iter()
                .map(|(label, node)| {
                    (
                        format!("node:{node:?}"),
                        label,
                        None,
                        node == s.selected,
                        eui::SemanticsRole::TreeItem,
                    )
                })
                .collect(),
            Kind::Palette => s
                .palette
                .iter()
                .enumerate()
                .map(|(index, tag)| {
                    (
                        format!(
                            "palette:{:?}:{:?}:{}:{tag}",
                            s.document.as_ref().map(|document| document.root),
                            s.selected,
                            s.revision
                        ),
                        tag.clone(),
                        None,
                        index == self.keyboard_row,
                        eui::SemanticsRole::Button,
                    )
                })
                .collect(),
            Kind::Canvas => Vec::new(),
        };
        let node_rows = rows.len();
        if matches!(self.kind, Kind::Hierarchy) {
            rows.extend(AUTHOR_COMMANDS.iter().enumerate().map(|(index, label)| {
                (
                    format!("command:{:?}:{}:{index}", s.selected, s.revision),
                    (*label).into(),
                    None,
                    self.keyboard_row == node_rows + index,
                    eui::SemanticsRole::Button,
                )
            }));
        }
        rows.into_iter()
            .enumerate()
            .map(|(index, (key, label, value, selected, role))| {
                let id = eui::virtual_semantics_id(self.id, &key);
                let y = self.bounds.min.y + 42. + index as f32 * 26. - self.scroll;
                let interactive = if matches!(self.kind, Kind::Hierarchy) {
                    index < node_rows || hierarchy_command(&s, index - node_rows).is_some()
                } else if matches!(self.kind, Kind::Palette) {
                    palette_command(&s, index).is_some()
                } else {
                    !s.read_only && !s.busy && !matches!(label.as_str(), "布局工具" | "移入规则")
                };
                eui::SemanticsNode {
                    id,
                    owner: self.id,
                    clips_children: false,
                    bounds: Rect::from_min_max(
                        Vec2::new(self.bounds.min.x, y),
                        Vec2::new(self.bounds.max.x, y + 26.),
                    ),
                    enabled: interactive,
                    focused: selected,
                    semantics: eui::WidgetSemantics {
                        role,
                        label: Some(label),
                        value,
                        selected: Some(selected),
                        read_only: s.read_only || s.busy,
                        actions: if interactive {
                            vec![
                                eui::SemanticsActionKind::Focus,
                                eui::SemanticsActionKind::Activate,
                            ]
                        } else {
                            vec![]
                        },
                        ..Default::default()
                    },
                    children: vec![],
                }
            })
            .collect()
    }
    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &eui::SemanticsAction,
    ) -> Option<eui::WidgetUpdate> {
        if self.state.borrow().surface != UiAuthorSurface::Layout {
            return None;
        }
        if matches!(self.kind, Kind::Canvas) {
            return preview_semantics::perform(self, target, action);
        }

        if !matches!(
            action,
            eui::SemanticsAction::Focus | eui::SemanticsAction::Activate
        ) {
            return None;
        }
        let index = self
            .semantics_children()
            .iter()
            .position(|node| node.id == target && node.enabled)?;
        let state = self.state.clone();
        let mut s = state.borrow_mut();
        match self.kind {
            Kind::Hierarchy => {
                let rows = self.rows(&s);
                self.keyboard_row = index;
                if let Some((_, node)) = rows.get(index) {
                    Self::select(&mut s, *node, Default::default());
                } else if *action == eui::SemanticsAction::Activate {
                    let action = hierarchy_command(&s, index - rows.len())?;
                    s.actions.push(action);
                }
            }
            Kind::Palette => {
                self.keyboard_row = index;
                self.keyboard_revision = Some(s.revision);
                if *action == eui::SemanticsAction::Activate {
                    let command = palette_command(&s, index)?;
                    s.actions.push(command);
                }
            }
            _ => return None,
        }
        s.epoch = s.epoch.wrapping_add(1);
        self.reveal_row(index);
        Some(eui::WidgetUpdate {
            focus_requested: true,
            layout_requested: true,
            ..Default::default()
        })
    }
    fn semantics_focus_target(&self) -> Option<WidgetId> {
        None
    }
    fn is_focusable(&self) -> bool {
        true
    }
    fn is_dirty(&self) -> bool {
        self.local_dirty || self.painted_epochs != self.state.borrow().paint_epochs(self.kind)
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.is_dirty() {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.local_dirty = false;
        self.painted_epochs = self.state.borrow().paint_epochs(self.kind);
        if let Some(palette) = &mut self.palette_controls {
            palette.mark_clean();
        }
    }
    fn needs_frame(&self) -> bool {
        let s = self.state.borrow();
        matches!(self.kind, Kind::Canvas)
            && s.surface == UiAuthorSurface::Layout
            && s.mode == UiAuthorMode::Preview
            && s.preview.as_ref().is_some_and(|p| p.scene().needs_frame())
    }
    fn update_frame(&mut self, delta_seconds: f32, _: eui::MotionTheme) -> eui::WidgetUpdate {
        let stale_transient = {
            let state = self.state.borrow();
            self.drag.is_none()
                && self.transient.is_some()
                && (self.transient_revision != Some(state.revision)
                    || !state.inspector.pending_canvas())
        };
        if stale_transient {
            self.clear_transient();
            self.local_dirty = true;
        }
        if self
            .drag
            .as_ref()
            .is_some_and(|drag| !Self::valid_drag(&self.state.borrow(), drag))
        {
            self.state.borrow_mut().set_inspector_draft(&[]);
            self.drag = None;
            self.clear_transient();
            self.local_dirty = true;
        }
        if self.needs_frame() {
            let mut s = self.state.borrow_mut();
            let viewport = s.viewport;
            let pointer = s.preview_pointer;
            let modifiers = s.preview_modifiers;
            if let Some(p) = &mut s.preview
                && let Ok(frame) = p.update(
                    viewport,
                    eui::UiInput {
                        pointer,
                        modifiers,
                        delta_seconds,
                        ..Default::default()
                    },
                )
            {
                s.collect_platform(frame);
            }
        }
        eui::WidgetUpdate::default()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn render(&self, r: &mut Renderer) {
        if let Some(palette) = &self.palette_controls {
            r.render_widget(palette);
            return;
        }
        let s = self.state.borrow();
        r.draw_rect(self.bounds, Some(Color32::from_rgb(28, 30, 35)), None);
        r.push_clip(self.bounds);
        if !matches!(self.kind, Kind::Canvas) {
            let title = if matches!(self.kind, Kind::Hierarchy) {
                "层级 · UI"
            } else if matches!(self.kind, Kind::Palette) {
                "组件库 · UI"
            } else {
                "属性 · 布局"
            };
            let title = if s.busy {
                format!("{title} · 处理中")
            } else if s.read_only {
                format!("{title} · 只读")
            } else {
                title.into()
            };
            r.draw_text(
                self.bounds.min + Vec2::new(34., 9.),
                &title,
                Color32::from_rgb(225, 228, 235),
                13.,
                None,
            );
        }
        for (icon, bounds) in self.header_icons() {
            r.draw_icon(&icon, bounds, Color32::from_rgb(187, 194, 206));
        }
        let row_icons = self.hierarchy_row_icons(&s);
        let draw_row = |r: &mut Renderer, index: usize, label: &str, selected: bool| {
            let y = self.bounds.min.y + 42. + index as f32 * 26. - self.scroll;
            let top = (y - 3.).max(self.bounds.min.y + 36.);
            let bottom = (y + 22.).min(self.bounds.max.y);
            if bottom <= top {
                return;
            }
            r.push_clip(Rect::from_min_max(
                Vec2::new(self.bounds.min.x + 4., top),
                Vec2::new(self.bounds.max.x - 4., bottom),
            ));
            if selected {
                r.draw_rect(
                    Rect::from_min_max(
                        Vec2::new(self.bounds.min.x + 4., y - 3.),
                        Vec2::new(self.bounds.max.x - 4., y + 22.),
                    ),
                    Some(Color32::from_rgb(48, 66, 93)),
                    None,
                );
            }
            let icon = row_icons.get(index);
            if let Some(icon) = icon {
                r.draw_icon(
                    icon,
                    self.row_icon_bounds(index),
                    Color32::from_rgb(187, 194, 206),
                );
            }
            r.draw_text(
                Vec2::new(
                    self.bounds.min.x + if icon.is_some() { 34. } else { 12. },
                    y,
                ),
                &label.replace(['\n', '\r'], " "),
                Color32::from_rgb(187, 194, 206),
                12.,
                None,
            );
            r.pop_clip();
        };
        match self.kind {
            Kind::Hierarchy => {
                let rows = self.rows(&s);
                for (i, (label, id)) in rows.iter().enumerate() {
                    draw_row(
                        r,
                        i,
                        label,
                        id.is_some_and(|id| s.selected_nodes.contains(&id)),
                    );
                }
                let n = rows.len();
                for (index, label) in AUTHOR_COMMANDS.iter().enumerate() {
                    let label = if hierarchy_command(&s, index).is_some() {
                        (*label).to_owned()
                    } else {
                        format!("{label} · 不可用")
                    };
                    draw_row(r, n + index, &label, self.keyboard_row == n + index);
                }
            }
            Kind::Palette => {
                for (i, tag) in s.palette.iter().enumerate() {
                    draw_row(r, i, tag, self.keyboard_row == i);
                }
            }
            Kind::Canvas => {
                let viewport = self.bounds;
                let design_mode = s.mode == UiAuthorMode::Design;
                if design_mode {
                    self.render_canvas_grid(r, &s);
                }
                let displayed = self
                    .transient
                    .as_ref()
                    .filter(|_| self.transient_revision == Some(s.revision))
                    .or(s.preview.as_ref());
                if let Some(p) = displayed {
                    let _ = r.render_scaled_translated_clipped(
                        viewport,
                        viewport.min + s.pan,
                        s.zoom,
                        |r| r.render_scene_root(p.scene()),
                    );
                    if design_mode && let Some(g) = p.geometry() {
                        if let Some(document) = &s.document {
                            let to_screen = |rect: Rect| {
                                Rect::from_min_max(
                                    viewport.min + s.pan + rect.min * s.zoom,
                                    viewport.min + s.pan + rect.max * s.zoom,
                                )
                            };
                            if let Some(root) = g.nodes.get(&document.root) {
                                r.draw_rect(
                                    to_screen(root.actual_bounds),
                                    None,
                                    Some(StrokeStyle::new(Color32::from_rgb(109, 126, 149), 1.)),
                                );
                            }
                            let hover = (!s.show_layout_bounds)
                                .then(|| {
                                    self.hovered_layout_container(&s, p, g, self.layout_hover_point)
                                })
                                .flatten();
                            let mut draw_container = |id: UiNodeId| {
                                if id == document.root || s.selected_nodes.contains(&id) {
                                    return;
                                }
                                if let Some(node) = g.nodes.get(&id).filter(|node| node.visible) {
                                    r.push_clip(to_screen(node.clip_rect));
                                    Self::draw_dashed_rect(
                                        r,
                                        to_screen(node.actual_bounds),
                                        Color32::from_rgb(122, 142, 168).with_alpha(145),
                                    );
                                    r.pop_clip();
                                }
                            };
                            if s.show_layout_bounds {
                                for (&id, node) in &document.nodes {
                                    if Self::is_layout_container(&s, node) {
                                        draw_container(id);
                                    }
                                }
                            } else if let Some(id) = hover {
                                draw_container(id);
                            }
                        }
                        for n in s
                            .selected_nodes
                            .iter()
                            .filter_map(|id| g.nodes.get(id))
                            .filter(|node| node.visible)
                        {
                            r.push_clip(Rect::from_min_max(
                                viewport.min + s.pan + n.clip_rect.min * s.zoom,
                                viewport.min + s.pan + n.clip_rect.max * s.zoom,
                            ));
                            let b = Rect::from_min_max(
                                viewport.min + s.pan + n.actual_bounds.min * s.zoom,
                                viewport.min + s.pan + n.actual_bounds.max * s.zoom,
                            );
                            r.draw_rect(
                                b,
                                None,
                                Some(StrokeStyle::new(Color32::from_rgb(86, 157, 255), 1.)),
                            );
                            r.draw_rect(
                                Rect::from_min_max(
                                    b.max - Vec2::splat(4.),
                                    b.max + Vec2::splat(4.),
                                ),
                                Some(Color32::from_rgb(86, 157, 255)),
                                None,
                            );
                            r.pop_clip();
                        }
                    }
                } else {
                    draw_row(r, 1, "在 Project 中打开 UI 布局资源", false);
                }
                if design_mode {
                    self.render_canvas_rulers(r, &s);
                }
                if let Some(error) = s.host_error.as_ref().or(s.error.as_ref()) {
                    draw_row(r, 2, error, false);
                }
            }
        }
        r.pop_clip();
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if self.palette_controls.is_some() {
            return;
        }
        let before = {
            let s = self.state.borrow();
            (
                s.selected,
                s.selected_nodes.clone(),
                s.mode,
                s.pan,
                s.zoom,
                s.error.clone(),
            )
        };
        let local_before = (
            self.scroll,
            self.drag
                .as_ref()
                .map(|d| (d.node, d.group_current.clone())),
        );
        self.process_event(ctx, event);
        let mut s = self.state.borrow_mut();
        let after = (
            s.selected,
            s.selected_nodes.clone(),
            s.mode,
            s.pan,
            s.zoom,
            s.error.clone(),
        );
        let local_after = (
            self.scroll,
            self.drag
                .as_ref()
                .map(|d| (d.node, d.group_current.clone())),
        );
        if before != after {
            s.epoch = s.epoch.wrapping_add(1);
        }
        if local_before != local_after {
            self.local_dirty = true;
        }
        if before != after
            || local_before != local_after
            || self.painted_epochs != s.paint_epochs(self.kind)
        {
            ctx.request_paint();
        }
    }
}
impl AuthorView {
    fn process_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.current_target() != self.id {
            return;
        }
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        let shared = self.state.clone();
        let mut s = shared.borrow_mut();
        if s.surface != UiAuthorSurface::Layout {
            ctx.release_pointer();
            return;
        }
        let preview_event = matches!(self.kind, Kind::Canvas) && s.mode == UiAuthorMode::Preview;
        if preview_event {
            self.layout_hover_point = None;
            s.canvas_origin = self.bounds.min;
            if let UiEventKind::Focus(f) = &event.kind {
                s.preview_focused = f.kind == UiFocusEventKind::In;
            }
            let mut input = eui::UiInput::default();
            let keyboard_or_command = matches!(
                event.kind,
                UiEventKind::Key(_)
                    | UiEventKind::Text(_)
                    | UiEventKind::Ime(_)
                    | UiEventKind::Command(_)
            );
            let positive_canvas = self.bounds.width() > 0.0 && self.bounds.height() > 0.0;
            if !positive_canvas {
                ctx.stop_propagation();
                return;
            }
            if keyboard_or_command {
                let active = s.preview_host_window_focused && ctx.is_focused();
                s.preview_focused = active;
                input.window_focused = Some(active);
                if !active {
                    // 保留的逻辑焦点不等于系统窗口激活；失焦时停用，
                    // 不转发任何编辑或剪贴板命令。
                    let viewport = s.viewport;
                    if let Some(preview) = &mut s.preview
                        && let Ok(frame) = preview.update(viewport, input)
                    {
                        s.collect_platform(frame);
                    }
                    ctx.stop_propagation();
                    return;
                }
            }
            if let Some(pointer) = editor_input::pointer(event) {
                let point = self.point(pointer.position, &s);
                input.pointer = Some(eui::PointerState {
                    position: point,
                    pressed: pointer.pressed,
                    released: pointer.phase == editor_input::PointerPhase::End,
                });
                input.pointer_pressed = pointer.phase == editor_input::PointerPhase::Begin;
                input.modifiers = pointer.modifiers;
                if input.pointer_pressed {
                    s.preview_focused = true;
                    input.window_focused = Some(true);
                    ctx.request_focus();
                    ctx.capture_pointer();
                }
                if matches!(
                    pointer.phase,
                    editor_input::PointerPhase::End | editor_input::PointerPhase::Cancel
                ) {
                    ctx.release_pointer();
                }
                if pointer.phase == editor_input::PointerPhase::Cancel {
                    input.window_focused = Some(false);
                }
            } else if let Some(wheel) = editor_input::wheel(event) {
                input.pointer = Some(eui::PointerState {
                    position: self.point(wheel.position, &s),
                    pressed: false,
                    released: false,
                });
                input.scroll_delta = wheel.delta / s.zoom;
            } else if editor_input::is_key_event(event) {
                if let Some(modifiers) = editor_input::key_modifiers(event) {
                    input.modifiers = modifiers;
                }
                input.cancel = editor_input::key(event) == Some(editor_input::KeyIntent::Cancel);
                input.activate = matches!(
                    editor_input::key(event),
                    Some(editor_input::KeyIntent::Confirm | editor_input::KeyIntent::Activate)
                );
            } else if matches!(&event.kind, UiEventKind::Focus(f) if f.kind == UiFocusEventKind::In)
            {
                input.window_focused = Some(true);
            } else if editor_input::is_focus_out(event) {
                input.window_focused = Some(false);
            }
            if editor_input::pointer(event).is_some() || editor_input::wheel(event).is_some() {
                s.preview_pointer = input.pointer.map(|mut p| {
                    p.released = false;
                    p
                });
            } else {
                input.pointer = s.preview_pointer;
            }
            if editor_input::is_key_event(event) || editor_input::pointer(event).is_some() {
                s.preview_modifiers = input.modifiers;
            } else {
                input.modifiers = s.preview_modifiers;
            }
            if input.window_focused == Some(false) {
                s.preview_focused = false;
                s.preview_pointer = None;
                input.pointer = None;
            }
            let viewport = s.viewport;
            if let Some(p) = &mut s.preview {
                let result = if matches!(
                    event.kind,
                    UiEventKind::Key(_)
                        | UiEventKind::Text(_)
                        | UiEventKind::Ime(_)
                        | UiEventKind::Command(_)
                ) {
                    p.update_event(viewport, input, event.kind.clone())
                } else {
                    p.update(viewport, input)
                };
                if let Ok(frame) = result {
                    s.collect_platform(frame);
                }
            }

            ctx.stop_propagation();
            return;
        }

        if self.drag.as_ref().is_some_and(|d| !Self::valid_drag(&s, d)) {
            s.set_inspector_draft(&[]);
            self.drag = None;
            self.clear_transient();
        }
        let cancel = key_action(&s, event, UiAuthorKeyAction::Cancel);
        if cancel || matches!(&event.kind,UiEventKind::Focus(f) if f.kind==UiFocusEventKind::Out) {
            if self.drag.take().is_some() || (cancel && matches!(self.kind, Kind::Canvas)) {
                s.set_inspector_draft(&[]);
            }
            if !s.inspector.pending_canvas() {
                self.clear_transient();
            }
            ctx.release_pointer();

            return;
        }
        if editor_input::is_key_event(event) {
            let key_modifiers = editor_input::key_modifiers(event).unwrap_or_default();
            if !matches!(self.kind, Kind::Canvas) {
                let count = match self.kind {
                    Kind::Hierarchy => self.rows(&s).len() + 3,
                    Kind::Palette => s.palette.len(),
                    Kind::Canvas => unreachable!(),
                };
                let current = if matches!(self.kind, Kind::Hierarchy)
                    && self.keyboard_row < count.saturating_sub(3)
                {
                    self.rows(&s)
                        .iter()
                        .position(|(_, node)| *node == s.selected)
                        .unwrap_or(self.keyboard_row)
                } else {
                    self.keyboard_row
                };
                let next = if key_action(&s, event, UiAuthorKeyAction::NavigateUp) {
                    Some(current.saturating_sub(1))
                } else if key_action(&s, event, UiAuthorKeyAction::NavigateDown) {
                    Some((current + 1).min(count.saturating_sub(1)))
                } else if key_action(&s, event, UiAuthorKeyAction::NavigateHome) {
                    Some(0)
                } else if key_action(&s, event, UiAuthorKeyAction::NavigateEnd) {
                    Some(count.saturating_sub(1))
                } else {
                    None
                };
                if let Some(row) = next.filter(|_| count > 0) {
                    self.keyboard_row = row;
                    self.keyboard_revision = Some(s.revision);
                    if matches!(self.kind, Kind::Hierarchy)
                        && let Some((_, node)) = self.rows(&s).get(row)
                    {
                        Self::select(&mut s, *node, key_modifiers);
                    }
                    self.reveal_row(row);
                    ctx.stop_propagation();
                    return;
                }
                if key_action(&s, event, UiAuthorKeyAction::Confirm)
                    && matches!(self.kind, Kind::Hierarchy)
                    && self.keyboard_revision == Some(s.revision)
                {
                    if let Some(index) = self.keyboard_row.checked_sub(self.rows(&s).len())
                        && let Some(action) = hierarchy_command(&s, index)
                    {
                        s.actions.push(action);
                    }
                    ctx.stop_propagation();
                    return;
                }
                if key_action(&s, event, UiAuthorKeyAction::Confirm)
                    && matches!(self.kind, Kind::Palette)
                    && self.keyboard_revision == Some(s.revision)
                {
                    if let Some(action) = palette_command(&s, self.keyboard_row) {
                        s.actions.push(action);
                    }
                    ctx.stop_propagation();
                    return;
                }
            }
            if key_action(&s, event, UiAuthorKeyAction::Delete)
                && !s.input_actions.author_shortcuts_managed
                && !s.read_only
                && !s.busy
                && !s.selected_nodes.is_empty()
            {
                let revision = s.revision;
                let nodes = s.selected_nodes.clone();
                s.actions
                    .push(UiAuthorAction::DeleteMany { nodes, revision });
            }
        }
        if let Some(wheel) = editor_input::wheel(event) {
            match self.kind {
                Kind::Canvas if s.canvas_wheel_routed => {}
                Kind::Canvas => {
                    // 编辑画布采用直接操纵：视图跟随手势运动，
                    // 而归一化滚轮增量描述的是滚动方向。
                    s.pan -= wheel.delta;
                    s.pan_inertia.push(-wheel.delta, 1. / 60.);
                    if self.drag.take().is_some() {
                        s.set_inspector_draft(&[]);
                    }
                    self.clear_transient();
                }
                _ => {
                    self.scroll = (self.scroll - wheel.delta.y).max(0.);
                }
            }

            ctx.stop_propagation();
        }
        let Some(pointer) = editor_input::pointer(event) else {
            return;
        };
        if matches!(self.kind, Kind::Canvas) {
            use editor_input::PointerPhase::{Begin, Cancel, End, Enter, Leave, Update};
            let point = match pointer.phase {
                Enter | End => Some(pointer.position),
                Update if !pointer.pressed => Some(pointer.position),
                Begin | Cancel | Leave | Update => None,
            };
            let previous = std::mem::replace(&mut self.layout_hover_point, point);
            if previous != point
                && !s.show_layout_bounds
                && let Some(preview) = &s.preview
                && let Some(g) = preview.geometry()
                && self.hovered_layout_container(&s, preview, g, previous)
                    != self.hovered_layout_container(&s, preview, g, point)
            {
                self.local_dirty = true;
                ctx.request_paint();
            }
        }
        if pointer.phase == editor_input::PointerPhase::Cancel {
            if self.drag.take().is_some() {
                s.set_inspector_draft(&[]);
            }
            self.clear_transient();
            ctx.release_pointer();
            return;
        }
        if pointer.phase == editor_input::PointerPhase::Begin {
            if matches!(self.kind, Kind::Canvas)
                && s.mode == UiAuthorMode::Design
                && !canvas_content_contains(self.bounds, pointer.position)
            {
                ctx.stop_propagation();
                return;
            }
            ctx.request_focus();
            let local = pointer.position - self.bounds.min;
            let row = ((local.y - 42. + self.scroll) / 26.).floor() as isize;
            match self.kind {
                Kind::Hierarchy => {
                    if row >= 0 {
                        let rows = self.rows(&s);
                        self.keyboard_row = row as usize;
                        self.keyboard_revision = Some(s.revision);
                        if let Some((_, id)) = rows.get(row as usize) {
                            Self::select(&mut s, *id, pointer.modifiers);
                        } else if !s.read_only && !s.busy {
                            let index = row as usize;
                            if index < rows.len() + 3
                                && let Some(action) = hierarchy_command(&s, index - rows.len())
                            {
                                s.actions.push(action);
                            }
                        }
                    }
                }
                Kind::Palette => {
                    if row >= 0 {
                        self.keyboard_row = row as usize;
                        self.keyboard_revision = Some(s.revision);
                        if let Some(action) = palette_command(&s, row as usize) {
                            s.actions.push(action);
                        }
                    }
                }
                Kind::Canvas => {
                    if s.mode == UiAuthorMode::Design {
                        let point = self.point(pointer.position, &s);
                        let hit = s.preview.as_ref().and_then(|p| p.geometry()).and_then(|g| {
                            let doc = s.document.as_ref()?;
                            let n = Self::hit_preview(doc, g, doc.root, point)?;
                            Some((n.node, n.actual_bounds, g.generation))
                        });
                        Self::select(&mut s, hit.map(|h| h.0), pointer.modifiers);
                        if let Some((node, bounds, generation)) = hit
                            && !s.read_only
                            && !s.busy
                            && !s.inspector.pending_canvas()
                            && let Some(slot) = incoming(&s)
                        {
                            let resize =
                                s.selected_nodes.len() == 1 && (point - bounds.max).length() < 12.;
                            let group = selected_move_roots(&s);
                            if !pointer.modifiers.shift
                                && !pointer.modifiers.control
                                && !pointer.modifiers.command
                                && !group.is_empty()
                                && (group
                                    .iter()
                                    .all(|(_, slot)| matches!(slot, StoredSlot::Anchor { .. }))
                                    || resize)
                            {
                                self.drag = Some(Drag {
                                    node,
                                    revision: s.revision,
                                    generation,
                                    view_pan: s.pan,
                                    view_bounds: s.canvas_bounds,
                                    view_zoom: s.zoom,
                                    view_size_mode: s.canvas_size_mode,
                                    view_interaction_generation: s.canvas_interaction_generation,
                                    start: point,
                                    bounds,
                                    slot,
                                    current: slot,
                                    resize,
                                    group_current: group.clone(),
                                    group,
                                    selection: s.selected_nodes.clone(),
                                });
                                ctx.capture_pointer();
                            }
                        }
                    } else {
                        let point = self.point(pointer.position, &s);
                        let viewport = s.viewport;
                        if let Some(preview) = &mut s.preview {
                            let _ = preview.update(
                                viewport,
                                eui::UiInput {
                                    pointer: Some(eui::PointerState {
                                        position: point,
                                        pressed: true,
                                        released: false,
                                    }),
                                    pointer_pressed: true,
                                    ..Default::default()
                                },
                            );
                        }
                    }
                }
            }

            ctx.stop_propagation();
        }
        if pointer.phase == editor_input::PointerPhase::Update {
            let point = self.point(pointer.position, &s);
            if let Some(d) = &mut self.drag {
                let delta = point - d.start;
                d.current = d.slot;
                if d.resize {
                    if let Some(i) = item_mut(&mut d.current) {
                        i.width = StoredLength::Pixels((d.bounds.width() + delta.x).max(0.));
                        i.height = StoredLength::Pixels((d.bounds.height() + delta.y).max(0.));
                    }
                    if let StoredSlot::Anchor { x, y, pivot, .. } = &mut d.current {
                        for (axis, delta, pivot) in [(x, delta.x, pivot[0]), (y, delta.y, pivot[1])]
                        {
                            match axis {
                                StoredAnchorAxis::Point { offset, .. } => *offset += delta * pivot,
                                StoredAnchorAxis::Stretch { end_inset, .. } => *end_inset -= delta,
                            }
                        }
                    }
                } else if let StoredSlot::Anchor { x, y, .. } = &mut d.current {
                    fn shift(a: &mut StoredAnchorAxis, v: f32) {
                        match a {
                            StoredAnchorAxis::Point { offset, .. } => *offset += v,
                            StoredAnchorAxis::Stretch {
                                start_inset,
                                end_inset,
                                ..
                            } => {
                                *start_inset += v;
                                *end_inset -= v;
                            }
                        }
                    }
                    shift(x, delta.x);
                    shift(y, delta.y);
                }
                if let Some(doc) = &s.document {
                    let mut draft = (**doc).clone();
                    d.group_current = if d.resize {
                        vec![(d.node, d.current)]
                    } else {
                        d.group
                            .iter()
                            .map(|(id, slot)| (*id, translated_slot(*slot, delta)))
                            .collect()
                    };
                    if draft
                        .set_layouts(
                            d.group_current.clone(),
                            &s.registry,
                            LayoutBudget::default(),
                        )
                        .is_err()
                    {
                        s.set_inspector_draft(&[]);
                        self.clear_transient();
                        return;
                    }
                    if let Some(preview) = &mut self.transient
                        && preview
                            .apply_layout_slots(&d.group_current, s.viewport)
                            .is_err()
                    {
                        self.transient = None;
                        self.transient_revision = None;
                    }
                    if self.transient.is_none() {
                        self.transient = LayoutPreview::build_with_shared_resources_and_theme(
                            &draft,
                            s.revision,
                            &s.registry,
                            LayoutBudget::default(),
                            s.font.clone(),
                            s.images.clone(),
                            s.theme,
                        )
                        .ok()
                        .and_then(|mut p| p.arrange(s.viewport).ok().map(|_| p));
                        if self.transient.is_some() {
                            self.transient_revision = Some(s.revision);
                        }
                    }
                    if self.transient.is_some() {
                        s.set_inspector_draft(&d.group_current);
                    } else {
                        s.set_inspector_draft(&[]);
                    }
                }
            }
        }
        if pointer.phase == editor_input::PointerPhase::End {
            if let Some(d) = self.drag.take() {
                if Self::valid_drag(&s, &d)
                    && d.group != d.group_current
                    && d.group_current
                        .iter()
                        .all(|(_, slot)| slot.to_eui().is_ok())
                {
                    s.inspector.hand_off_canvas();
                    if d.selection.len() == 1 {
                        let (node, slot) = d.group_current[0];
                        s.actions.push(UiAuthorAction::SetSlot {
                            node,
                            revision: d.revision,
                            generation: Some(d.generation),
                            slot,
                        });
                    } else {
                        s.actions.push(UiAuthorAction::SetSlots {
                            edits: d.group_current,
                            revision: d.revision,
                            generation: Some(d.generation),
                        });
                    }
                } else {
                    s.set_inspector_draft(&[]);
                }
                ctx.release_pointer();
            } else if matches!(self.kind, Kind::Canvas) && s.mode == UiAuthorMode::Preview {
                let point = self.point(pointer.position, &s);
                let viewport = s.viewport;
                if let Some(preview) = &mut s.preview {
                    let _ = preview.update(
                        viewport,
                        eui::UiInput {
                            pointer: Some(eui::PointerState {
                                position: point,
                                pressed: false,
                                released: true,
                            }),
                            ..Default::default()
                        },
                    );
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use eui::{UiInput, UiKey};

    #[test]
    fn time_picker_authoring_uses_the_clock_icon() {
        let tags = ui_editor::layout_document::author_widget_tags(&WidgetFactoryRegistry::new());
        assert!(tags.iter().any(|tag| tag == "TimePicker"));
        assert_eq!(author_widget_icon("TimePicker"), builtin::widgets::CLOCK);
    }

    #[test]
    fn layout_icons_are_specific_and_aliases_keep_their_semantics() {
        let tags = [
            "Panel",
            "Frame",
            "AnchorPanel",
            "OverlayPanel",
            "SizeBox",
            "Visibility",
            "DockPanel",
            "GridPanel",
            "UniformGridPanel",
            "WrapBox",
            "ScrollView",
            "InputNumber",
            "Checkbox",
            "Switch",
        ];
        let mut keys = std::collections::HashSet::new();
        for tag in tags {
            let icon = author_widget_icon(tag);
            assert_ne!(
                icon,
                builtin::editor::NODE,
                "{tag} must not use the node fallback"
            );
            assert!(
                keys.insert(icon.to_string()),
                "{tag} must have a distinct layout identity"
            );
        }
        assert_eq!(
            author_widget_icon("Frame"),
            author_widget_icon("FrameContainer")
        );
        assert_eq!(
            author_widget_icon("Canvas"),
            author_widget_icon("CanvasPanel")
        );
        assert_eq!(
            author_widget_icon("VBox"),
            author_widget_icon("VerticalBox")
        );
        assert_eq!(
            author_widget_icon("HBox"),
            author_widget_icon("HorizontalBox")
        );
        for (tag, icon) in [
            ("BorderBeam", builtin::widgets::BORDER_BEAM),
            ("ColorPicker", builtin::widgets::COLOR_PICKER),
            ("ProgressBar", builtin::widgets::PROGRESS_BAR),
        ] {
            assert_eq!(author_widget_icon(tag), icon);
        }
        let mut icon_registry = cell_icons::IconRegistry::default();
        icon_registry
            .register_pack(builtin::pack().unwrap())
            .unwrap();
        for tag in ui_editor::layout_document::author_widget_tags(&WidgetFactoryRegistry::new()) {
            assert_ne!(
                author_widget_icon(&tag),
                builtin::editor::NODE,
                "{tag} is authorable"
            );
            assert!(
                icon_registry.get(&author_widget_icon(&tag)).is_some(),
                "{tag} must resolve in the actual embedded icon pack"
            );
        }
        assert_eq!(
            author_widget_icon("UnknownExtension"),
            builtin::editor::NODE
        );
    }

    #[test]
    fn ui_basics_managed_delete_never_double_dispatches_canvas_action() {
        let (views, mut scene, node) = canvas_fixture();
        views.set_selection(Some(node));
        scene.update(Vec2::new(600., 400.), Default::default());
        let canvas = views.canvas_widget_id(&scene).unwrap();
        scene.request_focus(canvas);
        scene.update(Vec2::new(600., 400.), Default::default());
        views.set_input_actions(UiAuthorInputActions {
            author_shortcuts_managed: true,
            delete: true,
            ..Default::default()
        });
        for key in [UiKey::Delete, UiKey::Backspace] {
            scene.update_with_event(
                Vec2::new(600., 400.),
                Default::default(),
                UiEventKind::Key(eui::UiKeyEvent {
                    key,
                    repeat_count: 1,
                    modifiers: Default::default(),
                }),
            );
        }
        assert!(views.drain_actions().is_empty());
        views.set_input_actions(UiAuthorInputActions {
            delete: true,
            ..Default::default()
        });
        scene.update_with_event(
            Vec2::new(600., 400.),
            Default::default(),
            UiEventKind::Key(eui::UiKeyEvent {
                key: UiKey::Delete,
                repeat_count: 1,
                modifiers: Default::default(),
            }),
        );
        assert!(
            matches!(views.drain_actions().as_slice(), [UiAuthorAction::DeleteMany { nodes, .. }] if nodes == &[node])
        );
    }

    #[test]
    fn author_hierarchy_semantics_selects_stable_identity_and_rejects_removed_rows() {
        let (views, _, node) = canvas_fixture();
        let mut view = AuthorView::new(Kind::Hierarchy, views.state.clone());
        view.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(300., 200.)));
        assert_eq!(view.semantics().role, eui::SemanticsRole::Tree);
        let rows = view.semantics_children();
        let index = view
            .rows(&views.state.borrow())
            .iter()
            .position(|(_, id)| *id == Some(node))
            .unwrap();
        let id = rows[index].id;
        assert_eq!(view.semantics_children()[index].id, id);
        assert!(
            view.perform_semantics_action(id, &eui::SemanticsAction::Activate)
                .is_some()
        );
        assert_eq!(views.state.borrow().selected, Some(node));
        // 只读作者模式仍允许选择，但写入继续受门禁约束。
        views.state.borrow_mut().read_only = true;
        assert!(
            view.perform_semantics_action(id, &eui::SemanticsAction::Focus)
                .is_some()
        );
        views.set_document(None, 99);
        assert!(
            view.perform_semantics_action(id, &eui::SemanticsAction::Activate)
                .is_none()
        );
    }

    #[test]
    fn hierarchy_visible_clone_command_works_by_keyboard_and_accessibility_once() {
        let (views, _, node) = canvas_fixture();
        views.set_selection(Some(node));
        let scene = eui::UiScene::new(AuthorView::new(Kind::Hierarchy, views.state.clone()));
        let mut runtime = eui::UiRuntime::new(scene);
        runtime.update(Vec2::new(300., 500.));
        let clone_id = runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .children
            .into_iter()
            .find(|n| n.semantics.label.as_deref() == Some("复制选中节点"))
            .unwrap()
            .id;
        runtime.perform_semantics_action(eui::SemanticsActionRequest {
            target: clone_id,
            action: eui::SemanticsAction::Focus,
        });
        runtime.update(Vec2::new(300., 500.));
        assert!(views.drain_actions().is_empty());
        for key in [UiKey::End, UiKey::ArrowUp, UiKey::ArrowUp, UiKey::Enter] {
            runtime.scene_mut().update_with_event(
                Vec2::new(300., 500.),
                Default::default(),
                UiEventKind::Key(eui::UiKeyEvent {
                    key,
                    repeat_count: 1,
                    modifiers: Default::default(),
                }),
            );
        }
        assert!(
            matches!(views.drain_actions().as_slice(), [UiAuthorAction::Clone { node: actual, revision: 7 }] if *actual == node)
        );
        runtime.perform_semantics_action(eui::SemanticsActionRequest {
            target: clone_id,
            action: eui::SemanticsAction::Activate,
        });
        runtime.update(Vec2::new(300., 500.));
        assert!(
            matches!(views.drain_actions().as_slice(), [UiAuthorAction::Clone { node: actual, .. }] if *actual == node)
        );
        views.set_read_only(true);
        runtime.perform_semantics_action(eui::SemanticsActionRequest {
            target: clone_id,
            action: eui::SemanticsAction::Activate,
        });
        runtime.update(Vec2::new(300., 500.));
        assert!(views.drain_actions().is_empty());
    }
    #[test]
    fn hierarchy_commands_and_reparent_validate_author_snapshot() {
        let (views, _, node) = canvas_fixture();
        views.set_selection(Some(node));
        let root = views.state.borrow().document.as_ref().unwrap().root;
        assert!(
            matches!(hierarchy_command(&views.state.borrow(), 0), Some(UiAuthorAction::Clone { node: id, revision: 7 }) if id == node)
        );
        assert!(hierarchy_command(&views.state.borrow(), 1).is_none());
        assert!(hierarchy_command(&views.state.borrow(), 2).is_none());
        let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
        let mut parent = ui_editor::layout_document::UiLayoutNode::new("AnchorPanel");
        parent.name = "新父容器".into();
        let parent_id = parent.id;
        doc.nodes
            .get_mut(&root)
            .unwrap()
            .children
            .push(ui_editor::layout_document::ChildLink {
                public_slot: None,
                child: parent_id,
                slot: StoredSlot::Anchor {
                    item: Default::default(),
                    x: Default::default(),
                    y: Default::default(),
                    pivot: [0., 0.],
                },
            });
        doc.nodes.insert(parent_id, parent);
        views.set_document(Some(Arc::new(doc)), 8);
        views.set_selection(Some(node));
        assert!(matches!(
            hierarchy_command(&views.state.borrow(), 2),
            Some(UiAuthorAction::Reorder { index: 1, .. })
        ));
        assert!(
            matches!(reparent_command(&views.state.borrow(), "新父容器"), Ok(UiAuthorAction::Reparent { parent, index: 0, reset_layout: true, .. }) if parent == parent_id)
        );
        assert!(reparent_command(&views.state.borrow(), "不存在").is_err());
        views.set_selection(Some(parent_id));
        assert!(reparent_command(&views.state.borrow(), "新父容器").is_err());
        views.set_selections(Some(node), vec![node, parent_id]);
        assert!(hierarchy_command(&views.state.borrow(), 0).is_none());
        assert!(reparent_command(&views.state.borrow(), "新父容器").is_err());
        views.set_selection(Some(node));
        views.set_read_only(true);
        assert!(hierarchy_command(&views.state.borrow(), 0).is_none());
    }
    fn text_preview_fixture() -> (UiAuthorViews, eui::UiScene, UiNodeId) {
        let (views, mut scene, node) = canvas_fixture();
        let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
        doc.nodes.get_mut(&node).unwrap().tag = "TextInput".into();
        doc.nodes.get_mut(&node).unwrap().text = "original".into();
        views.set_document(Some(Arc::new(doc)), 9);
        views.state.borrow_mut().mode = UiAuthorMode::Preview;
        // 独立夹具显式模拟 Host 激活状态观察。
        views.set_preview_host_window_focused(scene.is_window_focused());
        scene.update(
            Vec2::new(600., 400.),
            pointer(Vec2::new(40., 39.), true, false),
        );
        scene.update(
            Vec2::new(600., 400.),
            pointer(Vec2::new(40., 39.), false, true),
        );
        (views, scene, node)
    }
    fn preview_text(views: &UiAuthorViews, node: UiNodeId) -> String {
        let s = views.state.borrow();
        let preview = s.preview.as_ref().unwrap();
        let widget = preview.geometry().unwrap().nodes[&node].widget;
        preview
            .scene()
            .with_widget(widget, |w| {
                w.as_any()
                    .downcast_ref::<eui::TextInput>()
                    .unwrap()
                    .text()
                    .to_owned()
            })
            .unwrap()
    }
    #[test]
    fn preview_automation_wrappers_reject_failed_or_stale_preview_and_scroll_preserves_focus() {
        use crate::author_preview::automation::PreviewAutomationTarget;
        let (views, _, node) = text_preview_fixture();
        let observation = views.observe_preview_automation().unwrap();
        let inner = observation
            .nodes
            .iter()
            .find(|item| item.source == node)
            .unwrap();
        let target = PreviewAutomationTarget {
            generation: observation.generation,
            source: node,
            target: inner.target,
        };
        views.state.borrow_mut().preview_focused = false;
        views
            .perform_preview_automation(&target, eui::SemanticsAction::ScrollIntoView, true)
            .unwrap();
        assert!(!views.state.borrow().preview_focused);
        assert!(views.drain_actions().is_empty());
        views.state.borrow_mut().error = Some("failed rebuild".into());
        assert!(views.observe_preview_automation().is_err());
        assert!(
            views
                .perform_preview_automation(&target, eui::SemanticsAction::Focus, true)
                .is_err()
        );
        views.state.borrow_mut().error = None;
        views.state.borrow_mut().host_error = Some("host failed".into());
        assert!(views.observe_preview_automation().is_err());
        views.state.borrow_mut().host_error = None;
        views.state.borrow_mut().revision += 1;
        assert!(views.observe_preview_automation().is_err());
        assert!(
            views
                .perform_preview_automation(&target, eui::SemanticsAction::Focus, true)
                .is_err()
        );
        assert_eq!(preview_text(&views, node), "original");
        assert!(views.drain_actions().is_empty());
    }
    fn preview_command(
        views: &UiAuthorViews,
        scene: &mut eui::UiScene,
        command: eui::UiCommand,
    ) -> eui::UiFrame {
        let mut frame = scene.update_with_event(
            Vec2::new(600., 400.),
            eui::UiInput::default(),
            UiEventKind::Command(eui::UiCommandEvent {
                command,
                text: None,
            }),
        );
        views.merge_platform_frame(&mut frame);
        frame
    }
    #[test]
    fn preview_platform_requests_once_cut_failure_and_async_paste() {
        let (views, mut scene, node) = text_preview_fixture();
        preview_command(&views, &mut scene, eui::UiCommand::SelectAll);
        let context = views.clipboard_context().unwrap();
        assert_eq!(context.2.selected_text.as_deref(), Some("original"));
        let cut = preview_command(&views, &mut scene, eui::UiCommand::Cut);
        assert_eq!(cut.clipboard_requests.len(), 1);
        assert_eq!(cut.clipboard_requests[0].session, context.0);
        assert_eq!(preview_text(&views, node), "original");
        assert!(views.complete_clipboard(
            cut.clipboard_requests[0].completion(Err(eui::ClipboardFailure::Unavailable))
        ));
        let mut frame = eui::UiFrame::default();
        views.merge_platform_frame(&mut frame);
        assert_eq!(preview_text(&views, node), "original");
        assert_eq!(frame.clipboard_reports.len(), 1);
        let mut next = eui::UiFrame::default();
        views.merge_platform_frame(&mut next);
        assert!(next.clipboard_requests.is_empty() && next.clipboard_reports.is_empty());
        let paste = preview_command(&views, &mut scene, eui::UiCommand::Paste);
        assert_eq!(paste.clipboard_requests.len(), 1);
        views.complete_clipboard(paste.clipboard_requests[0].completion(Ok(Some("pasted".into()))));
        views.merge_platform_frame(&mut next);
        assert_eq!(preview_text(&views, node), "pasted");
        assert!(next.animations_active);
        assert!(views.drain_actions().is_empty());
    }
    #[test]
    fn preview_focus_loss_and_rebuild_reject_old_clipboard_and_transform_ime() {
        let (views, mut scene, node) = text_preview_fixture();
        let paste = preview_command(&views, &mut scene, eui::UiCommand::Paste);
        views.complete_clipboard(paste.clipboard_requests[0].completion(Ok(Some("stale".into()))));
        let mut frame = scene.update(
            Vec2::new(600., 400.),
            eui::UiInput {
                window_focused: Some(false),
                ..Default::default()
            },
        );
        views.merge_platform_frame(&mut frame);
        assert_eq!(preview_text(&views, node), "original");
        assert!(views.clipboard_context().is_none());
        assert!(
            frame
                .clipboard_reports
                .iter()
                .any(|r| matches!(r.status, eui::ClipboardStatus::Rejected(_)))
        );
        scene.update(
            Vec2::new(600., 400.),
            eui::UiInput {
                window_focused: Some(true),
                ..Default::default()
            },
        );
        let paste = preview_command(&views, &mut scene, eui::UiCommand::Paste);
        let doc = views.state.borrow().document.clone();
        views.set_document(doc, 10);
        assert!(!views.complete_clipboard(
            paste.clipboard_requests[0].completion(Ok(Some("wrong document".into())))
        ));
        assert_eq!(preview_text(&views, node), "original");
        // 重新聚焦新运行实例，校验局部光标到宿主坐标的映射。
        scene.update(
            Vec2::new(600., 400.),
            pointer(Vec2::new(40., 39.), true, false),
        );
        scene.update(
            Vec2::new(600., 400.),
            pointer(Vec2::new(40., 39.), false, true),
        );
        let mut frame = scene.update_with_event(
            Vec2::new(600., 400.),
            eui::UiInput::default(),
            UiEventKind::Ime(eui::UiImeEvent {
                preedit: "拼音".into(),
                cursor: Some((0, 6)),
            }),
        );
        let local = views.state.borrow().platform.ime_position.unwrap();
        {
            let mut s = views.state.borrow_mut();
            s.pan = Vec2::new(51., 19.);
            s.zoom = 1.75;
        }
        views.merge_platform_frame(&mut frame);
        assert_eq!(frame.ime_position, Some(Vec2::new(51., 19.) + local * 1.75));
    }

    #[test]
    fn preview_design_mode_invalidates_pending_completion_and_discards_user_actions() {
        let (views, mut scene, node) = text_preview_fixture();
        let request = preview_command(&views, &mut scene, eui::UiCommand::Paste)
            .clipboard_requests
            .remove(0);
        views.complete_clipboard(request.completion(Ok(Some("old mode".into()))));
        scene.update(
            Vec2::new(600., 400.),
            pointer(Vec2::new(20., 15.), true, false),
        );
        let mut frame = eui::UiFrame::default();
        views.merge_platform_frame(&mut frame);
        assert_eq!(preview_text(&views, node), "original");
        assert!(views.clipboard_context().is_none());
        let mut inner = eui::UiFrame::default();
        inner.actions.push(
            eui::UiAction::new(WidgetId::new_v4(), eui::UiActionKind::Custom)
                .with_value(eui::UiActionValue::Text("project-delete".into())),
        );
        views.state.borrow_mut().collect_platform(inner);
        views.merge_platform_frame(&mut frame);
        assert!(frame.actions.is_empty());
        assert!(views.drain_actions().is_empty());
    }
    #[test]
    fn edits_preserve_other_fields_and_validate() {
        let slot = StoredSlot::Linear {
            item: StoredItemLayout {
                margin: [1., 2., 3., 4.],
                ..Default::default()
            },
            grow: 2.,
            cross_align: StoredAlign::Center,
        };
        let changed = edit_field(slot, "宽度", "35%").unwrap();
        assert_eq!(changed.item().unwrap().margin, [1., 2., 3., 4.]);
        assert_eq!(changed.item().unwrap().width, StoredLength::Percent(0.35));
        assert!(matches!(
            changed,
            StoredSlot::Linear {
                grow: 2.,
                cross_align: StoredAlign::Center,
                ..
            }
        ));
        assert!(edit_field(slot, "宽度", "NaN").is_none());
        assert!(edit_field(slot, "扩展权重", "-1").is_none());
    }
    #[test]
    fn readonly_state_and_document_are_not_mutated_by_field_edit() {
        let views = UiAuthorViews::new();
        views.set_read_only(true);
        assert!(views.drain_actions().is_empty());
        assert!(edit_field(StoredSlot::Content {}, "宽度", "10px").is_none());
    }
    fn canvas_fixture() -> (UiAuthorViews, eui::UiScene, UiNodeId) {
        use ui_editor::layout_document::{ChildLink, UiLayoutNode};
        let views = UiAuthorViews::new();
        {
            let mut state = views.state.borrow_mut();
            state.canvas_size_mode = UiCanvasSizeMode::Fixed {
                width: 800,
                height: 600,
            };
            state.pan = Vec2::new(24., 24.);
        }
        let mut doc = LayoutDocument::new("测试", UiLayoutNode::new("AnchorPanel"));
        let button = UiLayoutNode::new("Button");
        let id = button.id;
        doc.nodes
            .get_mut(&doc.root)
            .unwrap()
            .children
            .push(ChildLink {
                public_slot: None,
                child: id,
                slot: StoredSlot::Anchor {
                    item: StoredItemLayout {
                        width: StoredLength::Pixels(100.),
                        height: StoredLength::Pixels(40.),
                        ..Default::default()
                    },
                    x: StoredAnchorAxis::default(),
                    y: StoredAnchorAxis::default(),
                    pivot: [0., 0.],
                },
            });
        doc.nodes.insert(id, button);
        views.set_document(Some(Arc::new(doc)), 7);
        assert!(
            views.state.borrow().error.is_none(),
            "{:?}",
            views.state.borrow().error
        );
        let scene = eui::UiScene::new(AuthorView::new(Kind::Canvas, views.state.clone()));
        (views, scene, id)
    }

    #[test]
    fn selected_horizontal_draft_and_accepted_receipt_publish_only_x() {
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
        use cell_project::{ProjectEditCursor, ProjectRevision};

        let (views, mut scene, node) = canvas_fixture();
        views.set_selection(Some(node));
        let size = Vec2::new(500., 400.);
        scene.update(size, Default::default());
        let (start, structure) = views.inspector_change(None).unwrap();
        assert_eq!(structure, UiInspectorChange::Structure);
        const X: &str = "slot.anchor.x.point.offset";
        const Y: &str = "slot.anchor.y.point.offset";
        let only_x = UiInspectorChange::Fields(vec![X.into()]);
        for key in [X, Y] {
            assert_eq!(views.inspector_field(key).unwrap().value, "0");
            assert!(
                views
                    .inspector_structure()
                    .into_iter()
                    .find(|field| field.key == key)
                    .unwrap()
                    .value
                    .is_empty()
            );
        }
        let press = Vec2::new(58., 50.);
        scene.update(size, pointer(press, true, false));
        views.drain_actions();
        let moved = press + Vec2::new(19., 0.);
        scene.update(size, pointer(moved, false, false));
        assert!(views.inspector_has_change_since(&start));
        let (draft, change) = views.inspector_change(Some(&start)).unwrap();
        assert_eq!(change, only_x);
        assert_eq!(views.inspector_field(X).unwrap().value, "19");
        assert_eq!(views.inspector_field(Y).unwrap().value, "0");
        assert_eq!(views.inspector_frame().unwrap().revision, 7);
        assert!(views.drain_actions().is_empty());

        scene.update(size, pointer(moved, false, true));
        let [UiAuthorAction::SetSlot { slot, .. }]: [UiAuthorAction; 1] = views
            .drain_actions()
            .try_into()
            .ok()
            .expect("single confirmed command")
        else {
            panic!("expected slot edit");
        };
        views.set_busy(true);
        assert_eq!(views.inspector_field(X).unwrap().value, "19");
        assert_eq!(views.inspector_frame().unwrap().revision, 7);
        assert!(!views.inspector_has_change_since(&draft));
        let mut ids = SequenceIdGenerator::new(183_526_100);
        let cursor = ProjectEditCursor {
            session: ids.generate(),
            seq: 7,
        };
        let next = ProjectEditCursor { seq: 8, ..cursor };
        let (before, prior_widget, preview_generation) = {
            let state = views.state.borrow();
            let document = state.document.as_ref().unwrap();
            let preview = state.preview.as_ref().unwrap().geometry().unwrap();
            (
                document.nodes[&document.root].clone(),
                preview.nodes[&node].widget,
                preview.generation,
            )
        };
        let mut after = before.clone();
        after.children[0].slot = slot;
        views.bind_author_cursor(Some(cursor));
        let receipt = crate::UiPropertyReceipt {
            project: ids.generate(),
            asset: ids.generate(),
            project_revision: ProjectRevision::new(7),
            before_revision: 7,
            after_revision: 8,
            before_cursor: cursor,
            after_cursor: next,
            nodes: vec![crate::UiPropertyNodePatch {
                before: before.clone(),
                after: after.clone(),
            }],
        };
        assert!(views.apply_property_receipt(&receipt));
        let (accepted, change) = views.inspector_change(Some(&draft)).unwrap();
        assert_eq!(change, UiInspectorChange::Context);
        assert_eq!(views.inspector_field(X).unwrap().value, "19");
        assert_eq!(views.inspector_frame().unwrap().selected, node);
        assert!(!views.state.borrow().inspector.pending_canvas());
        {
            let state = views.state.borrow();
            let preview = state.preview.as_ref().unwrap().geometry().unwrap();
            assert_eq!(preview.nodes[&node].widget, prior_widget);
            assert!(preview.generation.same_instance(preview_generation));
        }
        let undo = crate::UiPropertyReceipt {
            before_revision: 8,
            after_revision: 9,
            before_cursor: next,
            after_cursor: ProjectEditCursor { seq: 9, ..cursor },
            nodes: vec![crate::UiPropertyNodePatch {
                before: after,
                after: before,
            }],
            ..receipt
        };
        assert!(views.apply_property_receipt(&undo));
        assert_eq!(views.inspector_change(Some(&accepted)).unwrap().1, only_x);
        assert_eq!(views.inspector_field(X).unwrap().value, "0");
    }

    #[test]
    fn cancelled_or_rejected_canvas_display_returns_to_the_accepted_slot() {
        const X: &str = "slot.anchor.x.point.offset";
        for release in [false, true] {
            let (views, mut scene, node) = canvas_fixture();
            views.set_selection(Some(node));
            let size = Vec2::new(500., 400.);
            let press = Vec2::new(58., 50.);
            let moved = press + Vec2::new(19., 0.);
            scene.update(size, Default::default());
            scene.update(size, pointer(press, true, false));
            views.drain_actions();
            scene.update(size, pointer(moved, false, false));
            let (draft, _) = views.inspector_change(None).unwrap();
            assert_eq!(views.inspector_field(X).unwrap().value, "19");

            if release {
                scene.update(size, pointer(moved, false, true));
                assert!(matches!(
                    views.drain_actions().as_slice(),
                    [UiAuthorAction::SetSlot { .. }]
                ));
                views.set_busy(true);
                assert_eq!(views.inspector_field(X).unwrap().value, "19");
                assert!(!views.inspector_has_change_since(&draft));
                views.set_busy(false);
                views.discard_pending_canvas_inspector_preview();
            } else {
                views.cancel_canvas_drafts(&mut scene);
                scene.update(size, pointer(moved, false, true));
            }
            assert!(views.inspector_has_change_since(&draft));
            assert_eq!(
                views.inspector_change(Some(&draft)).unwrap().1,
                UiInspectorChange::Fields(vec![X.into()]),
            );
            assert_eq!(views.inspector_field(X).unwrap().value, "0");
            assert_eq!(views.inspector_frame().unwrap().revision, 7);
            assert!(views.drain_actions().is_empty());
        }
    }

    #[test]
    fn fullscreen_preview_waits_for_the_first_actual_slot_and_preserves_resize() {
        let views = UiAuthorViews::new();
        let mut canvas = views.canvas_widget();
        let document = Arc::new(LayoutDocument::new(
            "Initial viewport",
            ui_editor::layout_document::UiLayoutNode::new("OverlayPanel"),
        ));
        views.set_document(Some(document.clone()), 1);
        assert!(views.geometry_generation().is_none());
        canvas.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
        assert!(views.geometry_generation().is_none());
        let initial = Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 600.));
        canvas.arrange_in_slot(initial);
        let first_geometry = views.geometry_generation().expect("actual initial slot");
        canvas.arrange_in_slot(initial);
        assert_eq!(views.geometry_generation(), Some(first_geometry));
        let resized = Rect::from_min_max(Vec2::ZERO, Vec2::new(900., 700.));
        canvas.arrange_in_slot(resized);
        assert_ne!(views.geometry_generation(), Some(first_geometry));
        canvas.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
        views.set_document(Some(document), 2);
        let state = views.state.borrow();
        let geometry = state.preview.as_ref().unwrap().geometry().unwrap();
        assert_eq!(geometry.viewport, resized.size());
    }
    fn pointer(position: Vec2, down: bool, up: bool) -> eui::UiInput {
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position,
                pressed: !up,
                released: up,
            }),
            pointer_pressed: down,
            ..Default::default()
        }
    }
    #[test]
    fn canvas_keeps_root_frame_and_only_shows_container_guides_on_hover_or_request() {
        let (views, _, container) = canvas_fixture();
        let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
        doc.nodes.get_mut(&container).unwrap().tag = "HBox".into();
        views.set_document(Some(Arc::new(doc)), 8);
        let mut canvas = AuthorView::new(Kind::Canvas, views.state.clone());
        canvas.layout(Vec2::ZERO, Vec2::new(900., 700.));
        let mut font = eui::FontAtlas::default();
        let mut colors = |canvas: &AuthorView| {
            let mut renderer = Renderer::new(&mut font, None);
            canvas.render(&mut renderer);
            let mesh = renderer.into_mesh();
            let has_color = |color| mesh.vertices.iter().any(|vertex| vertex.color == color);
            (
                has_color(Color32::from_rgb(109, 126, 149)),
                has_color(Color32::from_rgb(122, 142, 168).with_alpha(145)),
                has_color(Color32::from_rgb(86, 157, 255)),
            )
        };
        assert_eq!(colors(&canvas), (true, false, false));
        canvas.layout_hover_point = Some(Vec2::new(60., 42.));
        assert_eq!(colors(&canvas), (true, true, false));
        canvas.layout_hover_point = None;
        views.toggle_layout_bounds();
        assert_eq!(colors(&canvas), (true, true, false));
        views.set_selection(Some(container));
        assert_eq!(colors(&canvas), (true, false, true));
        views.activate_titlebar_mode(UiAuthorMode::Preview);
        assert_eq!(colors(&canvas), (false, false, false));
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn canvas_guides_keep_grid_spacing_readable_across_zoom() {
        for zoom in [0.000592, 0.00125, 0.01, 0.05, 0.25, 1.0, 2.0, 8.0] {
            let step = canvas_grid_step(zoom);
            let pixels = step * zoom;
            assert!(step.is_finite() && step > 0.0);
            assert!((12.0..=48.0).contains(&pixels), "zoom={zoom} step={step}");
        }
        assert_eq!(canvas_ruler_value(0.0), "0");
        assert_eq!(canvas_ruler_value(100.0), "100");
    }
    #[test]
    fn canvas_guides_render_at_the_actual_content_scale() {
        let (views, _, _) = canvas_fixture();
        let mut canvas = AuthorView::new(Kind::Canvas, views.state.clone());
        canvas.layout(Vec2::new(91., 57.), Vec2::new(600., 400.));
        let mut state = views.state.borrow_mut();
        state.zoom = 0.0005;
        state.pan = Vec2::new(100., 80.);
        let expected =
            canvas.bounds.min.x + state.pan.x + canvas_grid_step(state.zoom) * state.zoom;
        let mut font = eui::FontAtlas::default();
        for ruler in [false, true] {
            let mut renderer = Renderer::new(&mut font, None);
            if ruler {
                canvas.render_canvas_rulers(&mut renderer, &state);
            } else {
                canvas.render_canvas_grid(&mut renderer, &state);
            }
            let mesh = renderer.into_mesh();
            let tick = Color32::from_rgb(136, 148, 166).with_alpha(190);
            assert!(
                mesh.vertices.chunks_exact(4).any(|quad| {
                    let min_x = quad.iter().map(|v| v.pos.x).fold(f32::INFINITY, f32::min);
                    let max_x = quad
                        .iter()
                        .map(|v| v.pos.x)
                        .fold(f32::NEG_INFINITY, f32::max);
                    let min_y = quad.iter().map(|v| v.pos.y).fold(f32::INFINITY, f32::min);
                    let max_y = quad
                        .iter()
                        .map(|v| v.pos.y)
                        .fold(f32::NEG_INFINITY, f32::max);
                    max_x - min_x <= 1.51
                        && max_y - min_y >= 4.9
                        && (!ruler || quad[0].color == tick)
                        && ((min_x + max_x) * 0.5 - expected).abs() < 0.001
                }),
                "ruler={ruler}: guides must use the exact same scale as content and hit testing"
            );
        }
    }

    #[test]
    fn canvas_ruler_large_negative_values_stay_on_one_line() {
        let (views, _, _) = canvas_fixture();
        let mut canvas = AuthorView::new(Kind::Canvas, views.state.clone());
        canvas.layout(Vec2::ZERO, Vec2::new(600., 400.));
        let mut s = views.state.borrow_mut();
        s.zoom = 2.;
        s.pan = Vec2::new(24., 3400.);
        let mut font = eui::FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        canvas.render_canvas_rulers(&mut renderer, &s);
        let mesh = renderer.into_mesh();
        // -1650 主刻度位于 y=100；五个字符必须保持在同一标签行，
        // 不能将“50”换到第二行。
        let glyphs: Vec<_> = mesh
            .glyphs
            .iter()
            .filter(|g| g.min.x < 24. && g.min.y >= 102. && g.min.y < 140.)
            .collect();
        assert_eq!(glyphs.len(), 5);
        assert!(glyphs.iter().all(|g| g.max.y <= 114. && g.max.x <= 24.));
    }

    #[test]
    fn canvas_zoom_out_after_a_small_fit_never_zooms_in() {
        for pinch in [false, true] {
            let (views, mut scene, _) = canvas_fixture();
            scene.update(Vec2::new(60., 60.), Default::default());
            assert!(views.fit_canvas());
            let before = views.zoom_factor();
            if pinch {
                assert!(!views.zoom_canvas_at(Vec2::new(40., 40.), 1.));
                views.zoom_canvas_at(Vec2::new(40., 40.), 0.8);
            } else {
                views.activate_titlebar_action(UiAuthorToolbarAction::ZoomOut);
            }
            assert!(
                views.zoom_factor() <= before,
                "Zoom Out must not jump a tiny fit to 10%"
            );
        }
    }

    #[test]
    fn canvas_rulers_do_not_select_or_drag_the_hidden_content() {
        let (views, mut scene, _) = canvas_fixture();
        views.state.borrow_mut().pan = Vec2::ZERO;
        let size = Vec2::new(600., 400.);
        scene.update(size, Default::default());
        for point in [Vec2::new(10., 30.), Vec2::new(30., 10.)] {
            scene.update(size, pointer(point, true, false));
            scene.update(size, pointer(point + Vec2::new(40., 40.), false, false));
            scene.update(size, pointer(point + Vec2::new(40., 40.), false, true));
            assert!(
                views.drain_actions().is_empty(),
                "rulers cannot hit hidden author nodes"
            );
        }
    }

    #[test]
    fn canvas_moving_host_bounds_cancels_old_drag_coordinates() {
        let (views, mut scene, _) = canvas_fixture();
        let size = Vec2::new(600., 400.);
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        views.drain_actions();
        scene.update(size, pointer(Vec2::new(65., 54.), false, false));
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<AuthorView>()
                .unwrap()
                .drag
                .is_some()
        );
        let id = scene.root().id();
        scene.with_widget_mut_preserving_structure(id, |canvas| {
            canvas.arrange_in_slot(Rect::from_min_max(
                Vec2::new(100., 80.),
                Vec2::new(700., 480.),
            ));
        });
        scene.update(size, pointer(Vec2::new(65., 54.), false, true));
        assert!(
            views.drain_actions().is_empty(),
            "moving the host must not submit an old-coordinate Draft"
        );
    }

    #[test]
    fn canvas_coordinates_and_hits_survive_pan_zoom_and_size_presets() {
        let (views, mut scene, button) = canvas_fixture();
        views.set_read_only(true);
        let size = Vec2::new(600., 400.);
        scene.update(size, Default::default());
        let document = views.state.borrow().document.clone().unwrap();
        for factor in [0.8, 1.25, 0.8, 1.25] {
            let before = {
                let s = views.state.borrow();
                (s.pan, s.zoom)
            };
            views.activate_titlebar_action(UiAuthorToolbarAction::CycleCanvasSize);
            scene.update(size, Default::default());
            {
                let s = views.state.borrow();
                assert_eq!((s.pan, s.zoom), before);
            }
            assert!(views.zoom_canvas_at(Vec2::new(300., 200.), factor));
            let delta = {
                let s = views.state.borrow();
                let bounds =
                    s.preview.as_ref().unwrap().geometry().unwrap().nodes[&button].actual_bounds;
                let world = (bounds.min + bounds.max) * 0.5;
                // 先将控件平移到可见客户区，再测试命中。
                s.canvas_origin + s.pan + world * s.zoom - Vec2::new(200., 150.)
            };
            scene.update(
                size,
                UiInput {
                    pointer: Some(eui::PointerState {
                        position: Vec2::new(300., 200.),
                        ..Default::default()
                    }),
                    scroll_delta: delta,
                    ..Default::default()
                },
            );
            let screen = {
                let s = views.state.borrow();
                let bounds =
                    s.preview.as_ref().unwrap().geometry().unwrap().nodes[&button].actual_bounds;
                let world = (bounds.min + bounds.max) * 0.5;
                let screen = s.canvas_origin + s.pan + world * s.zoom;
                let canvas = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
                assert!((canvas.point(screen, &s) - world).length() < 0.001);
                assert_eq!(s.revision, 7);
                assert!(Arc::ptr_eq(&document, s.document.as_ref().unwrap()));
                screen
            };
            assert!(views.canvas_point_available(screen));
            scene.update(size, pointer(screen, true, false));
            scene.update(size, pointer(screen, false, true));
            assert_eq!(views.state.borrow().selected, Some(button));
            assert!(
                views
                    .drain_actions()
                    .iter()
                    .all(|a| matches!(a, UiAuthorAction::SelectMany { .. }))
            );
        }
    }

    #[test]
    fn canvas_preset_switch_cancels_old_drag_coordinates() {
        let (views, mut scene, _) = canvas_fixture();
        let size = Vec2::new(600., 400.);
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        views.drain_actions();
        scene.update(size, pointer(Vec2::new(65., 54.), false, false));
        views.activate_titlebar_action(UiAuthorToolbarAction::CycleCanvasSize);
        scene.update(size, pointer(Vec2::new(65., 54.), false, true));
        assert!(views.drain_actions().is_empty());
        assert_eq!(views.state.borrow().revision, 7);
    }

    #[test]
    fn canvas_pan_follows_direct_manipulation_direction() {
        let (views, mut scene, _) = canvas_fixture();
        let size = Vec2::new(600., 400.);
        scene.update(
            size,
            UiInput {
                pointer: Some(eui::PointerState {
                    position: Vec2::new(300., 200.),
                    ..Default::default()
                }),
                scroll_delta: Vec2::new(-18.0, 12.0),
                ..Default::default()
            },
        );
        assert_eq!(views.state.borrow().pan, Vec2::new(42.0, 12.0));
    }

    #[test]
    fn canvas_pan_keeps_gliding_after_trackpad_release() {
        let (views, mut scene, _) = canvas_fixture();
        let size = Vec2::new(600., 400.);
        scene.update(
            size,
            UiInput {
                pointer: Some(eui::PointerState {
                    position: Vec2::new(300., 200.),
                    ..Default::default()
                }),
                scroll_delta: Vec2::new(-18.0, 12.0),
                ..Default::default()
            },
        );
        let direct = views.state.borrow().pan;
        assert!(views.tick_pan_inertia(1. / 60.));
        let after_release = views.state.borrow().pan;
        assert!(after_release.x > direct.x && after_release.y < direct.y);
    }
    #[test]
    fn canvas_pinch_zoom_keeps_pointer_anchored() {
        let (views, mut scene, _) = canvas_fixture();
        let size = Vec2::new(600., 400.);
        scene.update(size, UiInput::default());
        let point = Vec2::new(260., 180.);
        let before = views.state.borrow();
        let before_document = (point - before.canvas_origin - before.pan) / before.zoom;
        drop(before);
        assert!(views.zoom_canvas_at(point, 1.5));
        let after = views.state.borrow();
        let after_document = (point - after.canvas_origin - after.pan) / after.zoom;
        assert!((after_document.x - before_document.x).abs() < 0.0001);
        assert!((after_document.y - before_document.y).abs() < 0.0001);
        assert_eq!(after.zoom, 1.5);
    }
    #[test]
    fn drag_submits_once_on_release_and_keeps_snapshot_immutable() {
        let (views, mut scene, id) = canvas_fixture();
        let size = Vec2::new(600., 400.);
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        views.drain_actions();
        scene.update(size, pointer(Vec2::new(55., 44.), false, false));
        let transient_ids = |scene: &eui::UiScene| {
            scene
                .root()
                .as_any()
                .downcast_ref::<AuthorView>()
                .unwrap()
                .transient
                .as_ref()
                .unwrap()
                .geometry()
                .unwrap()
                .nodes
                .values()
                .map(|node| node.widget)
                .collect::<Vec<_>>()
        };
        let first_ids = transient_ids(&scene);
        scene.update(size, pointer(Vec2::new(65., 54.), false, false));
        assert_eq!(
            transient_ids(&scene),
            first_ids,
            "subsequent drag moves retain the preview tree"
        );
        assert!(views.drain_actions().is_empty());
        let original = *views
            .state
            .borrow()
            .document
            .as_ref()
            .unwrap()
            .layout(id)
            .unwrap();
        scene.update(size, pointer(Vec2::new(65., 54.), false, true));
        let actions = views.drain_actions();
        assert_eq!(actions.len(), 1);
        assert!(
            matches!(&actions[0],UiAuthorAction::SetSlot{node,revision:7,generation:Some(_),slot:StoredSlot::Anchor{x:StoredAnchorAxis::Point{offset:25.,..},y:StoredAnchorAxis::Point{offset:15.,..},..}} if *node==id)
        );
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<AuthorView>()
                .unwrap()
                .transient
                .is_some(),
            "keep the committed preview visible until the ProjectSession result arrives"
        );
        scene.update(size, pointer(Vec2::new(65., 54.), false, true));
        assert!(views.drain_actions().is_empty());
        assert_eq!(
            *views
                .state
                .borrow()
                .document
                .as_ref()
                .unwrap()
                .layout(id)
                .unwrap(),
            original
        );
    }
    #[test]
    fn escape_and_readonly_cancel_drag_without_commit() {
        for cancel in [true, false] {
            let (views, mut scene, _) = canvas_fixture();
            let size = Vec2::new(600., 400.);
            scene.update(size, pointer(Vec2::new(40., 39.), true, false));
            views.drain_actions();
            scene.update(size, pointer(Vec2::new(65., 54.), false, false));
            if cancel {
                scene.update(
                    size,
                    eui::UiInput {
                        cancel: true,
                        ..Default::default()
                    },
                );
            } else {
                views.set_read_only(true);
            }
            scene.update(size, pointer(Vec2::new(65., 54.), false, true));
            assert!(views.drain_actions().is_empty());
        }
    }
    #[test]
    fn clean_canvas_reuses_second_frame_and_unchanged_setters_do_not_invalidate() {
        let (views, mut scene, _) = canvas_fixture();
        let size = Vec2::new(600., 400.);
        scene.update(size, eui::UiInput::default());
        views.set_selection(None);
        views.set_read_only(false);
        views.set_busy(false);
        views.set_error(None);
        views.invalidate_changed_views(&mut scene);
        let frame = scene.update(size, eui::UiInput::default());
        assert!(!frame.mesh_changed);
        assert_eq!(frame.timings.layout_passes, 0);
        views.set_busy(true);
        assert!(scene.root().is_dirty());
        views.invalidate_changed_views(&mut scene);
        let changed = scene.update(size, eui::UiInput::default());
        assert!(changed.mesh_changed);
        assert!(!scene.update(size, eui::UiInput::default()).mesh_changed);
    }
    #[test]
    fn preview_and_transient_use_host_resources() {
        let (views, mut scene, _) = canvas_fixture();
        let font = scene.font_atlas();
        let images = scene.image_atlas();
        views.set_resources(font.clone(), images.clone());
        {
            let s = views.state.borrow();
            let p = s.preview.as_ref().unwrap();
            assert!(Rc::ptr_eq(&font, &p.scene().font_atlas()));
            assert!(Rc::ptr_eq(&images, &p.scene().image_atlas()));
        }
        let epoch = views.state.borrow().epoch;
        views.set_resources(font.clone(), images.clone());
        assert_eq!(epoch, views.state.borrow().epoch);
        let size = Vec2::new(600., 400.);
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        scene.update(size, pointer(Vec2::new(65., 54.), false, false));
        let view = scene.root().as_any().downcast_ref::<AuthorView>().unwrap();
        let p = view.transient.as_ref().unwrap();
        assert!(Rc::ptr_eq(&font, &p.scene().font_atlas()));
        assert!(Rc::ptr_eq(&images, &p.scene().image_atlas()));
    }
    #[test]
    fn root_exposes_content_properties_without_incoming_slot() {
        let (views, _, _) = canvas_fixture();
        let root = views.state.borrow().document.as_ref().unwrap().root;
        views.set_selection(Some(root));
        let rows = inspector_fields(&views.state.borrow());
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].0, "名称");
        assert_eq!(rows[1].0, "文本");
        assert_eq!(
            property_edit("可见", "false"),
            Some(("visible".into(), cell_semantics::SemanticValue::Bool(false)))
        );
        assert!(property_edit("可见", "maybe").is_none());
    }
    #[test]
    fn preview_animation_ticks_preserve_pointer_position_and_press_state() {
        let (views, mut scene, _) = canvas_fixture();
        views.state.borrow_mut().mode = UiAuthorMode::Preview;
        let size = Vec2::new(600., 400.);
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        let expected = views.state.borrow().preview_pointer.unwrap();
        assert!(expected.pressed);
        scene
            .root_mut()
            .update_frame(0.016, eui::MotionTheme::default());
        let after = views.state.borrow().preview_pointer.unwrap();
        assert_eq!(expected.position, after.position);
        assert!(after.pressed);
        assert!(!after.released);
        scene.update(size, pointer(Vec2::new(40., 39.), false, true));
        assert!(!views.state.borrow().preview_pointer.unwrap().pressed);
    }
    #[test]
    fn switching_preview_back_to_design_clears_preview_input_and_restores_picking() {
        let (views, mut scene, id) = canvas_fixture();
        let size = Vec2::new(600., 400.);
        assert!(views.activate_titlebar_mode(UiAuthorMode::Preview));
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        scene.update(size, pointer(Vec2::new(40., 39.), false, true));
        assert!(views.state.borrow().preview_pointer.is_some());
        assert!(views.activate_titlebar_mode(UiAuthorMode::Design));
        assert_eq!(views.state.borrow().mode, UiAuthorMode::Design);
        assert!(!views.state.borrow().preview_focused);
        assert!(views.state.borrow().preview_pointer.is_none());
        views.set_selection(None);
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        assert_eq!(views.state.borrow().selected, Some(id));
    }
    #[test]
    fn preview_mode_switch_preserves_mode_relative_view_offset() {
        for zoom in [0.1, 1., 2.] {
            let (views, mut scene, _) = canvas_fixture();
            scene.update(Vec2::new(600., 400.), Default::default());
            assert!(views.set_zoom_factor(zoom));
            scene.update(
                Vec2::new(600., 400.),
                UiInput {
                    pointer: Some(eui::PointerState {
                        position: Vec2::new(300., 200.),
                        ..Default::default()
                    }),
                    scroll_delta: Vec2::new(-18., 12.),
                    ..Default::default()
                },
            );
            let (bounds, design_pan, scale) = views.preview_canvas_transform();
            let geometry = views.geometry_generation();
            let original = views.state.borrow().document.clone().unwrap();
            for _ in 0..20 {
                views.activate_titlebar_mode(UiAuthorMode::Preview);
                let (_, pan, current_scale) = views.preview_canvas_transform();
                assert!((pan - (design_pan - Vec2::splat(24.))).length() < 0.0001);
                assert_eq!(current_scale, scale);
                views.activate_titlebar_mode(UiAuthorMode::Preview);
                assert_eq!(views.preview_canvas_transform().1, pan);
                views.activate_titlebar_mode(UiAuthorMode::Design);
                let (current_bounds, pan, current_scale) = views.preview_canvas_transform();
                assert_eq!(current_bounds, bounds);
                assert!((pan - design_pan).length() < 0.0001);
                assert_eq!(current_scale, scale);
                views.activate_titlebar_mode(UiAuthorMode::Design);
                assert_eq!(views.preview_canvas_transform().1, pan);
            }
            assert!(!views.pan_inertia_active());
            assert_eq!(views.geometry_generation(), geometry);
            assert_eq!(views.state.borrow().revision, 7);
            assert!(Arc::ptr_eq(
                &original,
                views.state.borrow().document.as_ref().unwrap()
            ));
            assert!(views.drain_actions().is_empty());
        }
    }

    #[test]
    fn preview_fit_returns_to_design_below_the_rulers() {
        let views = UiAuthorViews::new();
        let mut scene = eui::UiScene::from_boxed(views.canvas_widget());
        scene.update(Vec2::new(600., 400.), Default::default());
        assert_eq!(views.preview_canvas_transform().1, Vec2::splat(24.));
        views.activate_titlebar_mode(UiAuthorMode::Preview);
        assert!(views.fit_canvas());
        assert_eq!(views.preview_canvas_transform().1, Vec2::ZERO);
        assert_eq!(views.zoom_factor(), 1.);
        views.activate_titlebar_mode(UiAuthorMode::Design);
        assert_eq!(views.preview_canvas_transform().1, Vec2::splat(24.));
        assert_eq!(views.zoom_factor(), 1.);
    }

    #[test]
    fn preview_mode_round_trip_cancels_the_previous_author_drag() {
        let (views, mut scene, _) = canvas_fixture();
        let size = Vec2::new(600., 400.);
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        views.drain_actions();
        scene.update(size, pointer(Vec2::new(65., 54.), false, false));
        views.activate_titlebar_mode(UiAuthorMode::Preview);
        views.activate_titlebar_mode(UiAuthorMode::Design);
        scene.update(size, pointer(Vec2::new(65., 54.), false, true));
        assert!(views.drain_actions().is_empty());
        assert_eq!(views.state.borrow().revision, 7);
    }

    #[test]
    fn titlebar_mode_is_document_local_and_preserves_author_state() {
        let (first, _, _) = canvas_fixture();
        let (second, _, _) = canvas_fixture();
        let original = first.state.borrow().document.clone().unwrap();
        let revision = first.state.borrow().revision;
        let epoch = first.state.borrow().epoch;
        first.set_read_only(true);
        first.set_busy(true);
        assert!(first.activate_titlebar_mode(UiAuthorMode::Preview));
        assert_eq!(first.mode(), UiAuthorMode::Preview);
        assert_eq!(second.mode(), UiAuthorMode::Design);
        assert!(first.state.borrow().epoch > epoch);
        assert!(second.activate_titlebar_mode(UiAuthorMode::Preview));
        assert!(first.activate_titlebar_mode(UiAuthorMode::Design));
        assert_eq!(first.mode(), UiAuthorMode::Design);
        assert_eq!(second.mode(), UiAuthorMode::Preview);
        assert_eq!(first.state.borrow().revision, revision);
        assert!(Arc::ptr_eq(
            &original,
            first.state.borrow().document.as_ref().unwrap()
        ));
        assert!(first.drain_actions().is_empty());
        assert!(second.drain_actions().is_empty());
    }

    #[test]
    fn titlebar_design_mode_rejects_previous_preview_clipboard_session() {
        let (views, mut scene, _) = text_preview_fixture();
        let request = preview_command(&views, &mut scene, eui::UiCommand::Paste)
            .clipboard_requests
            .remove(0);
        let before = views.state.borrow().epoch;
        assert!(views.activate_titlebar_mode(UiAuthorMode::Design));
        assert!(!views.state.borrow().preview_focused);
        assert!(views.state.borrow().preview_pointer.is_none());
        assert!(views.state.borrow().epoch > before);
        assert!(!views.complete_clipboard(request.completion(Ok(Some("old preview".into())))));
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn titlebar_save_uses_current_revision_and_respects_author_write_access() {
        let (views, _, _) = canvas_fixture();
        let original = views.state.borrow().document.clone().unwrap();
        let root = original.root;
        let revision = views.state.borrow().revision;
        assert!(views.activate_titlebar_action(UiAuthorToolbarAction::Save));
        assert!(matches!(views.drain_actions().as_slice(),
            [UiAuthorAction::Save { root: saved_root, revision: saved_revision }]
            if *saved_root == root && *saved_revision == revision));
        views.set_read_only(true);
        assert!(!views.toolbar_state().save_enabled);
        assert!(!views.activate_titlebar_action(UiAuthorToolbarAction::Save));
        views.set_read_only(false);
        views.set_busy(true);
        assert!(!views.toolbar_state().save_enabled);
        assert!(!views.activate_titlebar_action(UiAuthorToolbarAction::Save));
        views.set_busy(false);
        assert!(views.toolbar_state().save_enabled);
        assert!(views.drain_actions().is_empty());
        assert_eq!(views.state.borrow().revision, revision);
        assert!(Arc::ptr_eq(
            &original,
            views.state.borrow().document.as_ref().unwrap()
        ));
    }

    #[test]
    fn titlebar_view_tools_reuse_original_state_without_author_commands() {
        let (views, _, _) = canvas_fixture();
        let original = views.state.borrow().document.clone().unwrap();
        let revision = views.state.borrow().revision;
        let geometry = views.geometry_generation();
        assert_eq!(views.toolbar_state().canvas_size_label, "800×600 ▾");
        let initial_zoom = views.state.borrow().zoom;
        assert!(views.activate_titlebar_action(UiAuthorToolbarAction::ZoomOut));
        assert_eq!(views.state.borrow().zoom, initial_zoom / 1.25);
        assert_eq!(views.geometry_generation(), geometry);
        assert!(views.activate_titlebar_action(UiAuthorToolbarAction::ZoomIn));
        assert_eq!(views.state.borrow().zoom, initial_zoom);
        assert!(views.activate_titlebar_action(UiAuthorToolbarAction::CycleCanvasSize));
        assert_eq!(views.toolbar_state().canvas_size_label, "1024×768 ▾");
        assert_ne!(views.geometry_generation(), geometry);
        assert!(views.drain_actions().is_empty());
        assert_eq!(views.state.borrow().revision, revision);
        assert!(Arc::ptr_eq(
            &original,
            views.state.borrow().document.as_ref().unwrap()
        ));
    }

    #[test]
    fn fit_canvas_keeps_the_whole_frame_below_design_rulers() {
        for mode in [UiAuthorMode::Design, UiAuthorMode::Preview] {
            for fixed in [false, true] {
                let views = UiAuthorViews::new();
                let original = Arc::new(LayoutDocument::new(
                    "Fit rulers",
                    ui_editor::layout_document::UiLayoutNode::new("AnchorPanel"),
                ));
                views.set_document(Some(original.clone()), 31);
                let mut scene = eui::UiScene::from_boxed(views.canvas_widget());
                views.activate_titlebar_mode(mode);
                scene.update(Vec2::new(600., 400.), Default::default());
                if fixed {
                    views.activate_titlebar_action(UiAuthorToolbarAction::CycleCanvasSize);
                }
                for size in [
                    Vec2::new(600., 400.),
                    Vec2::new(390., 844.),
                    Vec2::new(60., 60.),
                    Vec2::new(24.5, 24.5),
                ] {
                    scene.update(size, Default::default());
                    let before = views.geometry_generation();
                    assert!(views.fit_canvas());
                    let state = views.state.borrow();
                    let inset = if mode == UiAuthorMode::Design {
                        24.
                    } else {
                        0.
                    };
                    let client_min = Vec2::new(inset, inset);
                    let frame_min = state.pan;
                    let frame_max = state.pan + state.viewport * state.zoom;
                    assert!(frame_min.x >= client_min.x - 0.001);
                    assert!(frame_min.y >= client_min.y - 0.001);
                    assert!(frame_max.x <= size.x + 0.001);
                    assert!(frame_max.y <= size.y + 0.001);
                    assert!(
                        ((frame_min + frame_max) * 0.5 - (client_min + size) * 0.5).length()
                            < 0.001
                    );
                    assert_eq!(views.geometry_generation(), before);
                    assert_eq!(state.revision, 31);
                    assert!(Arc::ptr_eq(&original, state.document.as_ref().unwrap()));
                    drop(state);
                    assert!(views.drain_actions().is_empty());
                }
            }
        }
    }

    #[test]
    fn fit_canvas_rejects_clients_covered_by_rulers_without_changing_the_view() {
        let (views, _, _) = canvas_fixture();
        let mut canvas = views.canvas_widget();
        for size in [Vec2::ZERO, Vec2::new(24., 400.), Vec2::new(400., 24.)] {
            canvas.layout(Vec2::new(91., 57.), size);
            let before = {
                let state = views.state.borrow();
                (
                    state.pan,
                    state.zoom,
                    state.epoch,
                    state.canvas_interaction_generation,
                )
            };
            assert!(!views.fit_canvas());
            let state = views.state.borrow();
            assert_eq!(
                (
                    state.pan,
                    state.zoom,
                    state.epoch,
                    state.canvas_interaction_generation
                ),
                before
            );
        }
        canvas.layout(Vec2::new(91., 57.), Vec2::new(600., 400.));
        assert!(views.fit_canvas());
        let state = views.state.borrow();
        assert_eq!(state.canvas_origin, Vec2::new(91., 57.));
        assert!(state.canvas_origin.x + state.pan.x >= 115.);
        assert!(state.canvas_origin.y + state.pan.y >= 81.);
    }

    #[test]
    fn fullscreen_resize_only_invalidates_canvas_paint() {
        let views = UiAuthorViews::new();
        let document = LayoutDocument::new(
            "Host UI",
            ui_editor::layout_document::UiLayoutNode::new("AnchorPanel"),
        );
        views.set_document(Some(Arc::new(document)), 1);
        let mut scene = eui::UiScene::from_boxed(views.canvas_widget());
        let mut hierarchy = AuthorView::new(Kind::Hierarchy, views.state.clone());
        let mut palette = AuthorView::new(Kind::Palette, views.state.clone());
        hierarchy.mark_clean();
        palette.mark_clean();
        for size in [
            Vec2::new(650., 450.),
            Vec2::new(730., 450.),
            Vec2::new(730., 550.),
        ] {
            let frame = scene.update(size, Default::default());
            assert!(frame.mesh_changed);
            assert_eq!(views.state.borrow().viewport, size);
            assert!(!hierarchy.is_dirty());
            assert!(!palette.is_dirty());
        }
        views.set_busy(true);
        assert!(hierarchy.is_dirty());
        assert!(palette.is_dirty());
    }

    #[test]
    fn fullscreen_host_resize_fills_root_without_author_change_or_automatic_zoom_reset() {
        let views = UiAuthorViews::new();
        let original = Arc::new(LayoutDocument::new(
            "Host UI",
            ui_editor::layout_document::UiLayoutNode::new("AnchorPanel"),
        ));
        views.set_document(Some(original.clone()), 31);
        let mut scene = eui::UiScene::from_boxed(views.canvas_widget());
        assert_eq!(views.canvas_size_mode(), UiCanvasSizeMode::Fullscreen);
        assert_eq!(views.toolbar_state().canvas_size_label, "全屏 ▾");
        for size in [Vec2::new(600., 400.), Vec2::new(900., 700.)] {
            scene.update(size, Default::default());
            let state = views.state.borrow();
            assert_eq!(state.viewport, size);
            assert_eq!(
                state.preview.as_ref().unwrap().scene().root().bounds(),
                Rect::from_min_max(Vec2::ZERO, size)
            );
            assert_eq!(state.pan, Vec2::splat(24.));
            assert_eq!(state.zoom, 1.);
        }
        assert!(views.set_zoom_factor(2.));
        scene.update(Vec2::new(750., 550.), Default::default());
        assert_eq!(views.zoom_factor(), 2.);
        assert!(views.fit_canvas());
        let fitted_zoom = (750.0_f32 - 24.) / 750.;
        let fitted_zoom = fitted_zoom.min((550. - 24.) / 550.);
        assert_eq!(views.zoom_factor(), fitted_zoom);
        assert_eq!(
            views.state.borrow().pan,
            Vec2::new(24., 24.)
                + (Vec2::new(726., 526.) - Vec2::new(750., 550.) * fitted_zoom) * 0.5
        );
        assert_eq!(views.state.borrow().revision, 31);
        assert!(Arc::ptr_eq(
            &original,
            views.state.borrow().document.as_ref().unwrap()
        ));
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn fullscreen_cycle_keeps_desktop_and_mobile_fixed_presets_then_restores_host_size() {
        let views = UiAuthorViews::new();
        let mut scene = eui::UiScene::from_boxed(views.canvas_widget());
        let size = Vec2::new(600., 400.);
        scene.update(size, Default::default());
        for expected in [
            Vec2::new(800., 600.),
            Vec2::new(1024., 768.),
            Vec2::new(390., 844.),
        ] {
            assert!(views.activate_titlebar_action(UiAuthorToolbarAction::CycleCanvasSize));
            assert_eq!(views.state.borrow().viewport, expected);
            assert_eq!(
                views.canvas_size_mode(),
                UiCanvasSizeMode::Fixed {
                    width: expected.x as u32,
                    height: expected.y as u32
                }
            );
            scene.update(Vec2::new(700., 500.), Default::default());
            assert_eq!(views.state.borrow().viewport, expected);
            assert!(views.fit_canvas());
            let state = views.state.borrow();
            assert!(state.pan.x >= 47.999 && state.pan.y >= 47.999);
            assert!(state.pan.x + state.viewport.x * state.zoom <= 676.001);
            assert!(state.pan.y + state.viewport.y * state.zoom <= 476.001);
        }
        assert!(views.activate_titlebar_action(UiAuthorToolbarAction::CycleCanvasSize));
        assert_eq!(views.canvas_size_mode(), UiCanvasSizeMode::Fullscreen);
        assert_eq!(views.state.borrow().viewport, Vec2::new(700., 500.));
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn absolute_zoom_anchors_center_and_can_replace_a_fit_below_ten_percent() {
        let (views, mut scene, _) = canvas_fixture();
        scene.update(Vec2::new(60., 60.), Default::default());
        assert!(views.fit_canvas());
        assert!(views.zoom_factor() < 0.1);
        let point = Vec2::new(30., 30.);
        let before = {
            let state = views.state.borrow();
            (point - state.pan) / state.zoom
        };
        assert!(views.set_zoom_factor(1.));
        assert_eq!(views.zoom_factor(), 1.);
        let state = views.state.borrow();
        let after = (point - state.pan) / state.zoom;
        assert!((after - before).length() < 0.001);
        let pan = state.pan;
        let epoch = state.epoch;
        drop(state);
        for bad in [f32::NAN, f32::INFINITY, 0., 0.09, 8.01] {
            assert!(!views.set_zoom_factor(bad));
            assert_eq!(views.zoom_factor(), 1.);
            assert_eq!(views.state.borrow().pan, pan);
            assert_eq!(views.state.borrow().epoch, epoch);
        }
        assert!(views.set_zoom_factor(8.));
        scene.update(Vec2::new(120., 90.), Default::default());
        assert_eq!(views.zoom_factor(), 8.);
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn manual_zoom_cancels_author_drag_candidate_without_submitting_it() {
        for zoom in [1.0, 1.5] {
            let (views, mut scene, _) = canvas_fixture();
            let size = Vec2::new(600., 400.);
            scene.update(size, pointer(Vec2::new(40., 39.), true, false));
            views.drain_actions();
            scene.update(size, pointer(Vec2::new(65., 54.), false, false));
            assert!(
                scene
                    .root()
                    .as_any()
                    .downcast_ref::<AuthorView>()
                    .unwrap()
                    .drag
                    .is_some()
            );
            assert!(views.set_zoom_factor(zoom));
            views.invalidate_changed_views(&mut scene);
            scene.update(size, pointer(Vec2::new(65., 54.), false, true));
            assert!(
                scene
                    .root()
                    .as_any()
                    .downcast_ref::<AuthorView>()
                    .unwrap()
                    .drag
                    .is_none()
            );
            assert!(views.drain_actions().is_empty());
            assert_eq!(views.state.borrow().revision, 7);
        }
    }

    fn inspector_lease(views: &UiAuthorViews) -> UiInspectorLease {
        let snapshot = views.inspector_snapshot().unwrap();
        UiInspectorLease {
            revision: snapshot.revision,
            selected: snapshot.selected,
            selected_nodes: snapshot.selected_nodes,
            geometry: snapshot.geometry,
        }
    }

    #[test]
    fn render_surface_inspector_confirms_once_and_updates_the_embedded_scene_in_place() {
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
        use cell_project::{ProjectEditCursor, ProjectRevision};
        use cell_semantics::SemanticValue;
        const FIELD: &str = crate::inspector_schema::RENDER_SURFACE_FIELD;
        let (views, mut host, button) = canvas_fixture();
        let viewport = Vec2::new(960., 720.);
        host.set_surface_cache_enabled(false);
        host.update(viewport, Default::default());
        views.set_selection(Some(button));
        assert!(views.inspector_field(FIELD).is_none());
        let original = views.state.borrow().document.as_ref().unwrap().clone();
        views.set_selection(Some(original.root));
        let field = views.inspector_field(FIELD).unwrap();
        assert_eq!(field.value, "direct");
        assert!(!field.attribute.unwrap().resettable);
        assert!(
            views
                .submit_inspector_field(inspector_lease(&views), FIELD, "cached")
                .unwrap()
        );
        assert!(matches!(views.drain_actions().as_slice(),
            [UiAuthorAction::SetProperties { edits, revision: 7 }]
            if edits.len() == 1 && edits[0].node == original.root
            && edits[0].property == FIELD && edits[0].value == SemanticValue::Text("cached".into())));
        assert_eq!(views.inspector_field(FIELD).unwrap().value, "direct");
        assert!(host.surface_plans().is_empty());

        let before = original.nodes[&original.root].clone();
        drop(original);
        let mut after = before.clone();
        after
            .attributes
            .insert("render-surface".into(), "cached".into());
        let mut ids = SequenceIdGenerator::new(183_526_200);
        let cursor = ProjectEditCursor {
            session: ids.generate(),
            seq: 7,
        };
        let next = ProjectEditCursor { seq: 8, ..cursor };
        views.bind_author_cursor(Some(cursor));
        let receipt = crate::UiPropertyReceipt {
            project: ids.generate(),
            asset: ids.generate(),
            project_revision: ProjectRevision::new(7),
            before_revision: 7,
            after_revision: 8,
            before_cursor: cursor,
            after_cursor: next,
            nodes: vec![crate::UiPropertyNodePatch {
                before: before.clone(),
                after: after.clone(),
            }],
        };
        let inner_root = views
            .state
            .borrow()
            .preview
            .as_ref()
            .unwrap()
            .scene()
            .root()
            .id();
        assert!(views.apply_property_receipt(&receipt));
        views.invalidate_changed_views(&mut host);
        host.update(viewport, Default::default());
        assert!(
            host.surface_plans()
                .iter()
                .any(|plan| plan.owner == inner_root)
        );
        assert!(
            views
                .state
                .borrow()
                .preview
                .as_ref()
                .unwrap()
                .scene()
                .surface_plans()
                .is_empty()
        );
        assert_eq!(views.inspector_field(FIELD).unwrap().value, "cached");
        assert!(
            views
                .reset_inspector_attribute(inspector_lease(&views), FIELD)
                .unwrap()
        );
        assert!(matches!(views.drain_actions().as_slice(),
            [UiAuthorAction::SetProperties { edits, revision: 8 }]
            if edits.len() == 1 && edits[0].property == FIELD && edits[0].value == SemanticValue::Null));
        let clear = crate::UiPropertyReceipt {
            before_revision: 8,
            after_revision: 9,
            before_cursor: next,
            after_cursor: ProjectEditCursor { seq: 9, ..cursor },
            nodes: vec![crate::UiPropertyNodePatch {
                before: after,
                after: before,
            }],
            ..receipt
        };
        assert!(views.apply_property_receipt(&clear));
        views.invalidate_changed_views(&mut host);
        host.update(viewport, Default::default());
        assert!(host.surface_plans().is_empty());
        assert_eq!(
            views
                .state
                .borrow()
                .preview
                .as_ref()
                .unwrap()
                .scene()
                .root()
                .id(),
            inner_root
        );
        assert_eq!(views.inspector_field(FIELD).unwrap().value, "direct");
    }

    #[test]
    fn typed_input_attributes_preserve_whitespace_and_confirm_current_read_only_without_mutation() {
        let (views, _, node) = canvas_fixture();
        let mut document = (**views.state.borrow().document.as_ref().unwrap()).clone();
        document.nodes.get_mut(&node).unwrap().tag = "TextInput".into();
        document
            .nodes
            .get_mut(&node)
            .unwrap()
            .attributes
            .insert("read-only".into(), "true".into());
        let original = Arc::new(document);
        views.set_document(Some(original.clone()), 10);
        views.set_selection(Some(node));
        assert!(
            views
                .submit_inspector_field(inspector_lease(&views), "attribute.read-only", "false")
                .unwrap()
        );
        let actions = views.drain_actions();
        let [
            UiAuthorAction::SetProperties {
                edits,
                revision: 10,
            },
        ] = actions.as_slice()
        else {
            panic!("one batch expected")
        };
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].property, "attribute.read-only");
        assert_eq!(
            edits[0].value,
            cell_semantics::SemanticValue::Text("false".into())
        );
        assert!(
            views
                .reset_inspector_attribute(inspector_lease(&views), "attribute.read-only")
                .unwrap()
        );
        assert!(matches!(views.drain_actions().as_slice(),
            [UiAuthorAction::SetProperties { edits, revision: 10 }]
            if edits.len() == 1 && edits[0].property == "attribute.read-only"
                && edits[0].value == cell_semantics::SemanticValue::Null));
        assert!(
            views
                .submit_inspector_field(
                    inspector_lease(&views),
                    "attribute.placeholder",
                    "  多个值  "
                )
                .unwrap()
        );
        assert!(
            matches!(views.drain_actions().as_slice(), [UiAuthorAction::SetProperties { edits, .. }] if edits[0].value == cell_semantics::SemanticValue::Text("  多个值  ".into()))
        );
        assert!(
            !views
                .submit_inspector_field(inspector_lease(&views), "attribute.bind", "secret")
                .unwrap()
        );
        assert!(Arc::ptr_eq(
            &original,
            views.state.borrow().document.as_ref().unwrap()
        ));
        assert_eq!(views.state.borrow().revision, 10);
    }

    #[test]
    fn common_multi_selection_attribute_is_one_batch_and_invalid_candidate_is_not_enqueued() {
        let (views, _, first) = canvas_fixture();
        let mut document = (**views.state.borrow().document.as_ref().unwrap()).clone();
        document.nodes.get_mut(&first).unwrap().tag = "Label".into();
        document
            .nodes
            .get_mut(&first)
            .unwrap()
            .attributes
            .insert("font-size".into(), "12".into());
        let mut other = ui_editor::layout_document::UiLayoutNode::new("Button");
        let second = other.id;
        other.attributes.insert("font-size".into(), "20".into());
        let slot = *document.layout(first).unwrap();
        document
            .nodes
            .get_mut(&document.root)
            .unwrap()
            .children
            .push(ui_editor::layout_document::ChildLink {
                public_slot: None,
                child: second,
                slot,
            });
        document.nodes.insert(second, other);
        let original = Arc::new(document);
        views.set_document(Some(original.clone()), 20);
        views.set_selections(Some(first), vec![first, second]);
        let fields = views.inspector_snapshot().unwrap().fields;
        assert!(
            fields
                .iter()
                .find(|field| field.key == "attribute.font-size")
                .unwrap()
                .mixed
        );
        assert!(!fields.iter().any(|field| field.key == "attribute.type"));
        assert!(
            views
                .submit_inspector_field(inspector_lease(&views), "attribute.font-size", "30")
                .unwrap()
        );
        assert!(
            matches!(views.drain_actions().as_slice(), [UiAuthorAction::SetProperties { edits, revision: 20 }] if edits.len() == 2 && edits.iter().all(|edit| edit.property == "attribute.font-size"))
        );
        assert!(
            views
                .submit_inspector_field(inspector_lease(&views), "attribute.font-size", "-2")
                .is_err()
        );
        assert!(views.drain_actions().is_empty());
        assert!(Arc::ptr_eq(
            &original,
            views.state.borrow().document.as_ref().unwrap()
        ));
    }

    #[test]
    fn reset_reveals_css_source_and_theme_update_retains_preview_identity_and_author_revision() {
        let (views, _, node) = canvas_fixture();
        let mut document = (**views.state.borrow().document.as_ref().unwrap()).clone();
        document.nodes.get_mut(&node).unwrap().tag = "Label".into();
        document.nodes.get_mut(&node).unwrap().text = "Theme".into();
        document
            .nodes
            .get_mut(&node)
            .unwrap()
            .attributes
            .insert("font-size".into(), "34".into());
        document.stylesheet = "Label { font-size: 21; color: token(color.text); }".into();
        views.set_document(Some(Arc::new(document.clone())), 30);
        views.set_selection(Some(node));
        assert!(
            views
                .reset_inspector_attribute(inspector_lease(&views), "attribute.font-size")
                .unwrap()
        );
        assert!(
            matches!(views.drain_actions().as_slice(), [UiAuthorAction::SetProperties { edits, .. }] if edits[0].value == cell_semantics::SemanticValue::Null)
        );
        document
            .nodes
            .get_mut(&node)
            .unwrap()
            .attributes
            .remove("font-size");
        let original = Arc::new(document);
        views.set_document(Some(original.clone()), 31);
        views.set_selection(Some(node));
        let field = views
            .inspector_snapshot()
            .unwrap()
            .fields
            .into_iter()
            .find(|field| field.key == "attribute.font-size")
            .unwrap();
        assert_eq!(field.value, "21");
        assert_eq!(
            field.attribute.unwrap().source,
            crate::inspector_schema::UiInspectorValueSource::CssLiteral
        );
        let (widget, generation) = {
            let state = views.state.borrow();
            let geometry = state.preview.as_ref().unwrap().geometry().unwrap();
            (geometry.nodes[&node].widget, geometry.generation)
        };
        assert!(views.set_theme(eui::Theme::light()).unwrap());
        let state = views.state.borrow();
        let preview = state.preview.as_ref().unwrap();
        assert_eq!(preview.geometry().unwrap().nodes[&node].widget, widget);
        assert!(
            preview
                .geometry()
                .unwrap()
                .generation
                .same_instance(generation)
        );
        preview
            .scene()
            .with_widget(widget, |widget| {
                let label = widget.as_any().downcast_ref::<eui::Label>().unwrap();
                assert_eq!(label.style().font_size, 21.);
                assert_eq!(label.style().text_color, eui::Theme::light().palette.text);
            })
            .unwrap();
        assert_eq!(state.revision, 31);
        assert!(Arc::ptr_eq(&original, state.document.as_ref().unwrap()));
        drop(state);
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn canvas_uses_full_origin_independent_of_floating_toolbar() {
        let (views, _, _) = canvas_fixture();
        let mut canvas = AuthorView::new(Kind::Canvas, views.state.clone());
        canvas.arrange_in_slot(Rect::from_min_max(
            Vec2::new(20., 50.),
            Vec2::new(620., 450.),
        ));
        let state = views.state.borrow();
        assert_eq!(
            canvas.point(canvas.bounds.min + state.pan, &state),
            Vec2::ZERO
        );
        assert_eq!(state.canvas_origin, canvas.bounds.min);
    }

    #[test]
    fn viewport_preset_arranges_preview_and_invalidates_drag_lease_without_document_edit() {
        let (views, mut scene, id) = canvas_fixture();
        let size = Vec2::new(600., 400.);
        let old = views.geometry_generation().unwrap();
        let original = views.state.borrow().document.clone().unwrap();
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        views.drain_actions();
        scene.update(size, pointer(Vec2::new(65., 54.), false, false));
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<AuthorView>()
                .unwrap()
                .drag
                .is_some()
        );
        assert!(views.activate_titlebar_action(UiAuthorToolbarAction::CycleCanvasSize));
        views.invalidate_changed_views(&mut scene);
        scene.update(size, eui::UiInput::default());
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<AuthorView>()
                .unwrap()
                .drag
                .is_none()
        );
        assert_ne!(views.geometry_generation(), Some(old));
        {
            let s = views.state.borrow();
            assert_eq!(s.viewport, Vec2::new(1024., 768.));
            assert_eq!(
                s.preview.as_ref().unwrap().geometry().unwrap().viewport,
                s.viewport
            );
            assert!(Arc::ptr_eq(&original, s.document.as_ref().unwrap()));
            assert_eq!(s.document.as_ref().unwrap().layout(id), original.layout(id));
        }
        assert!(views.drain_actions().is_empty());
        let lease = views.geometry_generation();
        assert!(views.activate_titlebar_action(UiAuthorToolbarAction::ZoomIn));
        assert_eq!(views.geometry_generation(), lease);
        assert_eq!(views.state.borrow().viewport, Vec2::new(1024., 768.));
    }
    #[test]
    fn rebinding_existing_sidebar_source_keeps_layout_mesh_and_identity_clean() {
        for kind in [Kind::Hierarchy, Kind::Palette] {
            let (views, _, _) = canvas_fixture();
            let view = AuthorView::new(kind, views.state.clone());
            let id = view.id;
            let mut scene = eui::UiScene::new(view);
            let size = Vec2::new(400., 600.);
            scene.update(size, Default::default());
            for _ in 0..3 {
                views.rebind_sidebars(&mut scene, &[id]);
                let frame = scene.update(size, Default::default());
                assert_eq!(
                    frame.timings.layout_passes, 0,
                    "same source sidebar must not request layout"
                );
                assert!(
                    !frame.mesh_changed,
                    "same source sidebar must not invalidate mesh"
                );
                assert_eq!(
                    frame.timings.tree_nodes_visited, 0,
                    "same source binding must not invalidate the structural index or rescan the tree"
                );
                scene
                    .with_widget(id, |widget| {
                        assert!(Rc::ptr_eq(
                            &widget.as_any().downcast_ref::<AuthorView>().unwrap().state,
                            &views.state
                        ))
                    })
                    .unwrap();
            }
        }
    }
    #[test]
    fn palette_is_a_separate_accessible_view_and_rebind_discards_old_input() {
        let (views, _, _) = canvas_fixture();
        let palette = AuthorView::new(Kind::Palette, views.state.clone());
        let hierarchy = AuthorView::new(Kind::Hierarchy, views.state.clone());
        assert_eq!(palette.semantics_children().len(), 0);
        assert_eq!(
            hierarchy.semantics_children().len(),
            hierarchy.rows(&views.state.borrow()).len() + 3
        );
        let mut hierarchy = hierarchy;
        let id = hierarchy.id;
        hierarchy.keyboard_revision = Some(views.state.borrow().revision);
        let mut scene = eui::UiScene::new(hierarchy);
        let (next, _, _) = canvas_fixture();
        let old_palette_target = palette.palette_controls.as_ref().unwrap().id();
        let mut next_palette = AuthorView::new(Kind::Palette, next.state.clone());
        next_palette.id = palette.id;
        assert!(
            next_palette
                .perform_semantics_action(old_palette_target, &eui::SemanticsAction::Activate)
                .is_none()
        );
        next.rebind_sidebars(&mut scene, &[id]);
        scene
            .with_widget(id, |widget| {
                let view = widget.as_any().downcast_ref::<AuthorView>().unwrap();
                assert!(Rc::ptr_eq(&view.state, &next.state));
                assert!(view.keyboard_revision.is_none());
            })
            .unwrap();
        assert!(!views.state.borrow().view_ids.contains(&id));
        assert_eq!(
            next.state
                .borrow()
                .view_ids
                .iter()
                .filter(|candidate| **candidate == id)
                .count(),
            1
        );
        let canvas = next.canvas_widget();
        assert!(matches!(
            canvas.as_any().downcast_ref::<AuthorView>().unwrap().kind,
            Kind::Canvas
        ));
        assert!(Rc::ptr_eq(
            &canvas.as_any().downcast_ref::<AuthorView>().unwrap().state,
            &next.state
        ));
    }

    #[test]
    fn palette_uses_author_registry_and_defaults_to_root() {
        let (views, _, _) = canvas_fixture();
        let root = views.state.borrow().document.as_ref().unwrap().root;
        assert_eq!(
            views.state.borrow().palette,
            ui_editor::layout_document::author_widget_tags(
                &ui_editor::layout_document::author_registry()
            )
        );
        let mut scene = eui::UiScene::new(AuthorView::new(Kind::Palette, views.state.clone()));
        // 搜索框和首个 Collapse 标题下方的第一张卡片。
        scene.update(
            Vec2::new(260., 500.),
            pointer(Vec2::new(30., 94.), true, false),
        );
        scene.update(
            Vec2::new(260., 500.),
            pointer(Vec2::new(30., 94.), false, true),
        );
        assert!(
            matches!(views.drain_actions().as_slice(),[UiAuthorAction::Create{parent,..}] if *parent==root)
        );
    }
    #[test]
    fn selection_tools_preserve_other_slots_and_exclude_descendant_moves() {
        let (views, _, id) = canvas_fixture();
        let root = views.state.borrow().document.as_ref().unwrap().root;
        views.set_selections(Some(id), vec![id, root]);
        let s = views.state.borrow();
        assert!(
            selected_move_roots(&s).is_empty(),
            "root selection cannot move the viewport root"
        );
        drop(s);
        views.set_selection(Some(id));
        let mut s = views.state.borrow_mut();
        AuthorView::select(
            &mut s,
            Some(root),
            eui::UiModifiers {
                shift: true,
                ..Default::default()
            },
        );
        assert_eq!(s.selected_nodes.len(), 2);
        AuthorView::select(
            &mut s,
            Some(root),
            eui::UiModifiers {
                command: true,
                ..Default::default()
            },
        );
        assert_eq!(s.selected_nodes, vec![id]);
        let original = *s.document.as_ref().unwrap().layout(id).unwrap();
        let changed = edit_field(original, "宽度", "50%").unwrap();
        if let (
            StoredSlot::Anchor {
                item: a,
                x: ax,
                y: ay,
                ..
            },
            StoredSlot::Anchor {
                item: b,
                x: bx,
                y: by,
                ..
            },
        ) = (original, changed)
        {
            assert_eq!(a.height, b.height);
            assert_eq!(a.margin, b.margin);
            assert_eq!((ax, ay), (bx, by));
        } else {
            panic!();
        }
    }
    #[test]
    fn presets_and_unit_conversion_require_current_geometry_and_keep_rect() {
        let (views, _, id) = canvas_fixture();
        views.set_selection(Some(id));
        let mut s = views.state.borrow_mut();
        let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
        let original = *s.document.as_ref().unwrap().layout(id).unwrap();
        for preset in [
            "左上",
            "上中",
            "右上",
            "左中",
            "居中",
            "右中",
            "左下",
            "下中",
            "右下",
            "横拉伸",
            "纵拉伸",
            "全拉伸",
        ] {
            assert!(
                lower_layout_tool(&s, "锚点预设", preset, Some(lease)).is_ok(),
                "{preset}"
            );
        }
        let percent = lower_layout_tool(&s, "宽度单位", "%", Some(lease)).unwrap()[0].1;
        assert!(
            matches!(percent, StoredSlot::Anchor { item: StoredItemLayout { width: StoredLength::Percent(v), .. }, .. } if (v - 0.125).abs() < 0.00001)
        );
        let auto = lower_layout_tool(&s, "宽度单位", "Auto", Some(lease)).unwrap()[0].1;
        assert!(matches!(
            auto,
            StoredSlot::Anchor {
                item: StoredItemLayout {
                    width: StoredLength::Auto,
                    ..
                },
                ..
            }
        ));
        assert!(lower_layout_tool(&s, "宽度单位", "%", None).is_err());
        cycle_viewport(&mut s);
        assert!(lower_layout_tool(&s, "锚点预设", "居中", Some(lease)).is_err());
        assert_eq!(*s.document.as_ref().unwrap().layout(id).unwrap(), original);
        s.read_only = true;
        let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
        assert!(lower_layout_tool(&s, "宽度单位", "Auto", Some(lease)).is_err());
    }
    #[test]
    fn multi_selection_field_edit_preserves_distinct_values_and_group_move_offsets_parent_once() {
        use ui_editor::layout_document::UiLayoutNode;
        let (views, _, id) = canvas_fixture();
        let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
        let panel = UiLayoutNode::new("AnchorPanel");
        let parent = panel.id;
        doc.add_node(
            doc.root,
            1,
            panel,
            eui::AnchorSlot::default().into_stored(),
            &WidgetFactoryRegistry::new(),
            LayoutBudget::default(),
        )
        .unwrap();
        doc.reparent(
            id,
            parent,
            0,
            ui_editor::layout_document::ReparentLayout::Preserve,
            &WidgetFactoryRegistry::new(),
            LayoutBudget::default(),
        )
        .unwrap();
        views.set_document(Some(Arc::new(doc)), 8);
        views.set_selections(Some(id), vec![id, parent]);
        let s = views.state.borrow();
        let roots = selected_move_roots(&s);
        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].0, parent);
        let fields = inspector_fields(&s);
        assert_eq!(
            fields.iter().find(|(key, _)| key == "宽度").unwrap().1,
            "多个值"
        );
        let document = s.document.as_ref().unwrap();
        let edits: Vec<_> = s
            .selected_nodes
            .iter()
            .map(|node| {
                (
                    *node,
                    edit_field(*document.layout(*node).unwrap(), "宽度", "240px").unwrap(),
                )
            })
            .collect();
        for (node, slot) in edits {
            let before = document.layout(node).unwrap().item().unwrap();
            let after = slot.item().unwrap();
            assert_eq!(after.width, StoredLength::Pixels(240.));
            assert_eq!(after.height, before.height);
            assert_eq!(after.margin, before.margin);
        }
    }
    #[test]
    fn keep_rect_stretch_rejects_overflow_and_reset_remains_explicit() {
        let (views, _, id) = canvas_fixture();
        views.set_selection(Some(id));
        let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
        let mut slot = *doc.layout(id).unwrap();
        if let StoredSlot::Anchor { x, .. } = &mut slot {
            *x = StoredAnchorAxis::Point {
                at: 0.,
                offset: -20.,
            };
        }
        doc.set_layout(
            id,
            slot,
            &WidgetFactoryRegistry::new(),
            LayoutBudget::default(),
        )
        .unwrap();
        views.set_document(Some(Arc::new(doc)), 8);
        let mut s = views.state.borrow_mut();
        let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
        assert!(lower_layout_tool(&s, "锚点预设", "全拉伸", Some(lease)).is_err());
        s.preset_keep_rect = false;
        assert!(lower_layout_tool(&s, "锚点预设", "全拉伸", Some(lease)).is_ok());
        s.viewport.x = 0.;
        let viewport = s.viewport;
        s.preview.as_mut().unwrap().arrange(viewport).unwrap();
        let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
        assert!(lower_layout_tool(&s, "宽度单位", "%", Some(lease)).is_err());
        assert_eq!(*s.document.as_ref().unwrap().layout(id).unwrap(), slot);
    }
    #[test]
    fn overlay_and_linear_units_use_real_layout_and_grow_is_not_silently_cleared() {
        for tag in ["OverlayPanel", "HBox", "VBox"] {
            let (views, _, id) = canvas_fixture();
            let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
            doc.nodes.get_mut(&doc.root).unwrap().tag = tag.into();
            let item = StoredItemLayout {
                width: StoredLength::Pixels(100.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            };
            let slot = if tag == "OverlayPanel" {
                StoredSlot::Overlay {
                    item,
                    horizontal: StoredAlign::Start,
                    vertical: StoredAlign::Start,
                }
            } else {
                StoredSlot::Linear {
                    item,
                    grow: 0.,
                    cross_align: StoredAlign::Start,
                }
            };
            doc.nodes.get_mut(&doc.root).unwrap().children[0].slot = slot;
            views.set_document(Some(Arc::new(doc)), 8);
            views.set_selection(Some(id));
            let s = views.state.borrow();
            assert!(s.error.is_none(), "{tag}: {:?}", s.error);
            let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
            for key in ["宽度单位", "高度单位"] {
                let edits = lower_layout_tool(&s, key, "%", Some(lease))
                    .unwrap_or_else(|error| panic!("{tag} {key}: {error}"));
                assert_eq!(edits.len(), 1);
            }
            assert!(lower_layout_tool(&s, "锚点预设", "居中", Some(lease)).is_err());
        }
        let (views, _, id) = canvas_fixture();
        let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
        doc.nodes.get_mut(&doc.root).unwrap().tag = "HBox".into();
        doc.nodes.get_mut(&doc.root).unwrap().children[0].slot = StoredSlot::Linear {
            item: StoredItemLayout {
                width: StoredLength::Auto,
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            grow: 1.,
            cross_align: StoredAlign::Start,
        };
        views.set_document(Some(Arc::new(doc)), 8);
        views.set_selection(Some(id));
        let s = views.state.borrow();
        let lease = s.preview.as_ref().unwrap().geometry().unwrap().generation;
        assert!(
            lower_layout_tool(&s, "宽度单位", "px", Some(lease))
                .unwrap_err()
                .contains("Grow")
        );
        assert!(lower_layout_tool(&s, "宽度单位", "Auto", Some(lease)).is_ok());
        assert!(matches!(
            s.document.as_ref().unwrap().layout(id).unwrap(),
            StoredSlot::Linear { grow: 1., .. }
        ));
    }
    #[test]
    fn canvas_group_drag_submits_one_batch_and_keeps_document_immutable() {
        use ui_editor::layout_document::UiLayoutNode;
        let (views, mut scene, first) = canvas_fixture();
        let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
        let node = UiLayoutNode::new("Button");
        let second = node.id;
        let second_slot = translated_slot(*doc.layout(first).unwrap(), Vec2::new(200., 0.));
        doc.add_node(
            doc.root,
            1,
            node,
            second_slot,
            &WidgetFactoryRegistry::new(),
            LayoutBudget::default(),
        )
        .unwrap();
        views.set_document(Some(Arc::new(doc)), 8);
        views.set_selections(Some(first), vec![first, second]);
        let size = Vec2::new(600., 400.);
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        views.drain_actions();
        scene.update(size, pointer(Vec2::new(65., 54.), false, false));
        assert!(views.drain_actions().is_empty());
        scene.update(size, pointer(Vec2::new(65., 54.), false, true));
        let actions = views.drain_actions();
        let [
            UiAuthorAction::SetSlots {
                edits,
                revision: 8,
                generation: Some(_),
                ..
            },
        ] = actions.as_slice()
        else {
            panic!("{actions:?}");
        };
        assert_eq!(edits.len(), 2);
        let s = views.state.borrow();
        let doc = s.document.as_ref().unwrap();
        for (id, slot) in edits {
            assert_eq!(
                *slot,
                translated_slot(*doc.layout(*id).unwrap(), Vec2::new(25., 15.))
            );
        }
        assert_eq!(doc.layout(second), Some(&second_slot));
    }
    #[test]
    fn dragging_selected_linear_descendant_moves_selected_ancestor_once() {
        use ui_editor::layout_document::{ReparentLayout, UiLayoutNode};
        let (views, mut scene, child) = canvas_fixture();
        let mut doc = (**views.state.borrow().document.as_ref().unwrap()).clone();
        let node = UiLayoutNode::new("VBox");
        let parent = node.id;
        let slot = StoredSlot::Anchor {
            item: StoredItemLayout {
                width: StoredLength::Pixels(300.),
                height: StoredLength::Pixels(200.),
                ..Default::default()
            },
            x: Default::default(),
            y: Default::default(),
            pivot: [0., 0.],
        };
        doc.add_node(
            doc.root,
            1,
            node,
            slot,
            &WidgetFactoryRegistry::new(),
            LayoutBudget::default(),
        )
        .unwrap();
        let child_slot = StoredSlot::Linear {
            item: StoredItemLayout {
                width: StoredLength::Pixels(100.),
                height: StoredLength::Pixels(40.),
                ..Default::default()
            },
            grow: 0.,
            cross_align: StoredAlign::Start,
        };
        doc.reparent(
            child,
            parent,
            0,
            ReparentLayout::Explicit(child_slot),
            &WidgetFactoryRegistry::new(),
            LayoutBudget::default(),
        )
        .unwrap();
        views.set_document(Some(Arc::new(doc)), 8);
        views.set_selections(Some(child), vec![child, parent]);
        let size = Vec2::new(600., 400.);
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        views.drain_actions();
        scene.update(size, pointer(Vec2::new(65., 54.), false, false));
        scene.update(size, pointer(Vec2::new(65., 54.), false, true));
        let actions = views.drain_actions();
        let [UiAuthorAction::SetSlots { edits, .. }] = actions.as_slice() else {
            panic!("{actions:?}");
        };
        assert_eq!(
            edits,
            &vec![(parent, translated_slot(slot, Vec2::new(25., 15.)))]
        );
        assert_eq!(
            views
                .state
                .borrow()
                .document
                .as_ref()
                .unwrap()
                .layout(child),
            Some(&child_slot)
        );
    }
    #[test]
    fn remaining_slot_fields_validate_and_preserve_independent_values() {
        let item = StoredItemLayout {
            margin: [1., 2., 3., 4.],
            ..Default::default()
        };
        let grid = StoredSlot::Grid {
            row: 2,
            column: 3,
            item,
            horizontal: StoredAlign::End,
            vertical: StoredAlign::Center,
        };
        assert!(matches!(
            edit_field(grid, "行", "5"),
            Some(StoredSlot::Grid {
                row: 5,
                column: 3,
                horizontal: StoredAlign::End,
                vertical: StoredAlign::Center,
                ..
            })
        ));
        assert!(edit_field(grid, "列", "65536").is_none());
        assert!(edit_field(grid, "行", "-1").is_none());
        assert!(edit_field(grid, "水平对齐", "Center").is_some());
        let wrap = StoredSlot::Wrap { item };
        assert_eq!(
            edit_field(wrap, "宽度", "35%")
                .unwrap()
                .item()
                .unwrap()
                .margin,
            item.margin
        );
        let dock = StoredSlot::Dock {
            region: StoredDockRegion::Left,
            size: StoredDockSize::Pixels(100.),
            min_size: 20.,
            max_size: Some(300.),
            resizable: true,
            item,
            horizontal: StoredAlign::End,
            vertical: StoredAlign::Center,
        };
        assert!(matches!(
            edit_field(dock, "区域尺寸", "0.5fr"),
            Some(StoredSlot::Dock {
                size: StoredDockSize::Fraction(0.5),
                min_size: 20.,
                max_size: Some(300.),
                resizable: true,
                ..
            })
        ));
        assert!(edit_field(dock, "区域尺寸", "NaNfr").is_none());
        assert!(edit_field(dock, "区域最大尺寸", "10").is_none());
        let center = edit_field(dock, "停靠区域", "Center").unwrap();
        assert!(matches!(
            center,
            StoredSlot::Dock {
                region: StoredDockRegion::Center,
                size: StoredDockSize::Pixels(0.),
                min_size: 0.,
                max_size: None,
                resizable: false,
                ..
            }
        ));
        assert_eq!(center.item(), Some(item));
        assert!(
            !slot_field_specs(center)
                .iter()
                .any(|field| field.label == "区域尺寸")
        );
        for region in ["Top", "Bottom", "Left", "Right"] {
            let edge = edit_field(center, "停靠区域", region).unwrap();
            assert!(matches!(
                edge,
                StoredSlot::Dock {
                    size: StoredDockSize::Pixels(120.),
                    min_size: 0.,
                    max_size: None,
                    resizable: false,
                    horizontal: StoredAlign::End,
                    vertical: StoredAlign::Center,
                    ..
                }
            ));
            assert_eq!(edge.item(), Some(item));
        }
        assert!(matches!(
            edit_field(dock, "停靠区域", "Right"),
            Some(StoredSlot::Dock {
                size: StoredDockSize::Pixels(100.),
                min_size: 20.,
                max_size: Some(300.),
                resizable: true,
                ..
            })
        ));
    }

    fn remaining_grid_document() -> (LayoutDocument, Vec<UiNodeId>) {
        use ui_editor::layout_document::UiLayoutNode;
        let mut root = UiLayoutNode::new("UniformGridPanel");
        root.attributes.insert("cell-size".into(), "200 100".into());
        root.attributes.insert("columns".into(), "2".into());
        let mut doc = LayoutDocument::new("Grid fields", root);
        let mut ids = Vec::new();
        for column in 0..2 {
            let id = doc
                .add_node(
                    doc.root,
                    column as usize,
                    UiLayoutNode::new("Button"),
                    StoredSlot::Grid {
                        row: 0,
                        column,
                        item: StoredItemLayout {
                            width: StoredLength::Pixels(80.),
                            height: StoredLength::Pixels(30.),
                            margin: [column as f32, 0., 0., 0.],
                            ..Default::default()
                        },
                        horizontal: if column == 0 {
                            StoredAlign::Start
                        } else {
                            StoredAlign::End
                        },
                        vertical: StoredAlign::Start,
                    },
                    &WidgetFactoryRegistry::new(),
                    LayoutBudget::default(),
                )
                .unwrap();
            ids.push(id);
        }
        (doc, ids)
    }

    #[test]
    fn grid_conversion_uses_cell_basis_and_rejects_auto_and_old_viewport() {
        let (doc, ids) = remaining_grid_document();
        let views = UiAuthorViews::new();
        views.set_document(Some(Arc::new(doc.clone())), 12);
        views.set_selection(Some(ids[0]));
        let mut canvas = views.canvas_widget();
        canvas.layout(Vec2::ZERO, Vec2::new(800., 600.));
        let lease = views.geometry_generation().unwrap();
        let edits = lower_layout_tool(&views.state.borrow(), "宽度单位", "%", Some(lease)).unwrap();
        assert_eq!(edits[0].1.item().unwrap().width, StoredLength::Percent(0.4));
        // 首次 Fullscreen 宿主尺寸为 800×600，因此第一个固定预设的几何相同；
        // 下一个预设才会改变实际宿主尺寸。
        cycle_viewport(&mut views.state.borrow_mut());
        cycle_viewport(&mut views.state.borrow_mut());
        assert!(lower_layout_tool(&views.state.borrow(), "宽度单位", "%", Some(lease)).is_err());
        let mut auto = doc;
        auto.nodes
            .get_mut(&auto.root)
            .unwrap()
            .attributes
            .remove("cell-size");
        views.set_document(Some(Arc::new(auto)), 13);
        let generation = views.geometry_generation();
        assert_eq!(
            lower_layout_tool(&views.state.borrow(), "宽度单位", "Auto", generation).unwrap()[0]
                .1
                .item()
                .unwrap()
                .width,
            StoredLength::Auto
        );
        assert_eq!(
            lower_layout_tool(&views.state.borrow(), "宽度单位", "px", generation).unwrap()[0]
                .1
                .item()
                .unwrap()
                .width,
            StoredLength::Pixels(80.)
        );
        assert!(lower_layout_tool(&views.state.borrow(), "宽度单位", "px", Some(lease)).is_err());
        assert!(lower_layout_tool(&views.state.borrow(), "宽度单位", "Auto", Some(lease)).is_err());
        assert!(
            lower_layout_tool(
                &views.state.borrow(),
                "宽度单位",
                "%",
                views.geometry_generation()
            )
            .is_err()
        );
    }

    #[test]
    fn grid_canvas_requires_cell_coordinates_for_moves_but_supports_resize() {
        let (doc, ids) = remaining_grid_document();
        let views = UiAuthorViews::new();
        views.set_document(Some(Arc::new(doc)), 12);
        // 将测试控件置于可见客户区内，避开标尺覆盖区域。
        views.state.borrow_mut().pan = Vec2::new(24., 24.);
        let mut scene = eui::UiScene::new(AuthorView::new(Kind::Canvas, views.state.clone()));
        let size = Vec2::new(600., 400.);
        scene.update(size, eui::UiInput::default());
        let (bounds, origin) = {
            let state = views.state.borrow();
            (
                state.preview.as_ref().unwrap().geometry().unwrap().nodes[&ids[0]].actual_bounds,
                state.pan,
            )
        };
        assert_eq!(bounds.size(), Vec2::new(80., 30.));
        let interior = origin + bounds.min + Vec2::new(20., 10.);
        scene.update(size, pointer(interior, true, false));
        assert_eq!(views.state.borrow().selected, Some(ids[0]));
        views.drain_actions();
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<AuthorView>()
                .unwrap()
                .drag
                .is_none()
        );
        scene.update(size, pointer(interior + Vec2::new(20., 10.), false, true));
        assert!(views.drain_actions().is_empty());
        let handle = origin + bounds.max - Vec2::new(1., 1.);
        scene.update(size, pointer(handle, true, false));
        assert_eq!(views.state.borrow().selected, Some(ids[0]));
        views.drain_actions();
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<AuthorView>()
                .unwrap()
                .drag
                .as_ref()
                .is_some_and(|drag| drag.resize)
        );
        scene.update(size, pointer(handle + Vec2::new(10., 10.), false, false));
        scene.update(size, pointer(handle + Vec2::new(10., 10.), false, true));
        assert!(
            matches!(views.drain_actions().as_slice(), [UiAuthorAction::SetSlot { node, slot: StoredSlot::Grid { row: 0, column: 0, item: StoredItemLayout { width: StoredLength::Pixels(90.), height: StoredLength::Pixels(40.), .. }, .. }, .. }] if *node == ids[0])
        );
    }
    #[test]
    fn dock_center_to_edge_default_remains_visible_in_real_preview() {
        use ui_editor::layout_document::UiLayoutNode;
        let registry = WidgetFactoryRegistry::new();
        for region in ["Top", "Bottom", "Left", "Right"] {
            let mut doc = LayoutDocument::new("Dock region edit", UiLayoutNode::new("DockPanel"));
            let slot = edit_field(
                StoredSlot::dock(StoredDockRegion::Center),
                "停靠区域",
                region,
            )
            .unwrap();
            let id = doc
                .add_node(
                    doc.root,
                    0,
                    UiLayoutNode::new("Button"),
                    slot,
                    &registry,
                    LayoutBudget::default(),
                )
                .unwrap();
            let mut preview =
                LayoutPreview::build(&doc, 1, &registry, LayoutBudget::default()).unwrap();
            preview.arrange(Vec2::new(600., 400.)).unwrap();
            let geometry = &preview.geometry().unwrap().nodes[&id];
            assert!(geometry.visible);
            assert!(
                geometry.actual_bounds.width() > 0. && geometry.actual_bounds.height() > 0.,
                "{region}: {:?}",
                geometry.actual_bounds
            );
        }
    }
    #[test]
    fn author_surface_is_orthogonal_and_cancels_only_canvas_draft() {
        let (views, mut scene, _) = canvas_fixture();
        let size = Vec2::new(600., 400.);
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        views.drain_actions();
        scene.update(size, pointer(Vec2::new(55., 44.), false, false));
        assert!(views.has_unconfirmed_canvas_draft(&scene));
        let root = views.state.borrow().document.as_ref().unwrap().root;
        views
            .state
            .borrow_mut()
            .actions
            .push(UiAuthorAction::Save { root, revision: 7 });
        assert!(views.set_surface(UiAuthorSurface::Logic));
        views.cancel_canvas_drafts(&mut scene);
        assert!(!views.has_unconfirmed_canvas_draft(&scene));
        assert_eq!(views.mode(), UiAuthorMode::Design);
        assert!(matches!(
            views.drain_actions().as_slice(),
            [UiAuthorAction::Save { revision: 7, .. }]
        ));
        assert_eq!(views.inspector_snapshot().unwrap().revision, 7);
        scene.update(size, pointer(Vec2::new(65., 54.), false, true));
        scene.update(size, pointer(Vec2::new(40., 39.), true, false));
        assert!(!views.has_unconfirmed_canvas_draft(&scene));
        assert!(views.drain_actions().is_empty());
        assert!(hierarchy_command(&views.state.borrow(), 0).is_none());
        assert!(palette_command(&views.state.borrow(), 0).is_none());
        views.activate_titlebar_mode(UiAuthorMode::Preview);
        assert_eq!(views.surface(), UiAuthorSurface::Logic);
        assert!(views.set_surface(UiAuthorSurface::Layout));
        assert_eq!(views.mode(), UiAuthorMode::Preview);
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn behavior_entries_use_domain_widget_capabilities() {
        use ui_editor::layout_document::UiLayoutNode;
        for (tag, expected) in [
            ("Button", vec!["ui.activate"]),
            ("TextInput", vec!["ui.value_changed", "ui.submitted"]),
            ("Label", vec![]),
        ] {
            let root = UiLayoutNode::new(tag);
            let id = root.id;
            let document = LayoutDocument::new("capabilities", root);
            let events = behavior_events(&document, Some(id));
            assert_eq!(
                events
                    .iter()
                    .map(|event| event.host_event.as_str())
                    .collect::<Vec<_>>(),
                expected
            );
            let owner_events = behavior_events(&document, None);
            assert_eq!(
                owner_events
                    .iter()
                    .map(|event| event.host_event.as_str())
                    .collect::<Vec<_>>(),
                vec!["ui.mount", "ui.unmount"]
            );
        }
    }
    #[test]
    fn logic_surface_rejects_preview_input_and_automation_without_runtime_mutation() {
        use crate::author_preview::automation::PreviewAutomationTarget;
        let (views, mut scene, node) = text_preview_fixture();
        let observation = views.observe_preview_automation().unwrap();
        let inner = observation
            .nodes
            .iter()
            .find(|item| item.source == node)
            .unwrap();
        let target = PreviewAutomationTarget {
            generation: observation.generation,
            source: node,
            target: inner.target,
        };
        views.set_surface(UiAuthorSurface::Logic);
        assert!(
            views
                .perform_preview_automation(
                    &target,
                    eui::SemanticsAction::SetValue("wrong".into()),
                    true
                )
                .is_err()
        );
        scene.update_with_event(
            Vec2::new(600., 400.),
            Default::default(),
            UiEventKind::Text(eui::UiTextEvent {
                text: "wrong".into(),
            }),
        );
        assert_eq!(preview_text(&views, node), "original");
        assert!(views.clipboard_context().is_none());
        assert!(views.drain_actions().is_empty());
        assert_eq!(views.mode(), UiAuthorMode::Preview);
    }
}
