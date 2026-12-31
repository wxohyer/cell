//! 声明式 `Graph Studio` 工作台（零 `blueprint*`、`db`、`cell_project` 或 VM/Wasm 依赖）。
//!
//! 整体架构对齐 `examples/eui_studio`，全部由声明式 XML/CSS（`ui/shell.eui.xml` + `ui/studio.eui.css`）
//! 驱动 `eui_components::Workbench`：
//! - **顶部 `WorkbenchTitleBar`**：左侧品牌与当前场景徽章；右侧两组控件（`Theme` 浅色/深色/系统 + `Motion` 系统/利落/弹簧/减弱）与布局切换按钮；
//! - **左侧 `PrimarySideBar`**：`Collapse` 折叠导航分组（核心实验室、多领域示例、6 档规模压测、快捷测试），负责主导测试导航；
//! - **中央 `WorkbenchViewGrid`**：多标签测试场景工作区，点左栏导航打开或切换对应场景标签页，标签切换反向联动左右面板；
//! - **右侧 `SecondarySideBar`**：属性检视与操作面板（`外观`、`交互`、`性能` 三个页签，含流光光球独立子页、距离场微交互、8 项 A/B 开关与 `StudioPreset` JSON 导入导出）；
//! - **底部 `PanelRegion` 与 `WorkbenchBottomBar`**：实时帧耗时/显存遥测抽屉与轻量状态栏。

pub mod canvas_widget;
pub mod declarative_shell;
pub mod mock_graphs;
pub mod preset_io;

use std::collections::{BTreeMap, HashSet};

use cell_graphics::paint_image::ExternalImageId;
use eui::{
    Button, Checkbox, Collapse, DeclarativeUi, SegmentedControl, Slider, ThemeMode, UiActionKind,
    UiActionValue, UiFrame, UiRuntime, UiSelectionKey, UiValue, Widget, WidgetId,
};
use eui_components::{SideBarHost, Workbench, WorkbenchRegion, WorkbenchView, WorkbenchViewGrid};
use eui_winit::{EuiApplication, FrameOutput, FramePolicy, UiGpuFrame, WindowSpec, run_app};
use graph_canvas::{
    ConnectDecision, DEFAULT_NODE_HEADER_HEIGHT, DEFAULT_PIN_ROW_GAP, GraphCamera, GraphCommand,
    GraphFrameTelemetry, GraphHostDelegate, GraphSelectionIntent, GraphSelectionState,
    GraphViewModel, GridPattern, GridStyleTokens, InteractionTokens, MAX_RETRACTING_WIRES,
    MarqueeMatchMode, MarqueeSession, NodeBatchParams, NodeDissolveState, NodeHeaderStyle,
    NodeKey, NodeLayoutCache, NodePinGpuBatch, NodePinInteractionState, NodeStyleTokens,
    NullSlotWidgetBuilder, PerfToggleConfig, PinFieldCandidate, PinFieldFeedback, PinFieldOutcome,
    PinKey, RerouteKey, RetractingWire, ScrollPhase, StudioPreset, TabletWireInteraction,
    TextProjectParams, WireGeometryCache, WireKey, WireKind, WireQualityConfig, WireStyleTokens,
    WireSyncParams, ZoomDecoupledTextCache, ZoomTextConfig, ZoomTextTrackMode,
    endpoint_delete_radius_px, selection_or_all_world_bounds,
};
use input::{
    UiGesture, UiGesturePhase, UiInputCommand, UiInputEventKind, UiInputFrame, UiInputKey,
    UiPointerButton,
};
use math::{Color32, Rect, Vec2};
use render::{GraphCanvasDrawData, GraphCanvasGpuTarget};
use web_time::{Duration, Instant};

use crate::canvas_widget::{
    DiagnosticBadgeOverlay, DissolveOverlay, NodeCreatePopup, NodeCreateTemplate,
    PinFieldOverlay, RetractingWireOverlay, StudioCanvasOverlay, StudioCanvasWidget,
    TextCompareOverlay, WirePreviewOverlay,
};
use crate::declarative_shell::{
    MotionChoice, SCENES, ThemeChoice, build_declarative_workbench, resolve_theme, scene_by_key,
    scene_by_page,
};
use crate::mock_graphs::{MockDomain, MockGraph};
use crate::preset_io::{export_preset_json, import_preset_json, snapshot_preset};

const TELEMETRY_REFRESH_INTERVAL: Duration = Duration::from_millis(250); // 4 Hz 状态栏节流
const DOUBLE_CLICK_MAX_INTERVAL: Duration = Duration::from_millis(450);
const DOUBLE_CLICK_MAX_DIST_PX: f32 = 8.0;

/// 画布测试场景类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StudioPage {
    WireLab,
    ThemeContrast,
    MultiDomain(MockDomain),
    TextZoomCompare,
    /// 节点规模压测档位（`200 / 500 / 1_000 / 2_000 / 5_000 / 10_000` 节点）。
    StressNodes(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct NodeBatchCacheKey {
    graph_revision: u64,
    zoom_bits: u32,
    pan_x_bits: u32,
    pan_y_bits: u32,
    /// 将微拉伸 pivot/scale 纳入批次缓存键，确保拉伸与收敛阶段节点/引脚/文字批次及时更新。
    stretch_pivot_x_bits: u32,
    stretch_pivot_y_bits: u32,
    stretch_scale_x_bits: u32,
    stretch_scale_y_bits: u32,
    stretch_pull_x_bits: u32,
    stretch_pull_y_bits: u32,
    vp_w_bits: u32,
    vp_h_bits: u32,
    dark_theme: bool,
    interaction_rev: u64,
    style_rev: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OverlayCacheKey {
    batch: NodeBatchCacheKey,
    page: StudioPage,
    text_track: ZoomTextTrackMode,
    text_lod_fade: bool,
    settled_alpha8: bool,
    tablet_mode: bool,
    has_gpu_error: bool,
    wire_full_rebuilds: u64,
    show_obb_wireframe: bool,
}

#[derive(Clone, Copy, Debug)]
enum ActiveCanvasGesture {
    Panning {
        last_local: Vec2,
        /// 记录发起平移的按键，防止其他键释放误杀或抢占当前手势。
        button: UiPointerButton,
    },
    MarqueeSelect,
    DraggingNode {
        node: NodeKey,
        grab_offset_world: Vec2,
    },
    DraggingReroute {
        wire: WireKey,
        reroute: RerouteKey,
        grab_offset_world: Vec2,
    },
    DraggingWire {
        source_pin: PinKey,
        source_color: Color32,
        /// 按下时的画布局部坐标，用于精确区分轻点（Tap）与拖拽（Drag）。
        press_local: Vec2,
        current_local: Vec2,
    },
    DisconnectPin {
        pin: PinKey,
    },
    DisconnectWire {
        wire: WireKey,
        press_local: Vec2,
    },
}

/// 自动化截图驱动（仅桌面测试环境变量 `GRAPH_STUDIO_AUTOSHOT_DIR` 开启时生效）。
#[cfg(not(target_arch = "wasm32"))]
struct AutoshotDriver {
    output_dir: std::path::PathBuf,
    step: usize,
    wait_frames: usize,
    pending_capture: bool,
    completed: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(not(target_arch = "wasm32"))]
impl AutoshotDriver {
    fn from_env() -> Option<Self> {
        let dir = std::env::var("GRAPH_STUDIO_AUTOSHOT_DIR").ok()?;
        if dir.trim().is_empty() {
            return None;
        }
        let path = std::path::PathBuf::from(dir);
        let _ = std::fs::create_dir_all(&path);
        Some(Self {
            output_dir: path,
            step: 0,
            wait_frames: 6,
            pending_capture: false,
            completed: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        })
    }
}

/// 自动化压测采样驱动（仅桌面环境变量 `GRAPH_STUDIO_BENCH_5000=1` 开启时生效）。
#[cfg(not(target_arch = "wasm32"))]
struct StressBenchDriver {
    phase: usize,
    frame_in_phase: usize,
    phase_start: Instant,
    frame_dts_ms: Vec<f64>,
    cpu_ms: Vec<f64>,
}

#[cfg(not(target_arch = "wasm32"))]
impl StressBenchDriver {
    const WARMUP: usize = 10;
    const SAMPLES: usize = 45;

    fn from_env() -> Option<Self> {
        let val = std::env::var("GRAPH_STUDIO_BENCH_5000").ok()?;
        if matches!(val.trim(), "1" | "true" | "TRUE") {
            Some(Self {
                phase: 0,
                frame_in_phase: 0,
                phase_start: Instant::now(),
                frame_dts_ms: Vec::with_capacity(Self::SAMPLES),
                cpu_ms: Vec::with_capacity(Self::SAMPLES),
            })
        } else {
            None
        }
    }

    fn phase_name(phase: usize) -> &'static str {
        match phase {
            0 => "S1_Nodes2000_Wires5000_Steady",
            1 => "S2_Nodes2000_Wires5000_Pan",
            2 => "S3_Nodes2000_Wires5000_DragNode",
            3 => "S4_Nodes10000_Wires25000_Steady",
            4 => "S5_Nodes10000_Wires25000_Pan",
            _ => "Done",
        }
    }

    fn percentile(mut vals: Vec<f64>, p: f64) -> f64 {
        if vals.is_empty() {
            return 0.0;
        }
        vals.sort_by(|a, b| a.total_cmp(b));
        let idx = ((vals.len() - 1) as f64 * p).round() as usize;
        vals[idx.min(vals.len() - 1)]
    }
}

/// 声明式 `Graph Studio` 桌面/Web 宿主应用。
pub struct GraphStudioApp {
    declarative: DeclarativeUi,
    /// 每个在 `WorkbenchViewGrid` 打开的场景页签对应的画布 `WidgetId`。
    scene_canvases: BTreeMap<String, WidgetId>,
    active_scene_key: String,
    page: StudioPage,
    theme_choice: ThemeChoice,
    system_mode: ThemeMode,
    motion_choice: MotionChoice,
    system_reduced_motion: bool,
    dark_theme: bool,
    classic_grid_active: bool,
    tablet_mode: bool,
    dim_unselected: bool,
    panel_visible: bool,
    stress_wire_density: f32,
    graph: MockGraph,
    camera: GraphCamera,
    node_style: NodeStyleTokens,
    wire_style: WireStyleTokens,
    wire_quality: WireQualityConfig,
    grid_style: GridStyleTokens,
    interaction_tokens: InteractionTokens,
    perf_toggles: PerfToggleConfig,
    text_config: ZoomTextConfig,
    node_layout: NodeLayoutCache,
    node_batch: NodePinGpuBatch,
    interaction: NodePinInteractionState,
    text_cache: ZoomDecoupledTextCache,
    touch_kit: TabletWireInteraction,
    wire_cache: WireGeometryCache,
    gpu_target: GraphCanvasGpuTarget,
    canvas_image_id: ExternalImageId,
    telemetry: GraphFrameTelemetry,
    last_cpu_layout_ms: f64,
    last_text_layout_ms: f64,
    last_gpu_error: Option<String>,
    last_action_notice: Option<String>,
    last_telemetry_update: Instant,
    last_status_left: String,
    last_status_right: String,
    telemetry_dirty: bool,
    visible_labels_count: usize,
    active_gesture: Option<ActiveCanvasGesture>,
    active_pin_field: Option<PinFieldOutcome>,
    node_create_popup: Option<NodeCreatePopup>,
    hovered_wire: Option<WireKey>,
    selected_reroute: Option<(WireKey, RerouteKey)>,
    selection_state: GraphSelectionState,
    active_marquee: Option<MarqueeSession>,
    marquee_match_mode: MarqueeMatchMode,
    marquee_include_wires: bool,
    left_drag_marquee_mode: bool,
    last_drag_test_note: String,
    interaction_rev: u64,
    style_rev: u64,
    node_batch_revision: u64,
    last_batch_key: Option<NodeBatchCacheKey>,
    last_overlay_key: Option<OverlayCacheKey>,
    last_wire_click: Option<(WireKey, Vec2, Instant)>,
    last_pointer_local: Option<Vec2>,
    retracting_wires: Vec<RetractingWire>,
    dissolve_state: NodeDissolveState,
    disconnect_cursor: Option<Vec2>,
    /// 是否正处于显式 `UiGesture::Scroll` 手指滑动阶段。
    touchpad_scrolling: bool,
    /// 是否正处于显式 `UiGesture::ScrollMomentum` 系统惯性阶段（无 Started 默认走 Discrete）。
    touchpad_momentum: bool,
    /// 当前触控板滑动/惯性手势是否由 Cmd+双指缩放发起，防止提前松开 Cmd 后残留惯性把画布甩向边界。
    cmd_zoom_gesture_active: bool,
    pending_pointer_up: bool,
    wire_gpu_needs_full_upload: bool,
    last_exported_json: Option<String>,
    fps_ema: f32,
    last_frame: Instant,
    elapsed_sec: f32,
    viewport_bounds: Rect,
    #[cfg(not(target_arch = "wasm32"))]
    autoshot: Option<AutoshotDriver>,
    #[cfg(not(target_arch = "wasm32"))]
    stress_bench: Option<StressBenchDriver>,
}

impl GraphStudioApp {
    /// 获取声明式 XML 节点的 `WidgetId`。
    fn id(&self, xml_id: &str) -> Option<WidgetId> {
        self.declarative.output().id(xml_id)
    }

    /// 返回当前激活场景页签对应的 `StudioCanvasWidget` 标识。
    fn active_canvas_widget_id(&self) -> Option<WidgetId> {
        self.scene_canvases
            .get(&self.active_scene_key)
            .copied()
            .or_else(|| self.id("canvas-wire-lab"))
    }

    /// 将所有 Token 与 8 项 A/B 开关同步到相机、布局缓存、连线缓存、文字配置与 GPU 管线。
    fn sync_subsystems_from_tokens(&mut self) {
        self.camera.config = self.interaction_tokens.camera;
        self.touch_kit.config = self.interaction_tokens.touch;
        self.wire_quality.viewport_culling = self.perf_toggles.viewport_culling;
        self.wire_quality.orb_layer_split = self.perf_toggles.orb_layer_split;
        self.wire_quality.adaptive_subdivision = self.perf_toggles.adaptive_subdivision;
        self.wire_quality.incremental_dirty_upload = self.perf_toggles.incremental_dirty_upload;
        self.text_config.lod_fade_enabled = self.perf_toggles.text_lod_fade_enabled;
        self.text_config.track_mode = self.perf_toggles.text_track_mode;
        self.node_layout.set_node_style(self.node_style);
        self.node_layout
            .set_viewport_culling(self.perf_toggles.viewport_culling);
        self.node_layout
            .set_lod_widget_min_zoom(self.perf_toggles.lod_widget_min_zoom);
        self.gpu_target
            .set_early_z_enabled(self.perf_toggles.early_z_enabled);
        self.gpu_target
            .set_dual_stage_wire_depth(self.wire_style.use_dual_stage_depth_dedup);
        self.style_rev = self.style_rev.wrapping_add(1);
    }

    /// 在中央 `WorkbenchViewGrid` 打开（或聚焦）指定测试场景，并联动左栏导航与右栏属性页签。
    pub fn open_or_activate_scene(&mut self, scene_key: &str, auto_focus_inspector: bool) {
        let Some(desc) = scene_by_key(scene_key) else {
            return;
        };

        // 1. 在中央 `WorkbenchViewGrid` 中确保该场景标签页存在并激活。
        if let Some(grid_id) = self.id("scene-view-grid") {
            let canvas_image_id = self.canvas_image_id;
            let key_owned = desc.key.to_owned();
            let title_owned = desc.tab_title.to_owned();
            let mut newly_created: Option<WidgetId> = None;
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(grid_id, |w| {
                    if let Some(grid) = w.as_any_mut().downcast_mut::<WorkbenchViewGrid>() {
                        if !grid.set_active_view("main", &key_owned) {
                            let canvas = StudioCanvasWidget::new(canvas_image_id);
                            newly_created = Some(canvas.id());
                            let view = WorkbenchView::new(
                                key_owned.clone(),
                                title_owned,
                                Box::new(canvas),
                            )
                            .closable(true);
                            let _ = grid.add_view("main", view);
                            let _ = grid.set_active_view("main", &key_owned);
                        }
                    }
                });
            if let Some(cid) = newly_created {
                self.scene_canvases.insert(desc.key.to_owned(), cid);
            }
        }

        // 2. 切换底层 MockGraph 与相机。
        self.active_scene_key = desc.key.to_owned();
        self.load_scene_graph(desc.page);

        // 3. 联动左侧导航高亮并展开对应 Collapse 分组。
        self.sync_nav_highlight(desc.key, desc.collapse_group_key);

        // 4. 联动右侧 SecondarySideBar 切换到该场景推荐的属性页签。
        if auto_focus_inspector {
            self.select_secondary_tab(desc.recommended_inspector_tab);
        }

        // 5. 同步顶部标题栏场景徽章与右侧统计读数。
        self.declarative.view_model_mut().insert(
            "studio.scene_badge".into(),
            UiValue::Text(desc.badge_text.into()),
        );
        self.sync_ui_readouts();
        self.declarative.apply_bindings();
        self.telemetry_dirty = true;
    }

    /// 按 `StudioPage` 切换测试场景（兼容外部测试与快捷入口）。
    pub fn switch_page(&mut self, page: StudioPage) {
        let desc = scene_by_page(page);
        self.open_or_activate_scene(desc.key, true);
    }

    /// 统一取消当前正在进行的全部画布手势与临时交互浮层（Escape / 失焦 / 切场景共用）。
    fn cancel_active_gesture(&mut self) {
        if let Some(gesture) = self.active_gesture.take() {
            match gesture {
                ActiveCanvasGesture::Panning { .. } => {
                    self.camera.end_pan_drag();
                }
                ActiveCanvasGesture::DraggingNode { .. }
                | ActiveCanvasGesture::DraggingReroute { .. } => {
                    self.wire_cache.notify_pointer_up();
                }
                _ => {}
            }
        }
        self.active_marquee = None;
        self.interaction.marquee_preview_nodes = None;
        self.active_pin_field = None;
        self.node_create_popup = None;
        self.selected_reroute = None;
        self.disconnect_cursor = None;
        self.interaction.active_reroute = None;
        self.touch_kit.cancel();
        self.clear_compatibility_highlights();
        self.interaction_rev = self.interaction_rev.wrapping_add(1);
        self.telemetry_dirty = true;
    }

    /// 内部加载指定场景图数据与默认相机。
    fn load_scene_graph(&mut self, page: StudioPage) {
        self.page = page;
        self.cancel_active_gesture();
        self.hovered_wire = None;
        self.retracting_wires.clear();
        self.dissolve_state.clear();
        self.text_cache.clear();
        self.last_batch_key = None;
        self.last_overlay_key = None;
        self.wire_gpu_needs_full_upload = true;
        match page {
            StudioPage::WireLab | StudioPage::ThemeContrast => {
                self.graph = MockGraph::wire_lab();
                self.reset_camera_for_current_page();
            }
            StudioPage::MultiDomain(domain) => {
                self.graph = MockGraph::for_domain(domain);
                self.reset_camera_for_current_page();
            }
            StudioPage::TextZoomCompare => {
                self.graph = MockGraph::shader_material_scene();
                self.reset_camera_for_current_page();
            }
            StudioPage::StressNodes(nodes) => {
                self.graph = MockGraph::stress_benchmark_nodes(nodes, self.stress_wire_density);
                self.reset_camera_for_current_page();
            }
        }
        if self.dim_unselected {
            self.graph.set_dim_unselected(true);
        }
    }

    /// 监听中央 `WorkbenchViewGrid` 的主动切页或关页，反向联动左栏导航与右栏面板。
    fn sync_from_active_view_grid_tab(&mut self) -> bool {
        let Some(grid_id) = self.id("scene-view-grid") else {
            return false;
        };
        let active_key = self
            .declarative
            .runtime()
            .scene()
            .with_widget_bounded(grid_id, eui::SemanticsLimits::default(), |w| {
                w.as_any()
                    .downcast_ref::<WorkbenchViewGrid>()
                    .and_then(|g| g.active_view_key().map(str::to_owned))
            })
            .ok()
            .flatten();

        let Some(next_key) = active_key else {
            return false;
        };
        if next_key == self.active_scene_key {
            return false;
        }
        if let Some(desc) = scene_by_key(&next_key) {
            self.active_scene_key = next_key;
            self.load_scene_graph(desc.page);
            self.sync_nav_highlight(desc.key, desc.collapse_group_key);
            self.select_secondary_tab(desc.recommended_inspector_tab);
            self.declarative.view_model_mut().insert(
                "studio.scene_badge".into(),
                UiValue::Text(desc.badge_text.into()),
            );
            self.sync_ui_readouts();
            self.declarative.apply_bindings();
            self.telemetry_dirty = true;
            return true;
        }
        false
    }

    /// 高亮左栏当前导航按钮并确保其所属 `CollapseItem` 处于展开态。
    /// 同步左侧导航按钮选中态（参考 EUI Studio：使用当前主题语义色板，兼容深浅主题）并确保所属分组展开。
    fn sync_nav_highlight(&mut self, active_key: &str, group_key: &str) {
        let palette = self.declarative.theme().palette;
        let active_bg = eui::ThemePalette::blend(palette.surface, palette.accent, 0.16);
        let hover_bg = eui::ThemePalette::blend(palette.surface, palette.text, 0.07);

        for desc in SCENES {
            if let Some(btn_id) = self.id(desc.nav_button_id) {
                let is_active = desc.key == active_key;
                let _ = self
                    .declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(btn_id, |w| {
                        if let Some(b) = w.as_any_mut().downcast_mut::<Button>() {
                            let s = b.style_mut();
                            if is_active {
                                s.normal.background = active_bg;
                                s.normal.text_color = palette.accent;
                                s.hover.background = active_bg;
                                s.hover.text_color = palette.accent;
                                s.focus.background = active_bg;
                                s.focus.text_color = palette.accent;
                                s.pressed.background = active_bg;
                                s.pressed.text_color = palette.accent;
                                s.font_weight = eui::FontWeight::SEMIBOLD;
                            } else {
                                s.normal.background = palette.surface;
                                s.normal.text_color = palette.text;
                                s.hover.background = hover_bg;
                                s.hover.text_color = palette.text;
                                s.focus.background = hover_bg;
                                s.focus.text_color = palette.text;
                                s.pressed.background = active_bg;
                                s.pressed.text_color = palette.accent;
                                s.font_weight = eui::FontWeight::REGULAR;
                            }
                        }
                    });
            }
        }
        if let Some(col_id) = self.id("nav-collapse") {
            let group_owned = group_key.to_owned();
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(col_id, |w| {
                    if let Some(c) = w.as_any_mut().downcast_mut::<Collapse>() {
                        let mut active: Vec<String> = c
                            .items()
                            .iter()
                            .filter(|item| item.is_expanded())
                            .map(|item| item.key().to_owned())
                            .collect();
                        if !active.iter().any(|k| k == &group_owned) {
                            active.push(group_owned);
                            let refs: Vec<&str> = active.iter().map(String::as_str).collect();
                            c.set_active_keys(refs);
                        }
                    }
                });
        }
    }

    /// 切换右侧 `SecondarySideBar` 的激活属性页签（`"appearance"` / `"interaction"` / `"perf"`）。
    pub fn select_secondary_tab(&mut self, tab_key: &str) {
        if let Some(host_id) = self.id("secondary-sidebar-host") {
            let key_owned = tab_key.to_owned();
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(host_id, |w| {
                    if let Some(host) = w.as_any_mut().downcast_mut::<SideBarHost>() {
                        let _ = host.set_active_key(&key_owned);
                    }
                });
        }
    }

    /// 切换主题模式（`浅色 / 深色 / 系统`），同步更新 `Workbench` 主题与画布深浅配色（连线零缓冲重建）。
    pub fn set_theme_choice(&mut self, choice: ThemeChoice) {
        self.theme_choice = choice;
        let resolved_mode = choice.resolved_mode(self.system_mode);
        let next_dark = resolved_mode == ThemeMode::Dark;
        if self.dark_theme != next_dark {
            self.dark_theme = next_dark;
            self.apply_canvas_theme_tokens();
        }
        self.apply_resolved_ui_theme();
        if let Some(desc) = scene_by_key(&self.active_scene_key).copied() {
            self.sync_nav_highlight(desc.key, desc.collapse_group_key);
        }
        self.sync_titlebar_selectors();
        self.sync_all_inspector_controls();
        self.telemetry_dirty = true;
    }

    /// 快捷深浅主题翻转。
    pub fn toggle_theme(&mut self) {
        let next = if self.dark_theme {
            ThemeChoice::Light
        } else {
            ThemeChoice::Dark
        };
        self.set_theme_choice(next);
    }

    /// 切换动效手感（`系统 / 利落 / 弹簧 / 减弱`），实时写入 `Theme::motion_preset` 并同步画布回弹曲线。
    pub fn set_motion_choice(&mut self, choice: MotionChoice) {
        if self.motion_choice == choice {
            return;
        }
        self.motion_choice = choice;
        self.apply_motion_preset_to_camera();
        self.apply_resolved_ui_theme();
        self.sync_titlebar_selectors();
        self.sync_all_inspector_controls();
        self.sync_ui_readouts();
        self.telemetry_dirty = true;
    }

    /// 将当前解析后的 `MotionPreset`（利落 / 弹簧 / 减弱）映射到画布相机的越界阻尼、回弹频率与微拉伸。
    fn apply_motion_preset_to_camera(&mut self) {
        let preset = self
            .motion_choice
            .resolved_preset(self.system_reduced_motion);
        match preset {
            eui::MotionPreset::Tool => {
                self.interaction_tokens.camera.bounce_spring_omega = 20.0;
                self.interaction_tokens.camera.rubber_band_coeff = 0.48;
                self.interaction_tokens.camera.max_overscroll_px = 110.0;
                self.interaction_tokens.camera.micro_stretch_enabled = true;
                self.interaction_tokens.camera.micro_stretch_max = 0.20;
                self.interaction_tokens.camera.reduced_motion = false;
            }
            eui::MotionPreset::Expressive => {
                self.interaction_tokens.camera.bounce_spring_omega = 16.0;
                self.interaction_tokens.camera.rubber_band_coeff = 0.68;
                self.interaction_tokens.camera.max_overscroll_px = 180.0;
                self.interaction_tokens.camera.micro_stretch_enabled = true;
                self.interaction_tokens.camera.micro_stretch_max = 0.34;
                self.interaction_tokens.camera.reduced_motion = false;
            }
            eui::MotionPreset::Reduced => {
                self.interaction_tokens.camera.bounce_spring_omega = 20.0;
                self.interaction_tokens.camera.rubber_band_coeff = 0.25;
                self.interaction_tokens.camera.max_overscroll_px = 36.0;
                self.interaction_tokens.camera.micro_stretch_enabled = false;
                self.interaction_tokens.camera.micro_stretch_max = 0.0;
                self.interaction_tokens.camera.reduced_motion = true;
            }
        }
        self.sync_subsystems_from_tokens();
    }

    fn apply_resolved_ui_theme(&mut self) {
        let mode = self.theme_choice.resolved_mode(self.system_mode);
        let motion = self
            .motion_choice
            .resolved_preset(self.system_reduced_motion);
        let theme = resolve_theme(mode, motion);
        // 必须通过 DeclarativeUi::set_theme 下发主题，同步刷新所有 token(color.*) 样式表与左右侧栏。
        let _ = self.declarative.set_theme(theme);
    }

    /// 仅更新深浅主题相关的颜色令牌，保留用户已调好的几何滑杆参数，保证切主题零连线缓冲重建。
    fn apply_canvas_theme_tokens(&mut self) {
        let prev_wire = self.wire_style;
        let mut next_wire = if self.dark_theme {
            WireStyleTokens::dark()
        } else {
            WireStyleTokens::light()
        };
        next_wire.width_scale = prev_wire.width_scale;
        next_wire.base_half_width_px = prev_wire.base_half_width_px;
        next_wire.exec_width_multiplier = prev_wire.exec_width_multiplier;
        next_wire.feather_sigma_px = prev_wire.feather_sigma_px;
        next_wire.orb_enabled = prev_wire.orb_enabled;
        next_wire.orb_radius_px = prev_wire.orb_radius_px;
        next_wire.orb_tail_length = prev_wire.orb_tail_length;
        next_wire.orb_speed_scale = prev_wire.orb_speed_scale;
        next_wire.orb_glow_intensity = prev_wire.orb_glow_intensity;
        next_wire.curve_tension = prev_wire.curve_tension;
        next_wire.show_obb_wireframe = prev_wire.show_obb_wireframe;
        next_wire.use_dual_stage_depth_dedup = prev_wire.use_dual_stage_depth_dedup;
        self.wire_style = next_wire;

        // 切主题仅替换色彩令牌，完整保留用户调节好的网格与节点几何参数。
        let prev_grid = self.grid_style;
        let mut next_grid = match (self.dark_theme, self.classic_grid_active) {
            (true, false) => GridStyleTokens::dark(),
            (false, false) => GridStyleTokens::light(),
            (true, true) => GridStyleTokens::dark_classic(),
            (false, true) => GridStyleTokens::light_classic(),
        };
        next_grid.pattern = prev_grid.pattern;
        next_grid.base_spacing = prev_grid.base_spacing;
        next_grid.major_subdivisions = prev_grid.major_subdivisions;
        next_grid.lod_crossfade_span = prev_grid.lod_crossfade_span;
        next_grid.show_origin_axes = prev_grid.show_origin_axes;
        self.grid_style = next_grid;

        let prev_node = self.node_style;
        let mut next_node = if self.dark_theme {
            NodeStyleTokens::dark()
        } else {
            NodeStyleTokens::light()
        };
        next_node.corner_radius_px = prev_node.corner_radius_px;
        next_node.squircle_curvature = prev_node.squircle_curvature;
        next_node.shadow_depth = prev_node.shadow_depth;
        next_node.border_width_px = prev_node.border_width_px;
        next_node.inner_highlight = prev_node.inner_highlight;
        next_node.header_style = prev_node.header_style;
        self.node_style = next_node;
        self.sync_subsystems_from_tokens();
    }

    fn sync_titlebar_selectors(&mut self) {
        let theme_idx = self.theme_choice.index();
        if let Some(id) = self.id("theme-selector") {
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    if let Some(seg) = w.as_any_mut().downcast_mut::<SegmentedControl>()
                        && let Some(item) = seg.segments().get(theme_idx)
                    {
                        seg.set_selected(item.id);
                    }
                });
        }
        let motion_idx = self.motion_choice.index();
        if let Some(id) = self.id("motion-selector") {
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    if let Some(seg) = w.as_any_mut().downcast_mut::<SegmentedControl>()
                        && let Some(item) = seg.segments().get(motion_idx)
                    {
                        seg.set_selected(item.id);
                    }
                });
        }
    }

    pub fn reset_camera_for_current_page(&mut self) {
        match self.page {
            StudioPage::StressNodes(_) => {
                self.camera.zoom = 0.65;
                self.camera.raw_pan = Vec2::new(40.0, 40.0);
                self.camera.render_pan = Vec2::new(40.0, 40.0);
            }
            StudioPage::MultiDomain(_) | StudioPage::TextZoomCompare => {
                // 适配 950px 中央视口宽度，使 4 节点横向链路完整落在视口内并留舒适边距。
                self.camera.zoom = 0.84;
                self.camera.raw_pan = Vec2::new(28.0, 110.0);
                self.camera.render_pan = Vec2::new(28.0, 110.0);
            }
            StudioPage::WireLab | StudioPage::ThemeContrast => {
                self.camera.zoom = 0.96;
                self.camera.raw_pan = Vec2::new(48.0, 96.0);
                self.camera.render_pan = Vec2::new(48.0, 96.0);
            }
        }
        self.camera.pan_velocity = Vec2::ZERO;
        self.camera.gesture_active = false;
        self.camera.os_momentum_active = false;
        self.camera.stretch = graph_canvas::CanvasStretchTransform::IDENTITY;
        self.wire_cache.notify_zoom_changed(self.camera.zoom);
        self.telemetry_dirty = true;
    }

    pub fn toggle_muted_vs_classic_grid(&mut self) {
        self.classic_grid_active = !self.classic_grid_active;
        let prev_pattern = self.grid_style.pattern;
        let prev_axes = self.grid_style.show_origin_axes;
        self.grid_style = match (self.dark_theme, self.classic_grid_active) {
            (true, false) => GridStyleTokens::dark(),
            (false, false) => GridStyleTokens::light(),
            (true, true) => GridStyleTokens::dark_classic(),
            (false, true) => GridStyleTokens::light_classic(),
        };
        self.grid_style.pattern = prev_pattern;
        self.grid_style.show_origin_axes = prev_axes;
        self.set_button_label_by_xml(
            "btn-grid-muted-classic",
            if self.classic_grid_active {
                "切回弱化网格"
            } else {
                "对比原版高对比"
            },
        );
        self.sync_all_inspector_controls();
        self.telemetry_dirty = true;
    }

    pub fn cycle_grid_pattern(&mut self) {
        self.grid_style.pattern = match self.grid_style.pattern {
            GridPattern::Dots => GridPattern::Cross,
            GridPattern::Cross => GridPattern::Lines,
            GridPattern::Lines => GridPattern::Dots,
        };
        let label = format!("样式: {:?}", self.grid_style.pattern);
        self.set_button_label_by_xml("btn-grid-pattern", &label);
        self.sync_ui_readouts();
        self.telemetry_dirty = true;
    }

    pub fn cycle_header_style(&mut self) {
        self.node_style.header_style = match self.node_style.header_style {
            NodeHeaderStyle::ColorBar => NodeHeaderStyle::Flat,
            NodeHeaderStyle::Flat => NodeHeaderStyle::Divider,
            NodeHeaderStyle::Divider => NodeHeaderStyle::ColorBar,
        };
        let label = match self.node_style.header_style {
            NodeHeaderStyle::ColorBar => "标题栏: 色条 (ColorBar)",
            NodeHeaderStyle::Flat => "标题栏: 平面 (Flat)",
            NodeHeaderStyle::Divider => "标题栏: 分割线 (Divider)",
        };
        self.set_button_label_by_xml("btn-node-header-style", label);
        self.sync_subsystems_from_tokens();
        self.telemetry_dirty = true;
    }

    pub fn cycle_quality(&mut self) {
        let (mut next, tag) = if self.wire_quality.flatness_tol_px <= 0.8 {
            (WireQualityConfig::balanced(), "质量档: Balanced")
        } else if self.wire_quality.flatness_tol_px <= 1.5 {
            (WireQualityConfig::performance(), "质量档: Perf")
        } else {
            (WireQualityConfig::high(), "质量档: High")
        };
        next.viewport_culling = self.perf_toggles.viewport_culling;
        next.orb_layer_split = self.perf_toggles.orb_layer_split;
        next.adaptive_subdivision = self.perf_toggles.adaptive_subdivision;
        next.incremental_dirty_upload = self.perf_toggles.incremental_dirty_upload;
        self.wire_quality = next;
        self.set_button_label_by_xml("btn-cycle-quality", tag);
        self.sync_all_inspector_controls();
        self.telemetry_dirty = true;
    }

    pub fn cycle_text_track(&mut self) {
        self.perf_toggles.text_track_mode = match self.perf_toggles.text_track_mode {
            ZoomTextTrackMode::MsdfPrimary => ZoomTextTrackMode::Alpha8Legacy,
            ZoomTextTrackMode::Alpha8Legacy => ZoomTextTrackMode::DynamicMsdfStaticAlpha8,
            ZoomTextTrackMode::DynamicMsdfStaticAlpha8 => ZoomTextTrackMode::MsdfPrimary,
        };
        self.text_config.track_mode = self.perf_toggles.text_track_mode;
        let label = match self.perf_toggles.text_track_mode {
            ZoomTextTrackMode::MsdfPrimary => "7. 文字轨: MSDF",
            ZoomTextTrackMode::Alpha8Legacy => "7. 文字轨: ALPHA8",
            ZoomTextTrackMode::DynamicMsdfStaticAlpha8 => "7. 文字轨: Dual 150ms",
        };
        self.set_button_label_by_xml("btn-perf-text-track", label);
        self.sync_ui_readouts();
        self.telemetry_dirty = true;
    }

    pub fn toggle_tablet_mode(&mut self) {
        self.tablet_mode = !self.tablet_mode;
        if !self.tablet_mode {
            self.touch_kit.cancel();
        }
        self.set_button_label_by_xml(
            "btn-test-tablet",
            if self.tablet_mode {
                "平板防遮挡: ON"
            } else {
                "平板防遮挡: OFF"
            },
        );
        self.set_checkbox_by_xml("chk-tablet-mode", self.tablet_mode);
        self.interaction_rev = self.interaction_rev.wrapping_add(1);
        self.telemetry_dirty = true;
    }

    pub fn toggle_bottom_panel(&mut self) {
        self.panel_visible = !self.panel_visible;
        if let Some(wb_id) = self.id("graph-workbench") {
            let vis = self.panel_visible;
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(wb_id, |w| {
                    if let Some(wb) = w.as_any_mut().downcast_mut::<Workbench>() {
                        wb.set_region_visible(WorkbenchRegion::Panel, vis);
                    }
                });
        }
        self.telemetry_dirty = true;
    }

    pub fn trigger_bounce_demo(&mut self) {
        self.trigger_bounce_dir(Vec2::new(680.0, -320.0), "斜向越界回弹");
    }

    pub fn trigger_bounce_dir(&mut self, impulse_px: Vec2, note: &str) {
        let vp = self.viewport_bounds.size();
        let bounds = self
            .camera
            .compute_pan_bounds(vp, self.graph.content_bounds());
        self.camera.begin_pan_drag();
        self.camera
            .apply_pan_drag(impulse_px, 1.0 / 60.0, vp, bounds);
        self.camera.end_pan_drag();
        self.last_drag_test_note = note.to_owned();
        self.sync_ui_readouts();
        self.telemetry_dirty = true;
    }

    pub fn set_left_drag_marquee_mode(&mut self, enabled: bool) {
        self.left_drag_marquee_mode = enabled;
        self.set_checkbox_by_xml("chk-test-left-marquee", enabled);
        self.set_button_label_by_xml(
            "btn-left-drag-mode",
            if enabled {
                "左键: 直接框选"
            } else {
                "左键: 平移画布"
            },
        );
        self.last_drag_test_note = if enabled {
            "左键空白直接框选（右键/中键平移）".into()
        } else {
            "左键空白平移（Shift+左键框选）".into()
        };
        self.sync_ui_readouts();
        self.telemetry_dirty = true;
    }

    pub fn set_marquee_match_mode(&mut self, mode: MarqueeMatchMode) {
        self.marquee_match_mode = mode;
        self.set_button_label_by_xml(
            "btn-marquee-mode",
            match mode {
                MarqueeMatchMode::Directional => "框选: 方向 (左含/右交)",
                MarqueeMatchMode::Contain => "框选: 包含 (Contain)",
                MarqueeMatchMode::Intersect => "框选: 相交 (Intersect)",
            },
        );
        self.sync_ui_readouts();
        self.telemetry_dirty = true;
    }

    pub fn toggle_marquee_contain_mode(&mut self) {
        self.set_marquee_match_mode(self.marquee_match_mode.next());
    }

    fn sync_selection_state_from_graph(&mut self) {
        let nodes: Vec<NodeKey> = self
            .graph
            .nodes
            .iter()
            .filter(|n| n.selected)
            .map(|n| n.key)
            .collect();
        let wires: Vec<WireKey> = self
            .graph
            .wires
            .iter()
            .filter(|w| w.selected)
            .map(|w| w.key)
            .collect();
        self.selection_state
            .apply_set(nodes, wires, self.selection_state.primary);
    }

    fn commit_selection_state(&mut self) {
        self.graph.on_command(GraphCommand::Select {
            nodes: self.selection_state.nodes.clone(),
            wires: self.selection_state.wires.clone(),
        });
        if self.dim_unselected {
            let has_any = !self.selection_state.is_empty();
            self.graph.set_dim_unselected(has_any);
        }
    }

    pub fn export_current_preset(&mut self) -> Result<String, String> {
        let preset = snapshot_preset(
            if self.dark_theme {
                "Graph Studio 暗色预设"
            } else {
                "Graph Studio 亮色预设"
            },
            self.dark_theme,
            self.node_style,
            self.wire_style,
            self.wire_quality,
            self.grid_style,
            self.interaction_tokens,
            self.perf_toggles,
        );
        match export_preset_json(&preset) {
            Ok(summary) => {
                self.last_exported_json = Some(summary.json.clone());
                self.declarative
                    .view_model_mut()
                    .insert("preset.status".into(), UiValue::Text(summary.message));
                let preview = if summary.json.len() > 1100 {
                    // 按合法 UTF-8 字符边界截断，避免落在多字节中文字符内部触发 panic。
                    let mut end = 1100.min(summary.json.len());
                    while end > 0 && !summary.json.is_char_boundary(end) {
                        end -= 1;
                    }
                    format!(
                        "{}...\n（总计 {} 字节）",
                        &summary.json[..end],
                        summary.bytes
                    )
                } else {
                    summary.json.clone()
                };
                self.declarative
                    .view_model_mut()
                    .insert("preset.json".into(), UiValue::Text(preview));
                self.declarative.apply_bindings();
                Ok(summary.json)
            }
            Err(err) => {
                self.declarative
                    .view_model_mut()
                    .insert("preset.status".into(), UiValue::Text(err.clone()));
                self.declarative.apply_bindings();
                Err(err)
            }
        }
    }

    pub fn apply_preset(&mut self, preset: StudioPreset) {
        self.dark_theme = preset.dark_theme;
        self.theme_choice = if preset.dark_theme {
            ThemeChoice::Dark
        } else {
            ThemeChoice::Light
        };
        self.node_style = preset.node_style;
        self.wire_style = preset.wire_style;
        self.wire_quality = preset.wire_quality;
        self.grid_style = preset.grid_style;
        self.interaction_tokens = preset.interaction;
        self.perf_toggles = preset.perf;
        self.classic_grid_active = self.grid_style.minor_opacity > 0.30;
        self.sync_subsystems_from_tokens();
        self.apply_resolved_ui_theme();
        self.sync_titlebar_selectors();
        self.sync_all_inspector_controls();
        self.declarative.view_model_mut().insert(
            "preset.status".into(),
            UiValue::Text(format!("已应用预设：{}", preset.name)),
        );
        self.declarative.apply_bindings();
        self.telemetry_dirty = true;
    }

    pub fn import_saved_preset(&mut self) -> Result<(), String> {
        let fallback = self.last_exported_json.as_deref();
        match import_preset_json(fallback) {
            Ok((preset, msg)) => {
                self.apply_preset(preset);
                self.declarative
                    .view_model_mut()
                    .insert("preset.status".into(), UiValue::Text(msg));
                self.declarative.apply_bindings();
                Ok(())
            }
            Err(err) => {
                self.declarative
                    .view_model_mut()
                    .insert("preset.status".into(), UiValue::Text(err.clone()));
                self.declarative.apply_bindings();
                Err(err)
            }
        }
    }

    pub fn wire_style(&self) -> &WireStyleTokens {
        &self.wire_style
    }

    pub fn wire_quality(&self) -> &WireQualityConfig {
        &self.wire_quality
    }

    pub fn grid_style(&self) -> &GridStyleTokens {
        &self.grid_style
    }

    pub fn perf_toggles(&self) -> &PerfToggleConfig {
        &self.perf_toggles
    }

    pub fn viewport_bounds(&self) -> Rect {
        self.viewport_bounds
    }

    pub fn theme_choice(&self) -> ThemeChoice {
        self.theme_choice
    }

    pub fn motion_choice(&self) -> MotionChoice {
        self.motion_choice
    }

    pub fn active_scene_key(&self) -> &str {
        &self.active_scene_key
    }

    fn set_button_label_by_xml(&mut self, xml_id: &str, text: &str) {
        if let Some(id) = self.id(xml_id) {
            let owned = text.to_owned();
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    if let Some(btn) = w.as_any_mut().downcast_mut::<Button>() {
                        btn.set_label(owned);
                    }
                });
        }
    }

    fn set_checkbox_by_xml(&mut self, xml_id: &str, checked: bool) {
        if let Some(id) = self.id(xml_id) {
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    if let Some(c) = w.as_any_mut().downcast_mut::<Checkbox>() {
                        c.set_checked(checked);
                    }
                });
        }
    }

    fn set_slider_by_xml(&mut self, xml_id: &str, val: f32) {
        if let Some(id) = self.id(xml_id) {
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    if let Some(s) = w.as_any_mut().downcast_mut::<Slider>() {
                        s.set_value(val);
                    }
                });
        }
    }

    fn set_color_picker_by_xml(&mut self, xml_id: &str, rgb: [f32; 3]) {
        if let Some(id) = self.id(xml_id) {
            let c = Color32::from_rgb(
                (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8,
            );
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    if let Some(cp) = w.as_any_mut().downcast_mut::<eui::ColorPicker>() {
                        cp.set_color(c);
                    }
                });
        }
    }

    /// 同步右侧所有滑杆与复选框状态（切主题/导入预设/切原版网格后调用）。
    fn sync_all_inspector_controls(&mut self) {
        let ns = self.node_style;
        let ws = self.wire_style;
        let wq = self.wire_quality;
        let gs = self.grid_style;
        let it = self.interaction_tokens;
        let pf = self.perf_toggles;

        self.set_slider_by_xml("sld-node-radius", ns.corner_radius_px);
        self.set_slider_by_xml("sld-node-squircle", ns.squircle_curvature);
        self.set_slider_by_xml("sld-node-shadow", ns.shadow_depth);
        self.set_slider_by_xml("sld-node-border", ns.border_width_px);
        self.set_slider_by_xml("sld-node-highlight", ns.inner_highlight);

        self.set_slider_by_xml("sld-wire-base-w", ws.base_half_width_px);
        self.set_slider_by_xml("sld-wire-scale", ws.width_scale);
        self.set_slider_by_xml("sld-wire-exec-mult", ws.exec_width_multiplier);
        self.set_slider_by_xml("sld-wire-tension", ws.curve_tension);
        self.set_slider_by_xml("sld-wire-feather", ws.feather_sigma_px);
        self.set_slider_by_xml("sld-wire-flatness", wq.flatness_tol_px);
        self.set_slider_by_xml("sld-wire-max-depth", f32::from(wq.max_depth));
        self.set_checkbox_by_xml("chk-wire-obb", ws.show_obb_wireframe);
        self.set_checkbox_by_xml("chk-wire-dual-depth", ws.use_dual_stage_depth_dedup);

        self.set_checkbox_by_xml("chk-orb-enabled", ws.orb_enabled);
        self.set_slider_by_xml("sld-orb-radius", ws.orb_radius_px);
        self.set_slider_by_xml("sld-orb-tail", ws.orb_tail_length);
        self.set_slider_by_xml("sld-orb-speed", ws.orb_speed_scale);
        self.set_slider_by_xml("sld-orb-glow", ws.orb_glow_intensity);
        self.set_checkbox_by_xml("chk-orb-split-app", pf.orb_layer_split);

        let pattern_label = format!("样式: {:?}", gs.pattern);
        self.set_button_label_by_xml("btn-grid-pattern", &pattern_label);
        self.set_slider_by_xml("sld-grid-minor", gs.minor_opacity);
        self.set_slider_by_xml("sld-grid-major", gs.major_opacity);
        self.set_checkbox_by_xml("chk-grid-axes", gs.show_origin_axes);
        self.set_slider_by_xml("sld-grid-axis-alpha", gs.axis_opacity);
        self.set_slider_by_xml("sld-grid-vignette", gs.vignette_strength);
        self.set_slider_by_xml("sld-grid-spacing", gs.base_spacing);
        self.set_slider_by_xml("sld-grid-subdiv", gs.major_subdivisions);
        self.set_slider_by_xml("sld-grid-lod-span", gs.lod_crossfade_span);

        self.set_slider_by_xml("sld-cam-padding", it.camera.content_padding_world);
        self.set_slider_by_xml("sld-cam-stiffness", it.camera.rubber_band_coeff);
        self.set_slider_by_xml("sld-cam-overscroll", it.camera.max_overscroll_px);
        self.set_slider_by_xml("sld-cam-omega", it.camera.bounce_spring_omega);
        self.set_checkbox_by_xml("chk-cam-stretch", it.camera.micro_stretch_enabled);
        self.set_slider_by_xml("sld-cam-stretch-max", it.camera.micro_stretch_max);
        self.set_checkbox_by_xml("chk-cam-stretch-tint", it.camera.elastic_tint_enabled);
        self.set_slider_by_xml("sld-cam-stretch-tint-weight", it.camera.elastic_tint_weight);
        self.set_slider_by_xml("sld-cam-stretch-tint-slope", it.camera.elastic_tint_slope);
        self.set_color_picker_by_xml(
            "cp-cam-stretch-tint-outer",
            it.camera.elastic_tint_outer_color,
        );
        self.set_color_picker_by_xml(
            "cp-cam-stretch-tint-inner",
            it.camera.elastic_tint_inner_color,
        );
        self.set_checkbox_by_xml("chk-trackpad-momentum", it.trackpad_momentum_enabled);
        self.set_checkbox_by_xml("chk-edge-auto-pan", it.edge_auto_pan_enabled);
        self.set_checkbox_by_xml("chk-marquee-select", it.marquee_select_enabled);
        self.set_checkbox_by_xml("chk-delete-effect", it.dissolve.enabled);
        self.set_checkbox_by_xml("chk-tablet-mode", self.tablet_mode);
        self.set_checkbox_by_xml("chk-tablet-tap", it.touch.tap_to_connect_enabled);
        self.set_checkbox_by_xml("chk-tablet-picker", it.touch.node_body_port_picker_enabled);
        self.set_slider_by_xml("sld-tablet-reticle", it.touch.reticle_offset_px);
        self.set_slider_by_xml("sld-tablet-snap", it.touch.magnetic_snap_radius_px);

        self.set_checkbox_by_xml("chk-field-attract", it.pin_field.attraction_enabled);
        self.set_slider_by_xml("sld-field-data-r", it.pin_field.data_attract_radius_world);
        self.set_slider_by_xml("sld-field-exec-r", it.pin_field.exec_attract_radius_world);
        self.set_slider_by_xml("sld-field-pull", it.pin_field.data_magnetic_pull);
        self.set_slider_by_xml("sld-field-color-mix", it.pin_field.target_color_mix);
        self.set_checkbox_by_xml("chk-field-repel", it.pin_field.repulsion_enabled);
        self.set_slider_by_xml("sld-field-repel-r", it.pin_field.repulsion_range_world);
        self.set_slider_by_xml("sld-field-brush-limit", it.pin_field.brush_limit_world);
        self.set_slider_by_xml("sld-field-pressure", it.pin_field.pressure);

        self.set_checkbox_by_xml("chk-perf-culling", pf.viewport_culling);
        self.set_checkbox_by_xml("chk-perf-early-z", pf.early_z_enabled);
        self.set_checkbox_by_xml("chk-perf-orb-split", pf.orb_layer_split);
        self.set_checkbox_by_xml("chk-perf-adaptive", pf.adaptive_subdivision);
        self.set_checkbox_by_xml("chk-perf-incremental", pf.incremental_dirty_upload);
        self.set_checkbox_by_xml("chk-perf-text-fade", pf.text_lod_fade_enabled);
        self.set_slider_by_xml("sld-perf-lod-zoom", pf.lod_widget_min_zoom);

        self.sync_ui_readouts();
    }

    /// 刷新右侧属性面板所有只读摘要文本并应用声明式绑定。
    fn sync_ui_readouts(&mut self) {
        let vm = self.declarative.view_model_mut();
        vm.insert(
            "readout.wire".into(),
            UiValue::Text(format!(
                "W:{:.2}x({:.1}px) σ:{:.2} T:{:.2} Tol:{:.2}px D:{}",
                self.wire_style.width_scale,
                self.wire_style.base_half_width_px,
                self.wire_style.feather_sigma_px,
                self.wire_style.curve_tension,
                self.wire_quality.flatness_tol_px,
                self.wire_quality.max_depth
            )),
        );
        vm.insert(
            "readout.orb".into(),
            UiValue::Text(format!(
                "Orb:{} R:{:.1}px Tail:{:.2} Spd:{:.2}x Glow:{:.2}x",
                if self.wire_style.orb_enabled {
                    "ON"
                } else {
                    "OFF"
                },
                self.wire_style.orb_radius_px,
                self.wire_style.orb_tail_length,
                self.wire_style.orb_speed_scale,
                self.wire_style.orb_glow_intensity
            )),
        );
        vm.insert(
            "readout.grid".into(),
            UiValue::Text(format!(
                "{:?}({}) · 次:{:.2} 主:{:.2} 轴:{:.2} 暗角:{:.2}",
                self.grid_style.pattern,
                if self.classic_grid_active {
                    "原版"
                } else {
                    "弱化"
                },
                self.grid_style.minor_opacity,
                self.grid_style.major_opacity,
                if self.grid_style.show_origin_axes {
                    self.grid_style.axis_opacity
                } else {
                    0.0
                },
                self.grid_style.vignette_strength
            )),
        );
        vm.insert(
            "readout.interaction".into(),
            UiValue::Text(format!(
                "留白:{:.0} ω:{:.1} · 磁吸:{}(R:{:.0}/{:.0}) 排斥:{}(R:{:.0})",
                self.interaction_tokens.camera.content_padding_world,
                self.interaction_tokens.camera.bounce_spring_omega,
                if self.interaction_tokens.pin_field.attraction_enabled {
                    "ON"
                } else {
                    "OFF"
                },
                self.interaction_tokens.pin_field.data_attract_radius_world,
                self.interaction_tokens.pin_field.exec_attract_radius_world,
                if self.interaction_tokens.pin_field.repulsion_enabled {
                    "ON"
                } else {
                    "OFF"
                },
                self.interaction_tokens.pin_field.repulsion_range_world
            )),
        );
        vm.insert(
            "readout.scene_stats".into(),
            UiValue::Text(format!(
                "当前场景：{} 节点 · {} 连线（密度 {:.1}x）",
                self.graph.nodes.len(),
                self.graph.wires.len(),
                self.stress_wire_density
            )),
        );
        vm.insert(
            "readout.perf".into(),
            UiValue::Text(format!(
                "剔除:{} EZ:{} 分层:{} 自适应:{} 增量:{} 淡出:{} LOD:{:.2}x",
                u8::from(self.perf_toggles.viewport_culling),
                u8::from(self.perf_toggles.early_z_enabled),
                u8::from(self.perf_toggles.orb_layer_split),
                u8::from(self.perf_toggles.adaptive_subdivision),
                u8::from(self.perf_toggles.incremental_dirty_upload),
                u8::from(self.perf_toggles.text_lod_fade_enabled),
                self.perf_toggles.lod_widget_min_zoom
            )),
        );
        let sel_nodes = self.graph.nodes.iter().filter(|n| n.selected).count();
        let sel_wires = self.graph.wires.iter().filter(|w| w.selected).count();
        let total_reroutes: usize = self.graph.wires.iter().map(|w| w.reroutes.len()).sum();
        vm.insert(
            "test.drag_status".into(),
            UiValue::Text(format!(
                "左键:{} · ω:{:.1} c:{:.2} · {}",
                if self.left_drag_marquee_mode {
                    "框选"
                } else {
                    "平移"
                },
                self.interaction_tokens.camera.bounce_spring_omega,
                self.interaction_tokens.camera.rubber_band_coeff,
                self.last_drag_test_note,
            )),
        );
        vm.insert(
            "test.pin_field_status".into(),
            UiValue::Text(format!(
                "磁吸:{}(吸力{:.2}) 排斥:{}(压{:.2}) · Reroute:{}个",
                if self.interaction_tokens.pin_field.attraction_enabled {
                    "ON"
                } else {
                    "OFF"
                },
                self.interaction_tokens.pin_field.data_magnetic_pull,
                if self.interaction_tokens.pin_field.repulsion_enabled {
                    "ON"
                } else {
                    "OFF"
                },
                self.interaction_tokens.pin_field.pressure,
                total_reroutes,
            )),
        );
        vm.insert(
            "test.selection_stats".into(),
            UiValue::Text(format!(
                "已选: {} 节点 / {} 连线 · 框选:{}({})",
                sel_nodes,
                sel_wires,
                match self.marquee_match_mode {
                    MarqueeMatchMode::Directional => "方向",
                    MarqueeMatchMode::Contain => "包含",
                    MarqueeMatchMode::Intersect => "相交",
                },
                if self.marquee_include_wires {
                    "含线"
                } else {
                    "仅节点"
                },
            )),
        );
        self.declarative.apply_bindings();
    }

    fn clear_compatibility_highlights(&mut self) {
        if self.interaction.active_source_pin.is_some()
            || !self.interaction.compatible_pins.is_empty()
            || !self.interaction.incompatible_pins.is_empty()
        {
            self.interaction.active_source_pin = None;
            self.interaction.compatible_pins.clear();
            self.interaction.incompatible_pins.clear();
            self.interaction_rev = self.interaction_rev.wrapping_add(1);
        }
    }

    fn populate_compatibility_highlights(&mut self, source: PinKey) {
        self.interaction.active_source_pin = Some(source);
        self.interaction.compatible_pins.clear();
        self.interaction.incompatible_pins.clear();
        for node in &self.graph.nodes {
            for pin in node.inputs.iter().chain(node.outputs.iter()) {
                if pin.key == source {
                    continue;
                }
                if self.graph.can_connect(source, pin.key).is_allowed() {
                    self.interaction.compatible_pins.insert(pin.key);
                } else {
                    self.interaction.incompatible_pins.insert(pin.key);
                }
            }
        }
        self.interaction_rev = self.interaction_rev.wrapping_add(1);
    }

    fn hit_test_pin_local(&self, local_screen: Vec2, radius_px: f32) -> Option<(PinKey, Color32)> {
        let r_sq = radius_px * radius_px;
        let world_pt = self.camera.screen_to_world(local_screen);
        let pad_world = (radius_px + 20.0) / self.camera.zoom.max(0.05);
        let mut best: Option<(PinKey, Color32, f32)> = None;
        for node in &self.graph.nodes {
            let nr = node.world_rect();
            if world_pt.x < nr.min.x - pad_world
                || world_pt.x > nr.max.x + pad_world
                || world_pt.y < nr.min.y - pad_world
                || world_pt.y > nr.max.y + pad_world
            {
                continue;
            }
            for pin in node.inputs.iter().chain(node.outputs.iter()) {
                let Some(&world_pos) = self.node_layout.world_pin_positions().get(&pin.key) else {
                    continue;
                };
                let scr = self.camera.world_to_screen(world_pos);
                let d_sq = (scr - local_screen).length_squared();
                if d_sq <= r_sq && best.is_none_or(|(_, _, prev)| d_sq < prev) {
                    best = Some((pin.key, pin.color, d_sq));
                }
            }
        }
        best.map(|(k, c, _)| (k, c))
    }

    fn hit_test_reroute_local(
        &self,
        local_screen: Vec2,
        radius_px: f32,
    ) -> Option<(WireKey, RerouteKey, Vec2)> {
        let r_sq = radius_px * radius_px;
        let mut best: Option<(WireKey, RerouteKey, Vec2, f32)> = None;
        for wire in &self.graph.wires {
            for rr in &wire.reroutes {
                let scr = self.camera.world_to_screen(rr.position);
                let d_sq = (scr - local_screen).length_squared();
                if d_sq <= r_sq && best.is_none_or(|(_, _, _, prev)| d_sq < prev) {
                    best = Some((wire.key, rr.key, rr.position, d_sq));
                }
            }
        }
        best.map(|(w, r, p, _)| (w, r, p))
    }

    fn hit_test_node_local(&self, local_screen: Vec2) -> Option<NodeKey> {
        let world_pt = self.camera.screen_to_world(local_screen);
        self.graph
            .nodes
            .iter()
            .rev()
            .find(|n| {
                let r = n.world_rect();
                world_pt.x >= r.min.x
                    && world_pt.x <= r.max.x
                    && world_pt.y >= r.min.y
                    && world_pt.y <= r.max.y
            })
            .map(|n| n.key)
    }

    /// 评估当前拉线端点所受的兼容相吸与不兼容排斥距离场反馈。
    fn evaluate_pin_field(
        &self,
        source_pin: PinKey,
        source_color: Color32,
        local_screen: Vec2,
    ) -> PinFieldOutcome {
        let raw_world = self.camera.screen_to_world(local_screen);
        let cfg = self.interaction_tokens.pin_field;
        let search_r = cfg
            .exec_attract_radius_world
            .max(cfg.data_attract_radius_world)
            .max(cfg.repulsion_range_world)
            .max(cfg.brush_size_world)
            + 24.0;
        let mut candidates = Vec::new();
        for node in &self.graph.nodes {
            let nr = node.world_rect();
            if raw_world.x < nr.min.x - search_r
                || raw_world.x > nr.max.x + search_r
                || raw_world.y < nr.min.y - search_r
                || raw_world.y > nr.max.y + search_r
            {
                continue;
            }
            for pin in node.inputs.iter().chain(node.outputs.iter()) {
                if pin.key == source_pin {
                    continue;
                }
                let Some(&wp) = self.node_layout.world_pin_positions().get(&pin.key) else {
                    continue;
                };
                if (wp - raw_world).length() <= search_r {
                    candidates.push(PinFieldCandidate {
                        pin: pin.key,
                        world_pos: wp,
                        is_exec: pin.type_tag == "exec",
                        color: pin.color,
                        decision: self.graph.can_connect(source_pin, pin.key),
                    });
                }
            }
        }
        PinFieldFeedback::new(cfg).evaluate(raw_world, source_color, &candidates)
    }

    fn update_hover_state(&mut self, local_screen: Vec2) {
        let pin_hit = self.hit_test_pin_local(local_screen, 14.0).map(|(k, _)| k);
        let reroute_hit = if pin_hit.is_none() {
            self.hit_test_reroute_local(local_screen, 14.0)
                .map(|(_, rr, _)| rr)
        } else {
            None
        };
        let node_hit = if pin_hit.is_none() && reroute_hit.is_none() {
            self.hit_test_node_local(local_screen)
        } else {
            None
        };
        if self.interaction.hovered_pin != pin_hit
            || self.interaction.hovered_reroute != reroute_hit
            || self.interaction.hovered_node != node_hit
        {
            self.interaction.hovered_pin = pin_hit;
            self.interaction.hovered_reroute = reroute_hit;
            self.interaction.hovered_node = node_hit;
            self.interaction_rev = self.interaction_rev.wrapping_add(1);
        }

        let world_pt = self.camera.screen_to_world(local_screen);
        let wire_hit = if pin_hit.is_none() && reroute_hit.is_none() && node_hit.is_none() {
            self.wire_cache
                .hit_test(world_pt, 10.0 / self.camera.zoom.max(0.1))
                .map(|h| h.wire)
        } else {
            None
        };
        if self.graph.set_wire_hovered(self.hovered_wire, wire_hit) {
            self.hovered_wire = wire_hit;
            self.interaction_rev = self.interaction_rev.wrapping_add(1);
        }
    }

    fn default_node_templates() -> Vec<NodeCreateTemplate> {
        vec![
            NodeCreateTemplate {
                title: "Math Combine".into(),
                category: "Math".into(),
                color: Color32::from_rgb(56, 146, 224),
            },
            NodeCreateTemplate {
                title: "Shader Mix".into(),
                category: "Shader".into(),
                color: Color32::from_rgb(206, 128, 48),
            },
            NodeCreateTemplate {
                title: "Flow Branch".into(),
                category: "Flow".into(),
                color: Color32::from_rgb(138, 92, 232),
            },
            NodeCreateTemplate {
                title: "Reroute Relay".into(),
                category: "Utility".into(),
                color: Color32::from_rgb(46, 178, 140),
            },
        ]
    }

    /// 若非减弱动态模式，为即将断开的连线生成一段回缩淡出动画。
    fn spawn_retracting_wire_for(&mut self, wire_key: WireKey, retract_from_start: bool) {
        if !self.interaction_tokens.dissolve.enabled
            || self.motion_choice.resolved_preset(self.system_reduced_motion)
                == eui::MotionPreset::Reduced
        {
            return;
        }
        let Some(wire) = self.graph.wires.iter().find(|w| w.key == wire_key) else {
            return;
        };
        let points_world = self
            .wire_cache
            .wire_polyline_world(wire_key)
            .unwrap_or_else(|| {
                let pins = self.node_layout.world_pin_positions();
                match (pins.get(&wire.from_pin), pins.get(&wire.to_pin)) {
                    (Some(&a), Some(&b)) => vec![a, b],
                    _ => Vec::new(),
                }
            });
        if points_world.len() < 2 {
            return;
        }
        if self.retracting_wires.len() >= MAX_RETRACTING_WIRES {
            self.retracting_wires.remove(0);
        }
        self.retracting_wires.push(RetractingWire::new(
            points_world,
            wire.color,
            wire.kind == WireKind::Exec,
            retract_from_start,
        ));
        self.last_overlay_key = None;
    }

    /// 断开单条连线并触发回缩动画，同时清理悬停与 Reroute 选中状态。
    fn disconnect_wire_with_animation(&mut self, wire_key: WireKey, retract_from_start: bool) {
        self.spawn_retracting_wire_for(wire_key, retract_from_start);
        self.graph.on_command(GraphCommand::DisconnectWire(wire_key));
        if self.hovered_wire == Some(wire_key) {
            self.hovered_wire = None;
        }
        if self.selected_reroute.is_some_and(|(w, _)| w == wire_key) {
            self.selected_reroute = None;
            self.interaction.active_reroute = None;
        }
        self.interaction_rev = self.interaction_rev.wrapping_add(1);
    }

    /// 断开挂接在指定引脚上的全部连线，并分别从该引脚一侧触发回缩动画。
    fn disconnect_pin_wires_with_animation(&mut self, pin: PinKey) -> usize {
        let targets: Vec<(WireKey, bool)> = self
            .graph
            .wires
            .iter()
            .filter(|w| w.from_pin == pin || w.to_pin == pin)
            .map(|w| (w.key, w.from_pin == pin))
            .collect();
        let count = targets.len();
        for (wire_key, retract_from_start) in targets {
            self.disconnect_wire_with_animation(wire_key, retract_from_start);
        }
        count
    }

    /// 判断画布局部坐标 `local` 是否落在指定连线任一端点删除半径内；
    /// 若命中返回 `Some(retract_from_start)`，否则返回 `None`。
    fn is_near_wire_endpoint_local(&self, wire_key: WireKey, local: Vec2) -> Option<bool> {
        let wire = self.graph.wires.iter().find(|w| w.key == wire_key)?;
        let pins = self.node_layout.world_pin_positions();
        let from_world = *pins.get(&wire.from_pin)?;
        let to_world = *pins.get(&wire.to_pin)?;
        let from_screen = self.camera.world_to_screen(from_world);
        let to_screen = self.camera.world_to_screen(to_world);
        let radius = endpoint_delete_radius_px(wire.kind == WireKind::Exec, self.camera.zoom);
        let d_start = (local - from_screen).length();
        let d_end = (local - to_screen).length();
        if d_start <= radius || d_end <= radius {
            Some(d_start <= d_end)
        } else {
            None
        }
    }

    /// 根据指针距离连线两端点的远近，决定回缩动画从起点还是终点缩回。
    fn wire_retract_from_start_for_local(&self, wire_key: WireKey, local: Vec2) -> bool {
        let Some(wire) = self.graph.wires.iter().find(|w| w.key == wire_key) else {
            return true;
        };
        let pins = self.node_layout.world_pin_positions();
        let (Some(&from_world), Some(&to_world)) = (pins.get(&wire.from_pin), pins.get(&wire.to_pin))
        else {
            return true;
        };
        let d_start_sq = (local - self.camera.world_to_screen(from_world)).length_squared();
        let d_end_sq = (local - self.camera.world_to_screen(to_world)).length_squared();
        d_start_sq <= d_end_sq
    }

    /// 处理中央画布视口内的全部指针、滚轮、捏合、触控板与键盘交互。
    fn handle_canvas_input(&mut self, input: &UiInputFrame) {
        let bounds = self.viewport_bounds;
        let vp_size = bounds.size();
        if vp_size.x <= 1.0 || vp_size.y <= 1.0 {
            return;
        }
        let dt = input.delta_seconds().clamp(1.0 / 240.0, 0.05);
        let pan_bounds = self
            .camera
            .compute_pan_bounds(vp_size, self.graph.content_bounds());

        let contains_abs = |pt: Vec2| {
            pt.x >= bounds.min.x
                && pt.x <= bounds.max.x
                && pt.y >= bounds.min.y
                && pt.y <= bounds.max.y
        };
        let mods_frame = input.modifiers();
        let alt_disconnect_frame = mods_frame.alt && !mods_frame.command;
        let next_disconnect_cursor = if alt_disconnect_frame {
            input
                .pointer_position
                .filter(|&p| contains_abs(p))
                .map(|p| p - bounds.min)
                .or_else(|| {
                    self.last_pointer_local.filter(|&lp| {
                        lp.x >= 0.0 && lp.x <= vp_size.x && lp.y >= 0.0 && lp.y <= vp_size.y
                    })
                })
        } else {
            None
        };
        if self.disconnect_cursor != next_disconnect_cursor {
            self.disconnect_cursor = next_disconnect_cursor;
            self.interaction_rev = self.interaction_rev.wrapping_add(1);
        }

        for event in input.events() {
            let abs_pos = event.pointer_position.or(input.pointer_position);
            let local_pos = abs_pos.map(|p| p - bounds.min);
            let in_canvas = abs_pos.is_some_and(contains_abs);

            match &event.kind {
                UiInputEventKind::PointerMove => {
                    let Some(local) = local_pos else { continue };
                    self.last_pointer_local = Some(local);
                    let next_dc = if alt_disconnect_frame && in_canvas {
                        Some(local)
                    } else {
                        None
                    };
                    if self.disconnect_cursor != next_dc {
                        self.disconnect_cursor = next_dc;
                        self.interaction_rev = self.interaction_rev.wrapping_add(1);
                    }
                    match self.active_gesture {
                        Some(ActiveCanvasGesture::Panning { last_local, button }) => {
                            let delta = local - last_local;
                            self.camera.apply_pan_drag(delta, dt, vp_size, pan_bounds);
                            self.active_gesture = Some(ActiveCanvasGesture::Panning {
                                last_local: local,
                                button,
                            });
                        }
                        Some(ActiveCanvasGesture::MarqueeSelect) => {
                            if let Some(marquee) = self.active_marquee.as_mut() {
                                marquee.update(local, vp_size);
                                if self.interaction_tokens.edge_auto_pan_enabled
                                    && marquee.exceeded_threshold(&self.camera)
                                {
                                    self.camera
                                        .step_edge_auto_pan(local, vp_size, dt, pan_bounds);
                                }
                                let preview = marquee.preview_selection_with_wire_cache(
                                    &self.camera,
                                    self.graph.nodes(),
                                    self.graph.wires(),
                                    self.node_layout.world_pin_positions(),
                                    Some(&self.wire_cache),
                                );
                                self.interaction.marquee_preview_nodes = Some(preview.node_set());
                                self.interaction_rev = self.interaction_rev.wrapping_add(1);
                            }
                        }
                        Some(ActiveCanvasGesture::DraggingNode {
                            node,
                            grab_offset_world,
                        }) => {
                            let edge_world = if self.interaction_tokens.edge_auto_pan_enabled {
                                self.camera
                                    .step_edge_auto_pan(local, vp_size, dt, pan_bounds)
                            } else {
                                Vec2::ZERO
                            };
                            let target_world =
                                self.camera.screen_to_world(local) - grab_offset_world + edge_world;
                            let delta = self
                                .graph
                                .nodes
                                .iter()
                                .find(|n| n.key == node)
                                .map(|n| target_world - n.position)
                                .unwrap_or(Vec2::ZERO);
                            let selected_moves: Vec<(NodeKey, Vec2)> = self
                                .graph
                                .nodes
                                .iter()
                                .filter(|n| n.selected || n.key == node)
                                .map(|n| (n.key, n.position + delta))
                                .collect();
                            self.graph
                                .on_command(GraphCommand::MoveNodes(selected_moves));
                            self.telemetry_dirty = true;
                        }
                        Some(ActiveCanvasGesture::DraggingReroute {
                            wire,
                            reroute,
                            grab_offset_world,
                        }) => {
                            let edge_world = if self.interaction_tokens.edge_auto_pan_enabled {
                                self.camera
                                    .step_edge_auto_pan(local, vp_size, dt, pan_bounds)
                            } else {
                                Vec2::ZERO
                            };
                            let target_world =
                                self.camera.screen_to_world(local) - grab_offset_world + edge_world;
                            self.graph.on_command(GraphCommand::MoveReroute {
                                wire,
                                reroute,
                                world_pos: target_world,
                            });
                            self.telemetry_dirty = true;
                        }
                        Some(ActiveCanvasGesture::DraggingWire {
                            source_pin,
                            source_color,
                            press_local,
                            ..
                        }) => {
                            self.active_gesture = Some(ActiveCanvasGesture::DraggingWire {
                                source_pin,
                                source_color,
                                press_local,
                                current_local: local,
                            });
                            self.active_pin_field =
                                Some(self.evaluate_pin_field(source_pin, source_color, local));
                            self.interaction_rev = self.interaction_rev.wrapping_add(1);
                            if self.tablet_mode {
                                self.touch_kit.update_touch_drag(
                                    local,
                                    self.graph.nodes(),
                                    self.node_layout.world_pin_positions(),
                                    &self.camera,
                                    &self.graph,
                                );
                            } else {
                                self.update_hover_state(local);
                            }
                        }
                        Some(
                            ActiveCanvasGesture::DisconnectPin { .. }
                            | ActiveCanvasGesture::DisconnectWire { .. },
                        ) => {}
                        None => {
                            if in_canvas {
                                self.update_hover_state(local);
                            } else if self.interaction.hovered_pin.is_some()
                                || self.interaction.hovered_reroute.is_some()
                                || self.interaction.hovered_node.is_some()
                                || self.hovered_wire.is_some()
                            {
                                self.interaction.hovered_pin = None;
                                self.interaction.hovered_reroute = None;
                                self.interaction.hovered_node = None;
                                if self.graph.set_wire_hovered(self.hovered_wire, None) {
                                    self.hovered_wire = None;
                                }
                                self.interaction_rev = self.interaction_rev.wrapping_add(1);
                            }
                        }
                    }
                }
                UiInputEventKind::PointerButton {
                    button: UiPointerButton::Primary,
                    pressed: true,
                } => {
                    if !in_canvas {
                        continue;
                    }
                    let Some(local) = local_pos else { continue };
                    self.last_pointer_local = Some(local);

                    // 1. 优先响应空白处快速创建节点浮层。
                    if let Some(popup) = self.node_create_popup.clone() {
                        let dummy = StudioCanvasOverlay {
                            node_create_popup: Some(popup.clone()),
                            ..Default::default()
                        };
                        let buttons = dummy.node_create_buttons(vp_size);
                        if let Some(hit) = buttons.iter().find(|b| {
                            local.x >= b.rect_local.min.x
                                && local.x <= b.rect_local.max.x
                                && local.y >= b.rect_local.min.y
                                && local.y <= b.rect_local.max.y
                        }) && let Some(tmpl) = popup.templates.get(hit.template_idx)
                        {
                            self.graph.spawn_node_and_connect(
                                &tmpl.title,
                                &tmpl.category,
                                tmpl.color,
                                popup.world_pos,
                                popup.source_pin,
                            );
                            self.node_create_popup = None;
                            self.interaction_rev = self.interaction_rev.wrapping_add(1);
                            self.telemetry_dirty = true;
                            continue;
                        } else {
                            self.node_create_popup = None;
                            self.interaction_rev = self.interaction_rev.wrapping_add(1);
                        }
                    }

                    // 2. 响应平板端口选择浮层按钮。
                    if self.touch_kit.port_picker.is_some() {
                        let dummy_overlay = StudioCanvasOverlay {
                            port_picker: self.touch_kit.port_picker.clone(),
                            ..Default::default()
                        };
                        let buttons = dummy_overlay.port_picker_buttons(vp_size);
                        if let Some(hit) = buttons.iter().find(|b| {
                            local.x >= b.rect_local.min.x
                                && local.x <= b.rect_local.max.x
                                && local.y >= b.rect_local.min.y
                                && local.y <= b.rect_local.max.y
                        }) {
                            let _ = self
                                .touch_kit
                                .pick_port_from_popup(hit.pin, &mut self.graph);
                            self.clear_compatibility_highlights();
                            self.interaction_rev = self.interaction_rev.wrapping_add(1);
                            self.telemetry_dirty = true;
                            continue;
                        } else {
                            self.touch_kit.port_picker = None;
                            self.interaction_rev = self.interaction_rev.wrapping_add(1);
                        }
                    }

                    // 2.2 强制框选（Shift + Ctrl/Cmd + 左键，不含 Alt）：即使落在节点/引脚/连线内部也直接开始替换框选。
                    let mods = input.modifiers();
                    let ctrl_or_cmd = mods.command || mods.control;
                    if GraphSelectionIntent::is_force_marquee(mods.shift, ctrl_or_cmd, mods.alt) {
                        self.sync_selection_state_from_graph();
                        self.selected_reroute = None;
                        let session = MarqueeSession::begin(
                            local,
                            &self.camera,
                            vp_size,
                            GraphSelectionIntent::Replace,
                            self.marquee_match_mode,
                            self.marquee_include_wires,
                            &self.selection_state,
                        );
                        self.interaction.marquee_preview_nodes = None;
                        self.active_marquee = Some(session);
                        self.active_gesture = Some(ActiveCanvasGesture::MarqueeSelect);
                        self.interaction_rev = self.interaction_rev.wrapping_add(1);
                        continue;
                    }

                    // 2.5 Alt/Option+左键断开（按下武装、松开确认仍在目标上才断开）。
                    let alt_disconnect = mods.alt && !mods.command;
                    let pin_radius = if self.tablet_mode { 20.0 } else { 14.0 };
                    if alt_disconnect {
                        if let Some((pin_key, _)) = self.hit_test_pin_local(local, pin_radius) {
                            self.active_gesture =
                                Some(ActiveCanvasGesture::DisconnectPin { pin: pin_key });
                            self.interaction_rev = self.interaction_rev.wrapping_add(1);
                            continue;
                        }
                        let world_pt = self.camera.screen_to_world(local);
                        if let Some(hit) = self
                            .wire_cache
                            .hit_test(world_pt, 10.0 / self.camera.zoom.max(0.1))
                        {
                            self.active_gesture = Some(ActiveCanvasGesture::DisconnectWire {
                                wire: hit.wire,
                                press_local: local,
                            });
                            self.interaction_rev = self.interaction_rev.wrapping_add(1);
                            continue;
                        }
                    }

                    // 2.8 双击连线端点删线优先于引脚拉线（避免贴近引脚双击误触发拉线）。
                    if !self.tablet_mode {
                        let world_pt = self.camera.screen_to_world(local);
                        if let Some(hit) = self
                            .wire_cache
                            .hit_test(world_pt, 10.0 / self.camera.zoom.max(0.1))
                        {
                            let now = Instant::now();
                            let is_double_click =
                                self.last_wire_click.is_some_and(|(w, prev_pos, t)| {
                                    w == hit.wire
                                        && now.saturating_duration_since(t)
                                            <= DOUBLE_CLICK_MAX_INTERVAL
                                        && (local - prev_pos).length() <= DOUBLE_CLICK_MAX_DIST_PX
                                });
                            if is_double_click
                                && let Some(retract_from_start) =
                                    self.is_near_wire_endpoint_local(hit.wire, local)
                            {
                                self.disconnect_wire_with_animation(hit.wire, retract_from_start);
                                self.last_wire_click = None;
                                self.sync_ui_readouts();
                                self.telemetry_dirty = true;
                                continue;
                            }
                        }
                    }

                    // 3. 引脚命中检测（拉线或平板 Tap-to-Connect）。
                    if let Some((pin_key, pin_color)) = self.hit_test_pin_local(local, pin_radius) {
                        if self.tablet_mode && self.touch_kit.tap_armed_source.is_some() {
                            let decision = self.touch_kit.on_tap_pin(pin_key, &mut self.graph);
                            self.handle_tap_pin_decision(decision);
                            if let Some(armed) = self.touch_kit.tap_armed_source {
                                self.populate_compatibility_highlights(armed);
                            } else {
                                self.clear_compatibility_highlights();
                            }
                            self.telemetry_dirty = true;
                            continue;
                        }
                        self.populate_compatibility_highlights(pin_key);
                        if self.tablet_mode {
                            self.touch_kit.begin_touch_drag(pin_key, local);
                        }
                        self.active_gesture = Some(ActiveCanvasGesture::DraggingWire {
                            source_pin: pin_key,
                            source_color: pin_color,
                            press_local: local,
                            current_local: local,
                        });
                        self.active_pin_field =
                            Some(self.evaluate_pin_field(pin_key, pin_color, local));
                        self.interaction_rev = self.interaction_rev.wrapping_add(1);
                        continue;
                    }

                    // 3.5 Reroute 锚点命中检测（左键直接拖动 Reroute 点）。
                    if let Some((wire_key, reroute_key, rr_world)) =
                        self.hit_test_reroute_local(local, pin_radius)
                    {
                        self.selected_reroute = Some((wire_key, reroute_key));
                        self.interaction.active_reroute = Some(reroute_key);
                        self.graph.on_command(GraphCommand::Select {
                            nodes: Vec::new(),
                            wires: vec![wire_key],
                        });
                        if self.dim_unselected {
                            self.graph.set_dim_unselected(true);
                        }
                        let grab_offset = self.camera.screen_to_world(local) - rr_world;
                        self.active_gesture = Some(ActiveCanvasGesture::DraggingReroute {
                            wire: wire_key,
                            reroute: reroute_key,
                            grab_offset_world: grab_offset,
                        });
                        self.interaction_rev = self.interaction_rev.wrapping_add(1);
                        self.sync_ui_readouts();
                        self.telemetry_dirty = true;
                        continue;
                    }

                    // 4. 节点命中检测（对齐旧蓝图：Shift 加选、Ctrl/Cmd 切换、多选同拖保持选集与 primary）。
                    let selection_intent =
                        GraphSelectionIntent::from_modifiers(mods.shift, ctrl_or_cmd);
                    if let Some(node_key) = self.hit_test_node_local(local) {
                        self.selected_reroute = None;
                        self.sync_selection_state_from_graph();
                        let (changed, should_drag) =
                            self.selection_state.press_node(node_key, selection_intent);
                        if changed {
                            self.commit_selection_state();
                        }
                        if should_drag
                            && let Some(node) = self.graph.nodes.iter().find(|n| n.key == node_key)
                        {
                            let grab_offset = self.camera.screen_to_world(local) - node.position;
                            self.active_gesture = Some(ActiveCanvasGesture::DraggingNode {
                                node: node_key,
                                grab_offset_world: grab_offset,
                            });
                        }
                        self.sync_ui_readouts();
                        self.telemetry_dirty = true;
                        continue;
                    }

                    // 5. 连线命中检测（单击互斥选中 / Shift 加选 / Ctrl·Cmd 切换 / 双击插入 Reroute 锚点）。
                    let world_pt = self.camera.screen_to_world(local);
                    if let Some(hit) = self
                        .wire_cache
                        .hit_test(world_pt, 10.0 / self.camera.zoom.max(0.1))
                    {
                        self.selected_reroute = None;
                        let now = Instant::now();
                        let is_double_click =
                            self.last_wire_click.is_some_and(|(w, prev_pos, t)| {
                                w == hit.wire
                                    && now.saturating_duration_since(t) <= DOUBLE_CLICK_MAX_INTERVAL
                                    && (local - prev_pos).length() <= DOUBLE_CLICK_MAX_DIST_PX
                            });
                        if is_double_click {
                            if let Some(retract_from_start) =
                                self.is_near_wire_endpoint_local(hit.wire, local)
                            {
                                self.disconnect_wire_with_animation(hit.wire, retract_from_start);
                            } else {
                                self.graph.on_command(GraphCommand::InsertReroute {
                                    wire: hit.wire,
                                    segment_index: hit.span_index,
                                    world_pos: hit.world_pos,
                                });
                            }
                            self.last_wire_click = None;
                        } else {
                            self.sync_selection_state_from_graph();
                            if self.selection_state.select_wire(hit.wire, selection_intent) {
                                self.commit_selection_state();
                            }
                            self.last_wire_click = Some((hit.wire, local, now));
                        }
                        self.sync_ui_readouts();
                        self.telemetry_dirty = true;
                        continue;
                    }

                    // 6. 空白区域：左键直接框选、Shift 加选框选、Ctrl/Cmd 减选框选，或画布平移拖拽。
                    self.selected_reroute = None;
                    if self.left_drag_marquee_mode
                        || (self.interaction_tokens.marquee_select_enabled
                            && (mods.shift || ctrl_or_cmd))
                    {
                        self.sync_selection_state_from_graph();
                        let session = MarqueeSession::begin(
                            local,
                            &self.camera,
                            vp_size,
                            selection_intent,
                            self.marquee_match_mode,
                            self.marquee_include_wires,
                            &self.selection_state,
                        );
                        self.interaction.marquee_preview_nodes = None;
                        self.active_marquee = Some(session);
                        self.active_gesture = Some(ActiveCanvasGesture::MarqueeSelect);
                        self.interaction_rev = self.interaction_rev.wrapping_add(1);
                    } else {
                        self.selection_state.clear();
                        self.commit_selection_state();
                        self.touch_kit.cancel();
                        self.clear_compatibility_highlights();
                        self.camera.begin_pan_drag();
                        self.active_gesture = Some(ActiveCanvasGesture::Panning {
                            last_local: local,
                            button: UiPointerButton::Primary,
                        });
                        self.sync_ui_readouts();
                    }
                }
                UiInputEventKind::PointerButton {
                    button: UiPointerButton::Primary,
                    pressed: false,
                } => {
                    self.pending_pointer_up = true;
                    // 若当前由右键/中键持有平移手势，左键松开不得误结束该平移。
                    if matches!(
                        self.active_gesture,
                        Some(ActiveCanvasGesture::Panning { button, .. })
                            if button != UiPointerButton::Primary
                    ) {
                        continue;
                    }
                    match self.active_gesture.take() {
                        Some(ActiveCanvasGesture::Panning { .. }) => {
                            self.camera.end_pan_drag();
                        }
                        Some(ActiveCanvasGesture::MarqueeSelect) => {
                            self.interaction.marquee_preview_nodes = None;
                            if let Some(marquee) = self.active_marquee.take() {
                                let final_sel = marquee.finish_with_wire_cache(
                                    &self.camera,
                                    self.graph.nodes(),
                                    self.graph.wires(),
                                    self.node_layout.world_pin_positions(),
                                    Some(&self.wire_cache),
                                );
                                self.selection_state = final_sel;
                                self.commit_selection_state();
                            }
                            self.interaction_rev = self.interaction_rev.wrapping_add(1);
                            self.sync_ui_readouts();
                            self.telemetry_dirty = true;
                        }
                        Some(ActiveCanvasGesture::DraggingNode { .. }) => {
                            self.wire_cache.notify_pointer_up();
                            self.telemetry_dirty = true;
                        }
                        Some(ActiveCanvasGesture::DraggingReroute { .. }) => {
                            self.interaction.active_reroute = None;
                            self.wire_cache.notify_pointer_up();
                            self.interaction_rev = self.interaction_rev.wrapping_add(1);
                            self.sync_ui_readouts();
                            self.telemetry_dirty = true;
                        }
                        Some(ActiveCanvasGesture::DraggingWire {
                            source_pin,
                            source_color,
                            press_local,
                            current_local,
                        }) => {
                            // 释放瞬间以最新释放坐标重采样命中与距离场，消除最后一次 Move 与 Up 不一致导致的错连。
                            let release_local = local_pos.unwrap_or(current_local);
                            self.active_pin_field = None;
                            let final_field =
                                self.evaluate_pin_field(source_pin, source_color, release_local);
                            let field_target = final_field.attracted_pin;
                            if self.tablet_mode {
                                let moved_far = (release_local - press_local).length() > 12.0;
                                if !moved_far {
                                    self.touch_kit.drag_source = None;
                                    self.touch_kit.reticle_screen_pos = None;
                                    let decision =
                                        self.touch_kit.on_tap_pin(source_pin, &mut self.graph);
                                    self.handle_tap_pin_decision(decision);
                                } else {
                                    self.touch_kit.update_touch_drag(
                                        release_local,
                                        self.graph.nodes(),
                                        self.node_layout.world_pin_positions(),
                                        &self.camera,
                                        &self.graph,
                                    );
                                    let nodes_snapshot = self.graph.nodes().to_vec();
                                    self.touch_kit.end_touch_drag(
                                        &nodes_snapshot,
                                        &self.camera,
                                        &mut self.graph,
                                    );
                                }
                            } else if let Some(target_pin) = field_target.or_else(|| {
                                self.hit_test_pin_local(release_local, 18.0).map(|(p, _)| p)
                            }) && self
                                .graph
                                .can_connect(source_pin, target_pin)
                                .is_allowed()
                            {
                                self.graph.on_command(GraphCommand::ConnectPins {
                                    from: source_pin,
                                    to: target_pin,
                                });
                            } else if self.hit_test_node_local(release_local).is_none() {
                                // 拉线释放于空白区域：按实际拖拽位移判定，弹出快速建节点浮层。
                                let moved_far = (release_local - press_local).length() > 28.0;
                                if moved_far {
                                    self.node_create_popup = Some(NodeCreatePopup {
                                        screen_pos: release_local,
                                        world_pos: self.camera.screen_to_world(release_local),
                                        source_pin: Some(source_pin),
                                        templates: Self::default_node_templates(),
                                    });
                                }
                            }
                            if self.touch_kit.tap_armed_source.is_none() {
                                self.clear_compatibility_highlights();
                            }
                            self.interaction_rev = self.interaction_rev.wrapping_add(1);
                            self.telemetry_dirty = true;
                        }
                        Some(ActiveCanvasGesture::DisconnectPin { pin }) => {
                            let pin_radius = if self.tablet_mode { 20.0 } else { 14.0 };
                            let confirmed = local_pos.or(self.last_pointer_local).is_some_and(
                                |rel_local| {
                                    self.hit_test_pin_local(rel_local, pin_radius)
                                        .is_some_and(|(p, _)| p == pin)
                                },
                            );
                            if confirmed && self.disconnect_pin_wires_with_animation(pin) > 0 {
                                self.sync_ui_readouts();
                                self.telemetry_dirty = true;
                            }
                            self.interaction_rev = self.interaction_rev.wrapping_add(1);
                        }
                        Some(ActiveCanvasGesture::DisconnectWire { wire, press_local }) => {
                            let rel_local =
                                local_pos.or(self.last_pointer_local).unwrap_or(press_local);
                            let world_pt = self.camera.screen_to_world(rel_local);
                            let confirmed = self
                                .wire_cache
                                .hit_test(world_pt, 10.0 / self.camera.zoom.max(0.1))
                                .is_some_and(|h| h.wire == wire);
                            if confirmed {
                                let retract_from_start =
                                    self.wire_retract_from_start_for_local(wire, rel_local);
                                self.disconnect_wire_with_animation(wire, retract_from_start);
                                self.sync_ui_readouts();
                                self.telemetry_dirty = true;
                            }
                            self.interaction_rev = self.interaction_rev.wrapping_add(1);
                        }
                        None => {}
                    }
                }
                UiInputEventKind::PointerButton {
                    button: btn @ (UiPointerButton::Secondary | UiPointerButton::Middle),
                    pressed: true,
                } => {
                    // 仅在空闲时允许右键/中键开启平移，严禁覆盖正在进行的拉线、拖节点或框选手势。
                    if in_canvas
                        && self.active_gesture.is_none()
                        && let Some(local) = local_pos
                    {
                        self.camera.begin_pan_drag();
                        self.active_gesture = Some(ActiveCanvasGesture::Panning {
                            last_local: local,
                            button: *btn,
                        });
                    }
                }
                UiInputEventKind::PointerButton {
                    button: btn @ (UiPointerButton::Secondary | UiPointerButton::Middle),
                    pressed: false,
                } => {
                    if matches!(
                        self.active_gesture,
                        Some(ActiveCanvasGesture::Panning { button, .. }) if button == *btn
                    ) {
                        self.active_gesture = None;
                        self.camera.end_pan_drag();
                    }
                }
                UiInputEventKind::Wheel(delta) => {
                    if in_canvas {
                        let anchor = local_pos
                            .or(self.last_pointer_local)
                            .unwrap_or(vp_size * 0.5);
                        // 滚轮围绕当前光标位置做对称指数缩放，并在新倍率下钳位到合法包围盒，避免缩放触发边界回弹。
                        let factor = (delta.y * 0.0022).exp().clamp(0.75, 1.35);
                        self.camera.zoom_around(factor, anchor);
                        self.wire_cache.notify_zoom_changed(self.camera.zoom);
                        self.telemetry_dirty = true;
                    }
                }
                UiInputEventKind::Pinch(delta) => {
                    if in_canvas {
                        let anchor = local_pos
                            .or(self.last_pointer_local)
                            .unwrap_or(vp_size * 0.5);
                        let factor = delta.exp().clamp(0.7, 1.45);
                        self.camera.zoom_around(factor, anchor);
                        self.wire_cache.notify_zoom_changed(self.camera.zoom);
                        self.telemetry_dirty = true;
                    }
                }
                UiInputEventKind::TouchpadScroll(delta) => {
                    if in_canvas {
                        if input.modifiers().command {
                            // 按住 Cmd 键双指滑动时，围绕当前光标位置做平滑指数缩放（下拉放大、上推缩小），
                            // 同时在新倍率下平滑贴合合法边界，避免缩放过程触发越界拉伸或弹簧回弹。
                            if self.touchpad_scrolling || self.touchpad_momentum {
                                self.cmd_zoom_gesture_active = true;
                            }
                            let anchor = local_pos
                                .or(self.last_pointer_local)
                                .unwrap_or(vp_size * 0.5);
                            let factor = (-delta.y * 0.0045).exp().clamp(0.75, 1.35);
                            self.camera.zoom_around(factor, anchor);
                            self.wire_cache.notify_zoom_changed(self.camera.zoom);
                            self.telemetry_dirty = true;
                            continue;
                        }
                        if self.cmd_zoom_gesture_active {
                            if self.touchpad_momentum {
                                // 用户在触控板惯性尚未结束前松开 Cmd，丢弃缩放手势的残留惯性，防止画布被甩向边界。
                                continue;
                            }
                            if !self.touchpad_scrolling {
                                self.cmd_zoom_gesture_active = false;
                            }
                        }
                        let phase = if self.touchpad_scrolling {
                            ScrollPhase::Changed
                        } else if self.touchpad_momentum {
                            if !self.interaction_tokens.trackpad_momentum_enabled {
                                continue;
                            }
                            ScrollPhase::Momentum
                        } else {
                            // 无 Started 阶段的滚动默认走 Discrete，禁止误判为 Momentum 惯性。
                            ScrollPhase::Discrete
                        };
                        // TouchpadScroll 沿用滚动条符号约定（normalize_ui_scroll_delta 已对 PixelDelta 取反），
                        // 画布 render_pan 为内容偏移量，因此双指平移需对 X/Y 轴取反以对齐系统自然滚动方向。
                        let current_bounds = self
                            .camera
                            .compute_pan_bounds(vp_size, self.graph.content_bounds());
                        self.camera
                            .handle_scroll(-*delta, phase, dt, vp_size, current_bounds);
                        self.telemetry_dirty = true;
                    }
                }
                UiInputEventKind::Gesture { gesture, phase } => match (gesture, phase) {
                    (UiGesture::Scroll, UiGesturePhase::Started) => {
                        self.touchpad_scrolling = true;
                        self.touchpad_momentum = false;
                        if input.modifiers().command {
                            self.cmd_zoom_gesture_active = true;
                        } else {
                            self.cmd_zoom_gesture_active = false;
                            let current_bounds = self
                                .camera
                                .compute_pan_bounds(vp_size, self.graph.content_bounds());
                            self.camera.handle_scroll(
                                Vec2::ZERO,
                                ScrollPhase::Began,
                                dt,
                                vp_size,
                                current_bounds,
                            );
                        }
                    }
                    (UiGesture::Scroll, UiGesturePhase::Ended | UiGesturePhase::Cancelled) => {
                        self.touchpad_scrolling = false;
                        if !self.cmd_zoom_gesture_active {
                            let current_bounds = self
                                .camera
                                .compute_pan_bounds(vp_size, self.graph.content_bounds());
                            self.camera.handle_scroll(
                                Vec2::ZERO,
                                ScrollPhase::Ended,
                                dt,
                                vp_size,
                                current_bounds,
                            );
                        }
                    }
                    (UiGesture::ScrollMomentum, UiGesturePhase::Started) => {
                        self.touchpad_scrolling = false;
                        self.touchpad_momentum = true;
                    }
                    (
                        UiGesture::ScrollMomentum,
                        UiGesturePhase::Ended | UiGesturePhase::Cancelled,
                    ) => {
                        self.touchpad_momentum = false;
                        let was_cmd_zoom = std::mem::take(&mut self.cmd_zoom_gesture_active);
                        if !was_cmd_zoom {
                            let current_bounds = self
                                .camera
                                .compute_pan_bounds(vp_size, self.graph.content_bounds());
                            self.camera.handle_scroll(
                                Vec2::ZERO,
                                ScrollPhase::Ended,
                                dt,
                                vp_size,
                                current_bounds,
                            );
                        }
                    }
                    _ => {}
                },
                UiInputEventKind::Command {
                    command: UiInputCommand::SelectAll,
                    ..
                } => {
                    let all_nodes: Vec<NodeKey> = self.graph.nodes.iter().map(|n| n.key).collect();
                    let all_wires: Vec<WireKey> = self.graph.wires.iter().map(|w| w.key).collect();
                    self.selection_state.select_all(all_nodes, all_wires);
                    self.commit_selection_state();
                    self.sync_ui_readouts();
                    self.telemetry_dirty = true;
                }
                UiInputEventKind::Key {
                    key: UiInputKey::Delete | UiInputKey::Backspace,
                    pressed: true,
                    ..
                } => {
                    let sel_nodes: Vec<NodeKey> = self
                        .graph
                        .nodes
                        .iter()
                        .filter(|n| n.selected)
                        .map(|n| n.key)
                        .collect();
                    if sel_nodes.is_empty()
                        && let Some((w_key, rr_key)) = self.selected_reroute.take()
                        && self.graph.remove_reroute(w_key, rr_key)
                    {
                        self.interaction.active_reroute = None;
                        self.interaction.hovered_reroute = None;
                        self.interaction_rev = self.interaction_rev.wrapping_add(1);
                        self.sync_ui_readouts();
                        self.telemetry_dirty = true;
                        continue;
                    }
                    let sel_wires: Vec<WireKey> = self
                        .graph
                        .wires
                        .iter()
                        .filter(|w| w.selected)
                        .map(|w| w.key)
                        .collect();
                    if !sel_nodes.is_empty() || !sel_wires.is_empty() {
                        // 全链路改为 HashSet 索引与预算截断，彻底消除批量删除 O(N² + E² + NE) 卡顿。
                        let sel_node_set: HashSet<NodeKey> = sel_nodes.iter().copied().collect();
                        let sel_wire_set: HashSet<WireKey> = sel_wires.iter().copied().collect();
                        let reduced_motion = self
                            .motion_choice
                            .resolved_preset(self.system_reduced_motion)
                            == eui::MotionPreset::Reduced;
                        let effects_active =
                            self.interaction_tokens.dissolve.enabled && !reduced_motion;

                        if effects_active {
                            let retract_budget =
                                MAX_RETRACTING_WIRES.saturating_sub(self.retracting_wires.len());
                            if retract_budget > 0 {
                                let pins = self.node_layout.world_pin_positions();
                                let mut spawned_retract = 0usize;
                                for w in &self.graph.wires {
                                    if spawned_retract >= retract_budget {
                                        break;
                                    }
                                    let from_del = sel_node_set.contains(&w.from_node);
                                    let to_del = sel_node_set.contains(&w.to_node);
                                    if !from_del && !to_del && !sel_wire_set.contains(&w.key) {
                                        continue;
                                    }
                                    let from_start = if from_del {
                                        true
                                    } else if to_del {
                                        false
                                    } else {
                                        true
                                    };
                                    let points_world = self
                                        .wire_cache
                                        .wire_polyline_world(w.key)
                                        .unwrap_or_else(|| {
                                            match (pins.get(&w.from_pin), pins.get(&w.to_pin)) {
                                                (Some(&a), Some(&b)) => vec![a, b],
                                                _ => Vec::new(),
                                            }
                                        });
                                    if points_world.len() >= 2 {
                                        self.retracting_wires.push(RetractingWire::new(
                                            points_world,
                                            w.color,
                                            w.kind == WireKind::Exec,
                                            from_start,
                                        ));
                                        spawned_retract += 1;
                                    }
                                }
                                if spawned_retract > 0 {
                                    self.last_overlay_key = None;
                                }
                            }

                            let mut spawned_dissolve = false;
                            for node in &self.graph.nodes {
                                if !sel_node_set.contains(&node.key) {
                                    continue;
                                }
                                if self.dissolve_state.spawn_from_node(
                                    node,
                                    DEFAULT_NODE_HEADER_HEIGHT,
                                    self.node_style.corner_radius_px,
                                    DEFAULT_PIN_ROW_GAP,
                                    &self.interaction_tokens.dissolve,
                                    reduced_motion,
                                ) {
                                    spawned_dissolve = true;
                                }
                            }
                            if spawned_dissolve {
                                self.last_overlay_key = None;
                            }
                        }

                        // 回收被删节点对应的文本布局缓存条目，防止长会话内存持续累积。
                        for &nk in &sel_nodes {
                            self.text_cache.remove_owner(nk);
                        }
                        self.graph.on_command(GraphCommand::DeleteSelection {
                            nodes: sel_nodes,
                            wires: sel_wires,
                        });
                        self.sync_ui_readouts();
                        self.telemetry_dirty = true;
                    }
                }
                UiInputEventKind::Key {
                    key: UiInputKey::Character(ch),
                    pressed: true,
                    repeat: false,
                } if ch.eq_ignore_ascii_case("f")
                    && !input.modifiers().command
                    && !input.modifiers().control
                    && !input.modifiers().alt =>
                {
                    self.sync_selection_state_from_graph();
                    if let Some(world_rect) = selection_or_all_world_bounds(
                        self.graph.nodes(),
                        &self.selection_state.nodes,
                    ) && self.camera.focus_world_rect(world_rect, vp_size, 56.0)
                    {
                        self.wire_cache.notify_zoom_changed(self.camera.zoom);
                        self.telemetry_dirty = true;
                    }
                }
                UiInputEventKind::Key {
                    key: UiInputKey::Escape,
                    pressed: true,
                    ..
                } => {
                    self.cancel_active_gesture();
                    self.last_action_notice = None;
                }
                UiInputEventKind::WindowFocus(false) => {
                    if self.active_gesture.is_some()
                        || self.active_marquee.is_some()
                        || self.active_pin_field.is_some()
                        || self.node_create_popup.is_some()
                        || self.touch_kit.drag_source.is_some()
                    {
                        self.cancel_active_gesture();
                    }
                }
                _ => {}
            }
        }
    }

    fn handle_tap_pin_decision(&mut self, decision: Option<ConnectDecision>) {
        match decision {
            Some(ConnectDecision::Allow) => {
                self.last_action_notice = None;
            }
            Some(ConnectDecision::AllowWithConversion { label }) => {
                log::info!("Tap-to-Connect 已自动插入类型转换: {label}");
                self.last_action_notice = Some(format!("已连接（类型转换: {label}）"));
                self.interaction_rev = self.interaction_rev.wrapping_add(1);
            }
            Some(ConnectDecision::Reject { reason }) => {
                log::warn!("Tap-to-Connect 连线被拒绝: {reason}");
                self.last_action_notice = Some(format!("连线失败: {reason}"));
                self.interaction_rev = self.interaction_rev.wrapping_add(1);
            }
            None => {}
        }
    }

    /// 节流刷新 `WorkbenchBottomBar` 左右状态槽与底部 `Telemetry` 详情面板。
    fn update_telemetry_status_if_needed(&mut self, now: Instant) -> bool {
        let due = self.telemetry_dirty
            || self.last_gpu_error.is_some()
            || now.saturating_duration_since(self.last_telemetry_update)
                >= TELEMETRY_REFRESH_INTERVAL;
        if !due {
            return false;
        }
        let desc = scene_by_page(self.page);
        let status_left = if let Some(err) = &self.last_gpu_error {
            format!("[GPU 错误] {err} · {}", desc.tab_title)
        } else if let Some(notice) = &self.last_action_notice {
            format!("[提示] {notice} · {}", desc.tab_title)
        } else {
            format!(
                "{} · 主题:{} · 动效:{} · 网格:{:?}({}) · Zoom:{:.2}x · {:.0} FPS",
                desc.tab_title,
                self.theme_choice.label(self.system_mode),
                self.motion_choice.label(),
                self.grid_style.pattern,
                if self.classic_grid_active {
                    "原版"
                } else {
                    "弱化"
                },
                self.camera.zoom,
                self.fps_ema,
            )
        };
        // 底部状态栏右槽紧凑指标，确保在标准窗口宽度下完整展示不截断。
        let status_right = format!(
            "DC:{} · Segs:{}/{} (Orb:{}) · Wires:{}/{} · Up:{:.1}KB/{:.0}µs · {:.1}MB",
            self.telemetry.draw_calls,
            self.telemetry.core_segments,
            self.telemetry
                .unculled_core_segments
                .max(self.telemetry.core_segments),
            self.telemetry.orb_segments,
            self.telemetry.visible_wires,
            self.telemetry.total_wires,
            self.telemetry.upload_bytes as f64 / 1024.0,
            self.telemetry.upload_time_us,
            self.telemetry.estimated_vram_bytes as f64 / (1024.0 * 1024.0),
        );

        self.telemetry_dirty = false;
        self.last_telemetry_update = now;
        if status_left == self.last_status_left && status_right == self.last_status_right {
            return false;
        }
        self.last_status_left = status_left.clone();
        self.last_status_right = status_right.clone();

        let detail = format!(
            "{} | {:.1} FPS | CPU:{:.2}ms 文字:{:.2}ms | 上传:{:.1}KB/{:.0}µs | DC:{} | 段数:{}/{} (光球:{}) | 节点:{} 引脚:{} | VRAM:{:.1}MB (已分配缓冲:{:.2}MB / 可见活跃:{:.2}MB) | Overdraw:{:.2}x",
            desc.badge_text,
            self.fps_ema,
            self.telemetry.cpu_layout_ms,
            self.telemetry.text_layout_ms,
            self.telemetry.upload_bytes as f64 / 1024.0,
            self.telemetry.upload_time_us,
            self.telemetry.draw_calls,
            self.telemetry.core_segments,
            self.telemetry.unculled_core_segments,
            self.telemetry.orb_segments,
            self.telemetry.node_surface_count,
            self.telemetry.pin_count,
            self.telemetry.estimated_vram_bytes as f64 / (1024.0 * 1024.0),
            self.telemetry.allocated_gpu_buffer_bytes as f64 / (1024.0 * 1024.0),
            self.telemetry.active_gpu_bytes as f64 / (1024.0 * 1024.0),
            self.telemetry.estimated_overdraw,
        );

        let vm = self.declarative.view_model_mut();
        vm.insert("status.left".into(), UiValue::Text(status_left));
        vm.insert("status.right".into(), UiValue::Text(status_right));
        vm.insert("telemetry.detail".into(), UiValue::Text(detail));
        self.declarative.apply_bindings();
        true
    }

    /// 路由所有声明式命令（`on-click`）、标题栏 `Theme`/`Motion` 分段器与右侧属性滑杆/复选框事件。
    fn handle_declarative_actions(&mut self, frame: &UiFrame) -> bool {
        let mut ui_mutated = false;
        let mut readout_dirty = false;

        let theme_seg_id = self.id("theme-selector");
        let motion_seg_id = self.id("motion-selector");

        for action in &frame.actions {
            let src = action.source;

            // 0. 中央 WorkbenchViewGrid 标签页关闭按钮（×）。
            if action.kind == UiActionKind::CloseRequested
                && let UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(view_key)),
                    ..
                } = &action.value
                && let Some(grid_id) = self.id("scene-view-grid")
            {
                let mut closed = false;
                let mut next_active_key: Option<String> = None;
                let _ = self
                    .declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(grid_id, |w| {
                        if let Some(grid) = w.as_any_mut().downcast_mut::<WorkbenchViewGrid>() {
                            closed = grid.close_view(view_key);
                            if closed {
                                next_active_key = grid.active_view_key().map(str::to_owned);
                            }
                        }
                    });
                if closed {
                    self.scene_canvases.remove(view_key);
                    if let Some(next_key) = next_active_key
                        && next_key != self.active_scene_key
                        && let Some(desc) = scene_by_key(&next_key)
                    {
                        self.active_scene_key = next_key;
                        self.load_scene_graph(desc.page);
                        self.sync_nav_highlight(desc.key, desc.collapse_group_key);
                        self.select_secondary_tab(desc.recommended_inspector_tab);
                        self.declarative.view_model_mut().insert(
                            "studio.scene_badge".into(),
                            UiValue::Text(desc.badge_text.into()),
                        );
                        self.sync_ui_readouts();
                        self.declarative.apply_bindings();
                    }
                    self.telemetry_dirty = true;
                    ui_mutated = true;
                }
                continue;
            }

            // 1. 顶部 WorkbenchTitleBar 两组按钮：Theme 与 Motion 分段器。
            if Some(src) == theme_seg_id {
                let parsed = match &action.value {
                    UiActionValue::Selection { index, key } => key
                        .as_ref()
                        .and_then(|k| match k {
                            UiSelectionKey::Text(s) => ThemeChoice::from_key(s),
                            _ => None,
                        })
                        .or(Some(match *index {
                            0 => ThemeChoice::Light,
                            1 => ThemeChoice::Dark,
                            _ => ThemeChoice::System,
                        })),
                    UiActionValue::Text(key) => ThemeChoice::from_key(key),
                    UiActionValue::Index(idx) => Some(match *idx {
                        0 => ThemeChoice::Light,
                        1 => ThemeChoice::Dark,
                        _ => ThemeChoice::System,
                    }),
                    _ => None,
                };
                if let Some(choice) = parsed {
                    self.set_theme_choice(choice);
                    ui_mutated = true;
                }
                continue;
            }
            if Some(src) == motion_seg_id {
                let parsed = match &action.value {
                    UiActionValue::Selection { index, key } => key
                        .as_ref()
                        .and_then(|k| match k {
                            UiSelectionKey::Text(s) => MotionChoice::from_key(s),
                            _ => None,
                        })
                        .or(Some(match *index {
                            0 => MotionChoice::FollowSystem,
                            1 => MotionChoice::Tool,
                            2 => MotionChoice::Expressive,
                            _ => MotionChoice::Reduced,
                        })),
                    UiActionValue::Text(key) => MotionChoice::from_key(key),
                    UiActionValue::Index(idx) => Some(match *idx {
                        0 => MotionChoice::FollowSystem,
                        1 => MotionChoice::Tool,
                        2 => MotionChoice::Expressive,
                        _ => MotionChoice::Reduced,
                    }),
                    _ => None,
                };
                if let Some(choice) = parsed {
                    self.set_motion_choice(choice);
                    ui_mutated = true;
                }
                continue;
            }

            // 2. 声明式 `on-click` 命令分发（左栏导航、快捷测试、右栏操作与预设导入导出）。
            if action.kind == UiActionKind::Activated
                && let Some(cmd) = self.declarative.command_for(src).map(str::to_owned)
            {
                if let Some(scene_key) = cmd.strip_prefix("scene:") {
                    self.open_or_activate_scene(scene_key, true);
                    ui_mutated = true;
                } else if let Some(test_cmd) = cmd.strip_prefix("test:") {
                    let spawn_center = self
                        .camera
                        .screen_to_world(self.viewport_bounds.size() * 0.5)
                        - Vec2::new(140.0, 90.0);
                    match test_cmd {
                        "bounce" => self.trigger_bounce_demo(),
                        "bounce-left" => {
                            self.trigger_bounce_dir(Vec2::new(720.0, 0.0), "向左越界回弹")
                        }
                        "bounce-right" => {
                            self.trigger_bounce_dir(Vec2::new(-720.0, 0.0), "向右越界回弹")
                        }
                        "bounce-up" => {
                            self.trigger_bounce_dir(Vec2::new(0.0, 520.0), "向上越界回弹")
                        }
                        "bounce-down" => {
                            self.trigger_bounce_dir(Vec2::new(0.0, -520.0), "向下越界回弹")
                        }
                        "cam-preset-soft" => {
                            self.interaction_tokens.camera.rubber_band_coeff = 0.72;
                            self.interaction_tokens.camera.max_overscroll_px = 210.0;
                            self.interaction_tokens.camera.bounce_spring_omega = 16.0;
                            self.last_drag_test_note = "预设: 柔软弹簧".into();
                            self.sync_subsystems_from_tokens();
                            self.sync_all_inspector_controls();
                        }
                        "cam-preset-default" => {
                            self.interaction_tokens.camera = InteractionTokens::default().camera;
                            self.last_drag_test_note = "预设: 默认手感".into();
                            self.sync_subsystems_from_tokens();
                            self.sync_all_inspector_controls();
                        }
                        "cam-preset-stiff" => {
                            self.interaction_tokens.camera.rubber_band_coeff = 0.35;
                            self.interaction_tokens.camera.max_overscroll_px = 85.0;
                            self.interaction_tokens.camera.bounce_spring_omega = 20.0;
                            self.last_drag_test_note = "预设: 硬朗回弹".into();
                            self.sync_subsystems_from_tokens();
                            self.sync_all_inspector_controls();
                        }
                        "toggle-left-drag-mode" => {
                            self.set_left_drag_marquee_mode(!self.left_drag_marquee_mode);
                        }
                        "spawn-pin-pair" => {
                            self.graph.spawn_pin_field_test_pair(spawn_center);
                            readout_dirty = true;
                        }
                        "insert-reroute" => {
                            let preferred =
                                self.graph.wires.iter().find(|w| w.selected).map(|w| w.key);
                            if let Some((wk, rrk)) =
                                self.graph.insert_reroute_on_wire_midpoint(preferred)
                            {
                                self.selected_reroute = Some((wk, rrk));
                                self.interaction_rev = self.interaction_rev.wrapping_add(1);
                            }
                            readout_dirty = true;
                        }
                        "pin-preset-strong-attract" => {
                            let pf = &mut self.interaction_tokens.pin_field;
                            pf.attraction_enabled = true;
                            pf.data_attract_radius_world = 34.0;
                            pf.exec_attract_radius_world = 64.0;
                            pf.data_magnetic_pull = 0.72;
                            pf.exec_magnetic_pull = 0.90;
                            pf.target_color_mix = 0.85;
                            self.sync_subsystems_from_tokens();
                            self.sync_all_inspector_controls();
                        }
                        "pin-preset-strong-repel" => {
                            let pf = &mut self.interaction_tokens.pin_field;
                            pf.repulsion_enabled = true;
                            pf.repulsion_range_world = 42.0;
                            pf.brush_limit_world = 26.0;
                            pf.pressure = 0.95;
                            self.sync_subsystems_from_tokens();
                            self.sync_all_inspector_controls();
                        }
                        "pin-preset-off" => {
                            let pf = &mut self.interaction_tokens.pin_field;
                            pf.attraction_enabled = false;
                            pf.repulsion_enabled = false;
                            self.sync_subsystems_from_tokens();
                            self.sync_all_inspector_controls();
                        }
                        "pin-preset-default" => {
                            self.interaction_tokens.pin_field =
                                graph_canvas::PinFieldConfig::default();
                            self.sync_subsystems_from_tokens();
                            self.sync_all_inspector_controls();
                        }
                        "spawn-large-node" => {
                            self.graph.spawn_large_node(spawn_center);
                            readout_dirty = true;
                        }
                        "spawn-multi-size-cluster" => {
                            self.graph
                                .spawn_multi_size_cluster(spawn_center - Vec2::new(140.0, 40.0));
                            readout_dirty = true;
                        }
                        "toggle-marquee-mode" => {
                            self.toggle_marquee_contain_mode();
                        }
                        "error" => {
                            self.graph.toggle_error_demo();
                            self.telemetry_dirty = true;
                        }
                        "reset-view" => self.reset_camera_for_current_page(),
                        "tablet" => self.toggle_tablet_mode(),
                        "obb" => {
                            self.wire_style.show_obb_wireframe =
                                !self.wire_style.show_obb_wireframe;
                            self.set_checkbox_by_xml(
                                "chk-wire-obb",
                                self.wire_style.show_obb_wireframe,
                            );
                            self.sync_subsystems_from_tokens();
                        }
                        "grid-classic" => self.toggle_muted_vs_classic_grid(),
                        _ => {}
                    }
                    ui_mutated = true;
                } else if let Some(act_cmd) = cmd.strip_prefix("act:") {
                    match act_cmd {
                        "header-style" => self.cycle_header_style(),
                        "grid-pattern" => self.cycle_grid_pattern(),
                        "cycle-quality" => self.cycle_quality(),
                        "text-track" => self.cycle_text_track(),
                        "select-all" => {
                            let all_nodes: Vec<NodeKey> =
                                self.graph.nodes.iter().map(|n| n.key).collect();
                            let all_wires: Vec<WireKey> =
                                self.graph.wires.iter().map(|w| w.key).collect();
                            self.graph.on_command(GraphCommand::Select {
                                nodes: all_nodes,
                                wires: all_wires,
                            });
                            if self.dim_unselected {
                                self.graph.set_dim_unselected(true);
                            }
                            readout_dirty = true;
                        }
                        "clear-sel" => {
                            self.selected_reroute = None;
                            self.graph.on_command(GraphCommand::Select {
                                nodes: Vec::new(),
                                wires: Vec::new(),
                            });
                            self.graph.set_dim_unselected(false);
                            readout_dirty = true;
                        }
                        "invert-sel" => {
                            let inv_nodes: Vec<NodeKey> = self
                                .graph
                                .nodes
                                .iter()
                                .filter(|n| !n.selected)
                                .map(|n| n.key)
                                .collect();
                            let inv_wires: Vec<WireKey> = self
                                .graph
                                .wires
                                .iter()
                                .filter(|w| !w.selected)
                                .map(|w| w.key)
                                .collect();
                            self.graph.on_command(GraphCommand::Select {
                                nodes: inv_nodes,
                                wires: inv_wires,
                            });
                            if self.dim_unselected {
                                self.graph.set_dim_unselected(true);
                            }
                            readout_dirty = true;
                        }
                        "select-connected" => {
                            // 使用固定点连通扩展（不依赖 wires 顺序，保证与拓扑严格一致）。
                            let mut sel_nodes: HashSet<NodeKey> = self
                                .graph
                                .nodes
                                .iter()
                                .filter(|n| n.selected)
                                .map(|n| n.key)
                                .collect();
                            let mut sel_wires: HashSet<WireKey> = self
                                .graph
                                .wires
                                .iter()
                                .filter(|w| w.selected)
                                .map(|w| w.key)
                                .collect();
                            loop {
                                let mut expanded = false;
                                for w in &self.graph.wires {
                                    let touches = sel_nodes.contains(&w.from_node)
                                        || sel_nodes.contains(&w.to_node)
                                        || sel_wires.contains(&w.key);
                                    if touches {
                                        if sel_wires.insert(w.key) {
                                            expanded = true;
                                        }
                                        if sel_nodes.insert(w.from_node) {
                                            expanded = true;
                                        }
                                        if sel_nodes.insert(w.to_node) {
                                            expanded = true;
                                        }
                                    }
                                }
                                if !expanded {
                                    break;
                                }
                            }
                            self.graph.on_command(GraphCommand::Select {
                                nodes: sel_nodes.into_iter().collect(),
                                wires: sel_wires.into_iter().collect(),
                            });
                            if self.dim_unselected {
                                self.graph.set_dim_unselected(true);
                            }
                            readout_dirty = true;
                        }
                        "select-wires-only" => {
                            let all_wires: Vec<WireKey> =
                                self.graph.wires.iter().map(|w| w.key).collect();
                            self.graph.on_command(GraphCommand::Select {
                                nodes: Vec::new(),
                                wires: all_wires,
                            });
                            if self.dim_unselected {
                                self.graph.set_dim_unselected(true);
                            }
                            readout_dirty = true;
                        }
                        "select-nodes-only" => {
                            let all_nodes: Vec<NodeKey> =
                                self.graph.nodes.iter().map(|n| n.key).collect();
                            self.graph.on_command(GraphCommand::Select {
                                nodes: all_nodes,
                                wires: Vec::new(),
                            });
                            if self.dim_unselected {
                                self.graph.set_dim_unselected(true);
                            }
                            readout_dirty = true;
                        }
                        "cycle-density" => {
                            self.stress_wire_density = if self.stress_wire_density < 2.0 {
                                2.5
                            } else if self.stress_wire_density < 3.5 {
                                4.0
                            } else {
                                1.5
                            };
                            let lbl = format!("连线密度: {:.1}x", self.stress_wire_density);
                            self.set_button_label_by_xml("btn-cycle-density", &lbl);
                            if let StudioPage::StressNodes(n) = self.page {
                                self.load_scene_graph(StudioPage::StressNodes(n));
                                readout_dirty = true;
                            }
                        }
                        _ => {}
                    }
                    ui_mutated = true;
                } else if let Some(p_cmd) = cmd.strip_prefix("preset:") {
                    match p_cmd {
                        "export" => match self.export_current_preset() {
                            Ok(_) => {
                                self.last_action_notice = None;
                                self.telemetry_dirty = true;
                            }
                            Err(err) => {
                                log::warn!("导出预设失败: {err}");
                                self.last_action_notice = Some(format!("导出预设失败: {err}"));
                                self.interaction_rev = self.interaction_rev.wrapping_add(1);
                                self.telemetry_dirty = true;
                            }
                        },
                        "import" => match self.import_saved_preset() {
                            Ok(()) => {
                                self.last_action_notice = None;
                                self.telemetry_dirty = true;
                            }
                            Err(err) => {
                                log::warn!("导入预设失败: {err}");
                                self.last_action_notice = Some(format!("导入预设失败: {err}"));
                                self.interaction_rev = self.interaction_rev.wrapping_add(1);
                                self.telemetry_dirty = true;
                            }
                        },
                        "dark" => {
                            self.last_action_notice = None;
                            self.apply_preset(StudioPreset::dark_default());
                        }
                        "light" => {
                            self.last_action_notice = None;
                            self.apply_preset(StudioPreset::light_default());
                        }
                        _ => {}
                    }
                    ui_mutated = true;
                }
                continue;
            }

            // 3. 右侧属性面板 Checkbox 状态变更。
            if action.kind == UiActionKind::ValueChanged
                && let UiActionValue::Bool(val) = action.value
            {
                let match_id = |name: &str| self.id(name) == Some(src);
                if match_id("chk-wire-obb") {
                    self.wire_style.show_obb_wireframe = val;
                } else if match_id("chk-wire-dual-depth") {
                    self.wire_style.use_dual_stage_depth_dedup = val;
                } else if match_id("chk-orb-enabled") {
                    self.wire_style.orb_enabled = val;
                } else if match_id("chk-orb-split-app") || match_id("chk-perf-orb-split") {
                    self.perf_toggles.orb_layer_split = val;
                    self.set_checkbox_by_xml("chk-orb-split-app", val);
                    self.set_checkbox_by_xml("chk-perf-orb-split", val);
                } else if match_id("chk-grid-axes") {
                    self.grid_style.show_origin_axes = val;
                } else if match_id("chk-cam-stretch") {
                    self.interaction_tokens.camera.micro_stretch_enabled = val;
                } else if match_id("chk-cam-stretch-tint") {
                    self.interaction_tokens.camera.elastic_tint_enabled = val;
                } else if match_id("chk-trackpad-momentum") {
                    self.interaction_tokens.trackpad_momentum_enabled = val;
                } else if match_id("chk-edge-auto-pan") {
                    self.interaction_tokens.edge_auto_pan_enabled = val;
                } else if match_id("chk-marquee-select") {
                    self.interaction_tokens.marquee_select_enabled = val;
                } else if match_id("chk-test-left-marquee") {
                    self.set_left_drag_marquee_mode(val);
                    ui_mutated = true;
                    continue;
                } else if match_id("chk-test-marquee-wires") {
                    self.marquee_include_wires = val;
                } else if match_id("chk-tablet-mode") {
                    if self.tablet_mode != val {
                        self.toggle_tablet_mode();
                    }
                } else if match_id("chk-tablet-tap") {
                    self.interaction_tokens.touch.tap_to_connect_enabled = val;
                } else if match_id("chk-tablet-picker") {
                    self.interaction_tokens.touch.node_body_port_picker_enabled = val;
                } else if match_id("chk-field-attract") {
                    self.interaction_tokens.pin_field.attraction_enabled = val;
                } else if match_id("chk-field-repel") {
                    self.interaction_tokens.pin_field.repulsion_enabled = val;
                } else if match_id("chk-dim-unselected") || match_id("chk-test-dim-unselected") {
                    self.dim_unselected = val;
                    self.set_checkbox_by_xml("chk-dim-unselected", val);
                    self.set_checkbox_by_xml("chk-test-dim-unselected", val);
                    self.graph.set_dim_unselected(val);
                } else if match_id("chk-delete-effect") {
                    self.interaction_tokens.dissolve.enabled = val;
                    if !val {
                        self.dissolve_state.clear();
                        self.retracting_wires.clear();
                        self.last_overlay_key = None;
                    }
                } else if match_id("chk-perf-culling") {
                    self.perf_toggles.viewport_culling = val;
                } else if match_id("chk-perf-early-z") {
                    self.perf_toggles.early_z_enabled = val;
                } else if match_id("chk-perf-adaptive") {
                    self.perf_toggles.adaptive_subdivision = val;
                } else if match_id("chk-perf-incremental") {
                    self.perf_toggles.incremental_dirty_upload = val;
                } else if match_id("chk-perf-text-fade") {
                    self.perf_toggles.text_lod_fade_enabled = val;
                } else {
                    continue;
                }
                self.sync_subsystems_from_tokens();
                readout_dirty = true;
                ui_mutated = true;
                continue;
            }

            // 3b. 右侧属性面板 ColorPicker 颜色选择。
            if matches!(
                action.kind,
                UiActionKind::ValueChanged | UiActionKind::EditConfirmed
            ) && let UiActionValue::Color { rgba, .. } = action.value
            {
                let rgb = [
                    f32::from(rgba[0]) / 255.0,
                    f32::from(rgba[1]) / 255.0,
                    f32::from(rgba[2]) / 255.0,
                ];
                let match_id = |name: &str| self.id(name) == Some(src);
                if match_id("cp-cam-stretch-tint-outer") {
                    self.interaction_tokens.camera.elastic_tint_outer_color = rgb;
                } else if match_id("cp-cam-stretch-tint-inner") {
                    self.interaction_tokens.camera.elastic_tint_inner_color = rgb;
                } else {
                    continue;
                }
                self.sync_subsystems_from_tokens();
                readout_dirty = true;
                ui_mutated = true;
                continue;
            }

            // 4. 右侧属性面板 Slider 连续调参。
            if matches!(
                action.kind,
                UiActionKind::ValueChanged | UiActionKind::Moved | UiActionKind::EditConfirmed
            ) && let UiActionValue::Number(raw) = action.value
            {
                let val = raw as f32;
                let match_id = |name: &str| self.id(name) == Some(src);
                if match_id("sld-node-radius") {
                    self.node_style.corner_radius_px = val;
                } else if match_id("sld-node-squircle") {
                    self.node_style.squircle_curvature = val;
                } else if match_id("sld-node-shadow") {
                    self.node_style.shadow_depth = val;
                } else if match_id("sld-node-border") {
                    self.node_style.border_width_px = val;
                } else if match_id("sld-node-highlight") {
                    self.node_style.inner_highlight = val;
                } else if match_id("sld-wire-base-w") {
                    self.wire_style.base_half_width_px = val;
                } else if match_id("sld-wire-scale") {
                    self.wire_style.width_scale = val;
                } else if match_id("sld-wire-exec-mult") {
                    self.wire_style.exec_width_multiplier = val;
                } else if match_id("sld-wire-tension") {
                    self.wire_style.curve_tension = val;
                } else if match_id("sld-wire-feather") {
                    self.wire_style.feather_sigma_px = val;
                } else if match_id("sld-wire-flatness") {
                    self.wire_quality.flatness_tol_px = val;
                } else if match_id("sld-wire-max-depth") {
                    self.wire_quality.max_depth = (val.round() as u8).clamp(1, 8);
                } else if match_id("sld-orb-radius") {
                    self.wire_style.orb_radius_px = val;
                } else if match_id("sld-orb-tail") {
                    self.wire_style.orb_tail_length = val;
                } else if match_id("sld-orb-speed") {
                    self.wire_style.orb_speed_scale = val;
                } else if match_id("sld-orb-glow") {
                    self.wire_style.orb_glow_intensity = val;
                } else if match_id("sld-grid-minor") {
                    self.grid_style.minor_opacity = val;
                } else if match_id("sld-grid-major") {
                    self.grid_style.major_opacity = val;
                } else if match_id("sld-grid-axis-alpha") {
                    self.grid_style.axis_opacity = val;
                } else if match_id("sld-grid-vignette") {
                    self.grid_style.vignette_strength = val;
                } else if match_id("sld-grid-spacing") {
                    self.grid_style.base_spacing = val;
                } else if match_id("sld-grid-subdiv") {
                    self.grid_style.major_subdivisions = val;
                } else if match_id("sld-grid-lod-span") {
                    self.grid_style.lod_crossfade_span = val;
                } else if match_id("sld-cam-padding") {
                    self.interaction_tokens.camera.content_padding_world = val;
                } else if match_id("sld-cam-stiffness") {
                    self.interaction_tokens.camera.rubber_band_coeff = val;
                } else if match_id("sld-cam-overscroll") {
                    self.interaction_tokens.camera.max_overscroll_px = val;
                } else if match_id("sld-cam-omega") {
                    self.interaction_tokens.camera.bounce_spring_omega = val;
                } else if match_id("sld-cam-stretch-max") {
                    self.interaction_tokens.camera.micro_stretch_max = val;
                } else if match_id("sld-cam-stretch-tint-weight") {
                    self.interaction_tokens.camera.elastic_tint_weight = val.clamp(0.0, 1.0);
                } else if match_id("sld-cam-stretch-tint-slope") {
                    self.interaction_tokens.camera.elastic_tint_slope = val.clamp(0.5, 6.0);
                } else if match_id("sld-tablet-reticle") {
                    self.interaction_tokens.touch.reticle_offset_px = val;
                } else if match_id("sld-tablet-snap") {
                    self.interaction_tokens.touch.magnetic_snap_radius_px = val;
                } else if match_id("sld-field-data-r") {
                    self.interaction_tokens.pin_field.data_attract_radius_world = val;
                } else if match_id("sld-field-exec-r") {
                    self.interaction_tokens.pin_field.exec_attract_radius_world = val;
                } else if match_id("sld-field-pull") {
                    self.interaction_tokens.pin_field.data_magnetic_pull = val;
                    self.interaction_tokens.pin_field.exec_magnetic_pull = (val * 1.4).min(1.0);
                } else if match_id("sld-field-color-mix") {
                    self.interaction_tokens.pin_field.target_color_mix = val;
                } else if match_id("sld-field-repel-r") {
                    self.interaction_tokens.pin_field.repulsion_range_world = val;
                } else if match_id("sld-field-brush-limit") {
                    self.interaction_tokens.pin_field.brush_limit_world = val;
                } else if match_id("sld-field-pressure") {
                    self.interaction_tokens.pin_field.pressure = val;
                } else if match_id("sld-perf-lod-zoom") {
                    self.perf_toggles.lod_widget_min_zoom = val;
                } else {
                    continue;
                }
                self.sync_subsystems_from_tokens();
                readout_dirty = true;
                ui_mutated = true;
            }
        }

        if readout_dirty {
            self.sync_ui_readouts();
            self.telemetry_dirty = true;
        }
        ui_mutated
    }

    fn build_canvas_overlay(
        &self,
        _visible_world: Rect,
        labels: Vec<graph_canvas::ProjectedGraphLabel>,
    ) -> StudioCanvasOverlay {
        // 节点标题栏已统一至 GPU SurfacePipeline（node_layout.rs），避免 CPU 圆角与 GPU 超椭圆/缩放边框错位。
        let node_headers = Vec::new();
        let zoom = self.camera.zoom;

        // 可选 OBB 旋转包围盒线框叠加（上限 600 段防止 10k 场景过密）。
        let mut obb_wireframes = Vec::new();
        if self.wire_style.show_obb_wireframe {
            let pad_px = (self.wire_style.base_half_width_px * self.wire_style.width_scale
                + self.wire_style.feather_sigma_px * 2.0)
                .clamp(2.5, 24.0);
            for seg in self.wire_cache.core_segments().iter().take(600) {
                if seg.taper_and_alpha[1] <= 0.0 {
                    continue;
                }
                let a = self
                    .camera
                    .world_to_screen(Vec2::new(seg.a_pos[0], seg.a_pos[1]));
                let b = self
                    .camera
                    .world_to_screen(Vec2::new(seg.b_pos[0], seg.b_pos[1]));
                let d = b - a;
                let len = d.length();
                if len <= 0.5 {
                    continue;
                }
                let dir = d / len;
                let n = Vec2::new(-dir.y, dir.x) * pad_px;
                let a_ext = a - dir * pad_px;
                let b_ext = b + dir * pad_px;
                obb_wireframes.push([a_ext - n, b_ext - n, b_ext + n, a_ext + n]);
            }
        }

        // 报错徽章
        let mut diagnostics = Vec::new();
        for diag in self.graph.diagnostics() {
            let color = diag.color.unwrap_or(Color32::from_rgb(246, 68, 76));
            if let Some(nk) = diag.node
                && let Some(node) = self.graph.nodes.iter().find(|n| n.key == nk)
            {
                let pos = self
                    .camera
                    .world_to_screen(node.position + Vec2::new(node.size.x - 76.0, -14.0));
                diagnostics.push(DiagnosticBadgeOverlay {
                    screen_pos: pos,
                    label: diag.label.clone(),
                    color,
                });
            } else if let Some(wk) = diag.wire
                && let Some(wire) = self.graph.wires.iter().find(|w| w.key == wk && w.has_error)
                && let (Some(&a), Some(&b)) = (
                    self.node_layout.world_pin_positions().get(&wire.from_pin),
                    self.node_layout.world_pin_positions().get(&wire.to_pin),
                )
            {
                let mid = self.camera.world_to_screen((a + b) * 0.5) - Vec2::new(34.0, 12.0);
                diagnostics.push(DiagnosticBadgeOverlay {
                    screen_pos: mid,
                    label: diag.label.clone(),
                    color,
                });
            }
        }

        // 拉线预览、距离场反馈环、平板防遮挡与框选框
        let mut wire_preview = None;
        let mut pin_field_overlay = None;
        let mut tablet_finger_and_reticle = None;
        let mut magnetic_snap_ring = None;
        let mut marquee_rect = None;
        let mut marquee_crossing = false;

        if let Some(marquee) = &self.active_marquee {
            marquee_rect = Some(marquee.screen_rect(&self.camera));
            marquee_crossing = marquee.is_crossing(&self.camera);
        }

        if let Some(ActiveCanvasGesture::DraggingWire {
            source_pin,
            source_color,
            current_local,
            ..
        }) = self.active_gesture
            && let Some(&world_start) = self.node_layout.world_pin_positions().get(&source_pin)
        {
            let start_screen = self.camera.world_to_screen(world_start);
            let field = self.active_pin_field.as_ref();
            let end_screen = if self.tablet_mode {
                self.touch_kit.reticle_screen_pos.unwrap_or(current_local)
            } else if let Some(f) = field {
                self.camera.world_to_screen(f.resolved_world_tip)
            } else {
                current_local
            };
            let preview_color = field.map(|f| f.blended_color).unwrap_or(source_color);
            let valid = if self.tablet_mode {
                self.touch_kit
                    .bubble
                    .as_ref()
                    .is_none_or(|b| b.decision.is_allowed())
            } else if let Some(f) = field {
                f.repulsion_strength <= 0.1 || f.attraction_strength > 0.1
            } else {
                self.interaction
                    .hovered_pin
                    .is_none_or(|p| self.interaction.compatible_pins.contains(&p))
            };
            wire_preview = Some(WirePreviewOverlay {
                start_screen,
                end_screen,
                color: preview_color,
                valid,
                tension: self.wire_style.curve_tension,
            });
            if let Some(f) = field {
                if let Some(ap) = f.attracted_pin
                    && let Some(&wp) = self.node_layout.world_pin_positions().get(&ap)
                {
                    pin_field_overlay = Some(PinFieldOverlay {
                        screen_pos: self.camera.world_to_screen(wp),
                        radius_px: (14.0 + 10.0 * f.attraction_strength) * zoom.clamp(0.6, 1.5),
                        is_repulsion: false,
                        intensity: f.attraction_strength,
                        color: f.blended_color,
                    });
                } else if let Some(rp) = f.repelled_pin
                    && let Some(&wp) = self.node_layout.world_pin_positions().get(&rp)
                {
                    pin_field_overlay = Some(PinFieldOverlay {
                        screen_pos: self.camera.world_to_screen(wp),
                        radius_px: (self.interaction_tokens.pin_field.repulsion_range_world * zoom)
                            .clamp(12.0, 48.0),
                        is_repulsion: true,
                        intensity: f.repulsion_strength,
                        color: Color32::from_rgb(246, 68, 76),
                    });
                }
            }
            if self.tablet_mode {
                tablet_finger_and_reticle = Some((current_local, end_screen));
                magnetic_snap_ring = Some((
                    end_screen,
                    self.interaction_tokens.touch.magnetic_snap_radius_px,
                ));
            }
        }

        let text_compare = (self.page == StudioPage::TextZoomCompare).then(|| TextCompareOverlay {
            zoom: self.camera.zoom,
            active_mode: self.text_config.track_mode,
            settled_alpha8: self.text_cache.is_settled_alpha8(),
            shape_invocations: self.text_cache.shape_invocations(),
            cache_hits: self.text_cache.cache_hits(),
            dark_theme: self.dark_theme,
        });

        let page_banner = Some(if let Some(notice) = &self.last_action_notice {
            format!("⚠ {notice}")
        } else {
            match self.page {
                StudioPage::WireLab => {
                    "Wire Lab · 拖引脚磁吸/排斥 · Shift 框选 · 双击中段插 Reroute · Alt+点击/双击端点删线".into()
                }
                StudioPage::ThemeContrast => format!(
                    "Theme Contrast ({}) · 顶部切主题仅更新 WireThemeUniform（全量重建={}）",
                    if self.dark_theme { "深色" } else { "浅色" },
                    self.wire_cache.stats().full_rebuilds
                ),
                StudioPage::MultiDomain(d) => format!(
                    "多领域验证：{} · 领域无关 GraphViewModel + 96B 节点 + 32B 引脚",
                    d.label()
                ),
                StudioPage::TextZoomCompare => {
                    "文字缩放对比 · MSDF 矩阵连续缩放 vs ALPHA8 像素对齐 · 滚轮验证 <8–9px 平滑淡出".into()
                }
                StudioPage::StressNodes(n) => format!(
                    "规模压测：{n} 节点 / {} 连线 · 拖动任意节点观察 k/N 增量脏上传",
                    self.graph.wires.len()
                ),
            }
        });

        let corner_hud = Some(format!(
            "Zoom {:.2}x · Segs {}/{} · VRAM {:.1}MB · Dirty {}",
            self.camera.zoom,
            self.telemetry.core_segments,
            self.telemetry
                .unculled_core_segments
                .max(self.telemetry.core_segments),
            self.telemetry.estimated_vram_bytes as f64 / (1024.0 * 1024.0),
            self.telemetry.dirty_wires_uploaded,
        ));

        let base_wire_w = self.wire_style.base_half_width_px * 2.0 * self.wire_style.width_scale;
        let retracting_wires: Vec<RetractingWireOverlay> = self
            .retracting_wires
            .iter()
            .filter_map(|rw| {
                let pts_world = rw.trimmed_points_world();
                if pts_world.len() < 2 {
                    return None;
                }
                let points_screen: Vec<Vec2> = pts_world
                    .into_iter()
                    .map(|p| self.camera.world_to_screen(p))
                    .collect();
                let width_px = base_wire_w
                    * if rw.is_exec {
                        self.wire_style.exec_width_multiplier
                    } else {
                        1.0
                    };
                Some(RetractingWireOverlay {
                    points_screen,
                    color: rw.color,
                    width_px,
                    opacity: rw.opacity(),
                })
            })
            .collect();

        let bg = self.grid_style.background;
        let canvas_bg = Color32::from_rgba_unmultiplied(bg[0], bg[1], bg[2], bg[3]);
        let dissolve = self.dissolve_state.is_active().then(|| DissolveOverlay {
            ghosts: self.dissolve_state.ghosts().to_vec(),
            config: self.interaction_tokens.dissolve,
            camera: self.camera,
            canvas_bg,
        });

        StudioCanvasOverlay {
            dark_theme: self.dark_theme,
            node_headers,
            labels,
            diagnostics,
            obb_wireframes,
            wire_preview,
            retracting_wires,
            dissolve,
            disconnect_cursor: self.disconnect_cursor,
            marquee_rect,
            marquee_crossing,
            pin_field: pin_field_overlay,
            node_create_popup: self.node_create_popup.clone(),
            tablet_finger_and_reticle,
            magnetic_snap_ring,
            pin_bubble: self.touch_kit.bubble.clone(),
            port_picker: self.touch_kit.port_picker.clone(),
            text_compare,
            page_banner,
            corner_hud,
            gpu_error: self.last_gpu_error.clone(),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn step_autoshot_before_frame(&mut self) {
        let Some(driver) = self.autoshot.as_mut() else {
            return;
        };
        if driver.pending_capture {
            if driver.completed.load(std::sync::atomic::Ordering::Acquire) {
                driver.pending_capture = false;
                driver
                    .completed
                    .store(false, std::sync::atomic::Ordering::Release);
                driver.step += 1;
                let step = driver.step;
                driver.wait_frames = match step {
                    4 | 5 => 10,
                    _ => 5,
                };
                match step {
                    1 => {
                        // 打开 Theme Contrast 页签并切浅色 + 弹簧动效
                        self.open_or_activate_scene("theme-contrast", true);
                        self.set_theme_choice(ThemeChoice::Light);
                        self.set_motion_choice(MotionChoice::Expressive);
                        self.grid_style.pattern = GridPattern::Lines;
                    }
                    2 => {
                        // 切回深色 + 打开 Shader Material 页签 + 开启 OBB 线框
                        self.set_theme_choice(ThemeChoice::Dark);
                        self.grid_style.pattern = GridPattern::Dots;
                        self.wire_style.show_obb_wireframe = true;
                        self.wire_style.orb_tail_length = 0.65;
                        self.sync_subsystems_from_tokens();
                        self.set_checkbox_by_xml("chk-wire-obb", true);
                        self.open_or_activate_scene("domain-shader", true);
                    }
                    3 => {
                        // 关闭 OBB + 打开 Geometry Nodes 页签（右侧自动联动切至「交互」页签）
                        self.wire_style.show_obb_wireframe = false;
                        self.set_checkbox_by_xml("chk-wire-obb", false);
                        self.sync_subsystems_from_tokens();
                        self.open_or_activate_scene("domain-geometry", true);
                    }
                    4 => {
                        // 打开 Stress 2,000n 页签（右侧自动联动切至「性能」页签）+ 展开底部 Telemetry
                        self.toggle_bottom_panel();
                        self.open_or_activate_scene("stress-2000", true);
                        let pos = self.graph.nodes[0].position + Vec2::new(18.0, 12.0);
                        self.graph.on_command(GraphCommand::MoveNodes(vec![(
                            self.graph.nodes[0].key,
                            pos,
                        )]));
                    }
                    5 => {
                        // 打开 Stress 10,000n 页签
                        self.open_or_activate_scene("stress-10000", true);
                    }
                    _ => {
                        eprintln!(
                            "[AUTOSHOT DONE] bounds={:?} fps={:.1} gpu_err={:?} telemetry={}",
                            self.viewport_bounds,
                            self.fps_ema,
                            self.last_gpu_error,
                            self.telemetry.format_summary()
                        );
                        std::process::exit(if self.last_gpu_error.is_some() { 1 } else { 0 });
                    }
                }
            }
            return;
        }
        if driver.wait_frames > 0 {
            driver.wait_frames -= 1;
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn step_stress_bench_before_frame(&mut self) {
        let Some(bench) = self.stress_bench.as_mut() else {
            return;
        };
        if bench.phase == 0 && bench.frame_in_phase == 0 {
            self.open_or_activate_scene("stress-2000", true);
            return;
        }
        let phase = bench.phase;
        let f = bench.frame_in_phase;
        match phase {
            0 => {}
            1 => {
                let t = f as f32 * 0.08;
                let pan = Vec2::new(-300.0 - t.sin() * 240.0, -180.0 - t.cos() * 140.0);
                self.camera.raw_pan = pan;
                self.camera.render_pan = pan;
            }
            2 => {
                let t = f as f32 * 0.14;
                let pos = Vec2::new(t.sin() * 35.0, t.cos() * 25.0);
                self.graph.on_command(GraphCommand::MoveNodes(vec![(
                    self.graph.nodes[0].key,
                    pos,
                )]));
            }
            3 => {
                if f == 0 {
                    self.open_or_activate_scene("stress-10000", true);
                }
            }
            4 => {
                let t = f as f32 * 0.08;
                let pan = Vec2::new(-320.0 - t.sin() * 260.0, -200.0 - t.cos() * 160.0);
                self.camera.raw_pan = pan;
                self.camera.render_pan = pan;
            }
            _ => {}
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn record_stress_bench_after_frame(&mut self, raw_dt_ms: f64, cpu_frame_ms: f64) {
        let Some(bench) = self.stress_bench.as_mut() else {
            return;
        };
        bench.frame_in_phase += 1;
        if bench.frame_in_phase == StressBenchDriver::WARMUP {
            bench.phase_start = Instant::now();
            bench.frame_dts_ms.clear();
            bench.cpu_ms.clear();
        } else if bench.frame_in_phase > StressBenchDriver::WARMUP {
            bench.frame_dts_ms.push(raw_dt_ms);
            bench.cpu_ms.push(cpu_frame_ms);
        }

        if bench.frame_in_phase >= StressBenchDriver::WARMUP + StressBenchDriver::SAMPLES {
            let elapsed_s = bench.phase_start.elapsed().as_secs_f64().max(1e-6);
            let wall_fps = bench.frame_dts_ms.len() as f64 / elapsed_s;
            let p50_dt = StressBenchDriver::percentile(bench.frame_dts_ms.clone(), 0.50);
            let p95_dt = StressBenchDriver::percentile(bench.frame_dts_ms.clone(), 0.95);
            let p50_cpu = StressBenchDriver::percentile(bench.cpu_ms.clone(), 0.50);
            let p95_cpu = StressBenchDriver::percentile(bench.cpu_ms.clone(), 0.95);
            let name = StressBenchDriver::phase_name(bench.phase);
            eprintln!(
                "[BENCH {name}] wall_fps={wall_fps:.1} | frame_ms p50={p50_dt:.2} p95={p95_dt:.2} | cpu_ms p50={p50_cpu:.2} p95={p95_cpu:.2} | {}",
                self.telemetry.format_summary()
            );
            bench.phase += 1;
            bench.frame_in_phase = 0;
            bench.frame_dts_ms.clear();
            bench.cpu_ms.clear();
            if bench.phase >= 5 {
                std::process::exit(if self.last_gpu_error.is_some() { 1 } else { 0 });
            }
            if bench.phase == 2 {
                self.reset_camera_for_current_page();
            }
        }
    }
}

impl EuiApplication for GraphStudioApp {
    fn init() -> Self {
        let canvas_image_id = ExternalImageId::new();
        let system_mode = ThemeMode::Dark;
        let theme_choice = ThemeChoice::Dark;
        let motion_choice = MotionChoice::FollowSystem;
        let system_reduced_motion = eui_winit::system_prefers_reduced_motion();
        let theme = resolve_theme(
            theme_choice.resolved_mode(system_mode),
            motion_choice.resolved_preset(system_reduced_motion),
        );

        let (declarative, scene_canvases) = build_declarative_workbench(canvas_image_id, theme)
            .expect("Graph Studio 声明式 Workbench 文档必须正常构建");

        let node_style = NodeStyleTokens::dark();
        let wire_style = WireStyleTokens::dark();
        let wire_quality = WireQualityConfig::high();
        let grid_style = GridStyleTokens::dark();
        let interaction_tokens = InteractionTokens::default();
        let perf_toggles = PerfToggleConfig::default();

        let mut camera = GraphCamera::new(interaction_tokens.camera);
        camera.raw_pan = Vec2::new(80.0, 90.0);
        camera.render_pan = Vec2::new(80.0, 90.0);

        let now = Instant::now();
        let mut app = Self {
            declarative,
            scene_canvases,
            active_scene_key: "wire-lab".into(),
            page: StudioPage::WireLab,
            theme_choice,
            system_mode,
            motion_choice,
            system_reduced_motion,
            dark_theme: true,
            classic_grid_active: false,
            tablet_mode: false,
            dim_unselected: false,
            panel_visible: false,
            stress_wire_density: 2.5,
            graph: MockGraph::wire_lab(),
            camera,
            node_style,
            wire_style,
            wire_quality,
            grid_style,
            interaction_tokens,
            perf_toggles,
            text_config: ZoomTextConfig::default(),
            node_layout: NodeLayoutCache::new(),
            node_batch: NodePinGpuBatch::default(),
            interaction: NodePinInteractionState::default(),
            text_cache: ZoomDecoupledTextCache::new(),
            touch_kit: TabletWireInteraction::new(interaction_tokens.touch),
            wire_cache: WireGeometryCache::new(),
            gpu_target: GraphCanvasGpuTarget::default(),
            canvas_image_id,
            telemetry: GraphFrameTelemetry::default(),
            last_cpu_layout_ms: 0.0,
            last_text_layout_ms: 0.0,
            last_gpu_error: None,
            last_action_notice: None,
            last_telemetry_update: now,
            last_status_left: String::new(),
            last_status_right: String::new(),
            telemetry_dirty: true,
            visible_labels_count: 0,
            active_gesture: None,
            active_pin_field: None,
            node_create_popup: None,
            hovered_wire: None,
            selected_reroute: None,
            selection_state: GraphSelectionState::default(),
            active_marquee: None,
            marquee_match_mode: MarqueeMatchMode::Directional,
            marquee_include_wires: true,
            left_drag_marquee_mode: false,
            last_drag_test_note: "拖拽画布或点回弹按钮".into(),
            interaction_rev: 0,
            style_rev: 0,
            node_batch_revision: 0,
            last_batch_key: None,
            last_overlay_key: None,
            last_wire_click: None,
            last_pointer_local: None,
            retracting_wires: Vec::new(),
            dissolve_state: NodeDissolveState::new(),
            disconnect_cursor: None,
            touchpad_scrolling: false,
            touchpad_momentum: false,
            cmd_zoom_gesture_active: false,
            pending_pointer_up: false,
            wire_gpu_needs_full_upload: true,
            last_exported_json: None,
            fps_ema: 60.0,
            last_frame: now,
            elapsed_sec: 0.0,
            viewport_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            #[cfg(not(target_arch = "wasm32"))]
            autoshot: AutoshotDriver::from_env(),
            #[cfg(not(target_arch = "wasm32"))]
            stress_bench: StressBenchDriver::from_env(),
        };
        app.sync_subsystems_from_tokens();
        app.sync_nav_highlight("wire-lab", "labs");
        app.sync_titlebar_selectors();
        app.sync_ui_readouts();
        app
    }

    fn runtime(&self) -> &UiRuntime {
        self.declarative.runtime()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.declarative.runtime_mut()
    }

    fn needs_continuous_redraw(&self) -> bool {
        true
    }

    fn frame_policy(&self) -> FramePolicy {
        // 前台直接对齐 Metal/显示器 VSync（60/120 Hz），失焦后由 FrameScheduler 自动降频省电。
        FramePolicy::Max
    }

    fn update(&mut self, input: &UiInputFrame, size: Vec2) -> UiFrame {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.step_autoshot_before_frame();
            self.step_stress_bench_before_frame();
        }

        self.handle_canvas_input(input);
        self.declarative
            .runtime_mut()
            .update_with_input(size, input)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn take_screenshot_request(&mut self) -> Option<eui_winit::HostScreenshotRequest> {
        let driver = self.autoshot.as_mut()?;
        if driver.pending_capture || driver.wait_frames > 0 {
            return None;
        }
        let step_name = match driver.step {
            0 => "01_decl_wire_lab_dark.png",
            1 => "02_decl_theme_light_tabs.png",
            2 => "03_decl_shader_obb.png",
            3 => "04_decl_geometry_interaction.png",
            4 => "05_decl_stress_2000n_perf.png",
            5 => "06_decl_stress_10000n.png",
            _ => return None,
        };
        let path = driver.output_dir.join(step_name);
        let done = driver.completed.clone();
        let bounds = self.viewport_bounds;
        let telemetry_summary = self.telemetry.format_summary();
        let labels_n = self.visible_labels_count;
        let fps = self.fps_ema;
        driver.pending_capture = true;
        Some(eui_winit::HostScreenshotRequest {
            on_complete: Box::new(move |res| {
                match res {
                    Ok(shot) => {
                        if let Err(err) =
                            eui::save_rgba_png(&path, shot.width, shot.height, &shot.rgba8)
                        {
                            eprintln!("[AUTOSHOT ERR] save {step_name} failed: {err}");
                        } else {
                            eprintln!(
                                "[AUTOSHOT SAVED] {} ({}x{} @{}x) canvas_bounds=({:.0}x{:.0}) fps={:.1} labels={} {}",
                                path.display(),
                                shot.width,
                                shot.height,
                                shot.scale_factor,
                                bounds.size().x,
                                bounds.size().y,
                                fps,
                                labels_n,
                                telemetry_summary
                            );
                        }
                    }
                    Err(err) => {
                        eprintln!("[AUTOSHOT ERR] capture {step_name} failed: {err}");
                    }
                }
                done.store(true, std::sync::atomic::Ordering::Release);
            }),
        })
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let now = Instant::now();
        let raw_dt = now
            .saturating_duration_since(self.last_frame)
            .as_secs_f32()
            .max(1.0 / 1000.0);
        let dt = raw_dt.clamp(1.0 / 240.0, 0.05);
        self.last_frame = now;
        self.elapsed_sec += dt;
        let inst_fps = (1.0 / raw_dt).clamp(1.0, 240.0);
        self.fps_ema = self.fps_ema * 0.9 + inst_fps * 0.1;

        let bindings_captured = self.declarative.capture_bindings(&frame);
        let mut ui_mutated = bindings_captured | self.handle_declarative_actions(&frame);
        ui_mutated |= self.sync_from_active_view_grid_tab();

        // 读取中央 WorkbenchViewGrid 当前激活标签页的真实画布边界（零 0px 硬编码兜底）。
        if let Some(canvas_id) = self.active_canvas_widget_id()
            && let Ok(bounds) = self.declarative.runtime().scene().with_widget_bounded(
                canvas_id,
                eui::SemanticsLimits::default(),
                |w| w.bounds(),
            )
        {
            self.viewport_bounds = bounds;
        }

        if self.wire_style.orb_enabled {
            self.graph
                .advance_pulses(dt, self.wire_style.orb_speed_scale);
        }
        let vp_size = self.viewport_bounds.size();
        let bounds = self
            .camera
            .compute_pan_bounds(vp_size, self.graph.content_bounds());
        let _ = self.camera.step_bounce_back(dt, vp_size, bounds);
        let had_retracting = !self.retracting_wires.is_empty();
        self.retracting_wires.retain_mut(|rw| !rw.advance(dt));
        let reduced_motion = self
            .motion_choice
            .resolved_preset(self.system_reduced_motion)
            == eui::MotionPreset::Reduced;
        let dissolve_dirty = self
            .dissolve_state
            .advance(dt, &self.interaction_tokens.dissolve, reduced_motion);
        if had_retracting || !self.retracting_wires.is_empty() || dissolve_dirty {
            self.last_overlay_key = None;
        }

        let rev = self.graph.revision();
        let layout_t0 = Instant::now();

        // 1. 节点局部几何按修订号 O(1) 同步。
        self.node_layout
            .sync_nodes_with_revision(rev, self.graph.nodes());
        let visible_world = if vp_size.x > 1.0 && vp_size.y > 1.0 {
            self.camera.visible_world_rect(vp_size, 64.0)
        } else {
            Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
        };

        // 2. 仅当图/相机/微拉伸/交互/样式变化时重建 96B 节点与 32B 引脚 GPU 批次。
        let batch_key = NodeBatchCacheKey {
            graph_revision: rev,
            zoom_bits: self.camera.zoom.to_bits(),
            pan_x_bits: self.camera.render_pan.x.to_bits(),
            pan_y_bits: self.camera.render_pan.y.to_bits(),
            stretch_pivot_x_bits: self.camera.stretch.pivot.x.to_bits(),
            stretch_pivot_y_bits: self.camera.stretch.pivot.y.to_bits(),
            stretch_scale_x_bits: self.camera.stretch.scale.x.to_bits(),
            stretch_scale_y_bits: self.camera.stretch.scale.y.to_bits(),
            stretch_pull_x_bits: self.camera.stretch.pull.x.to_bits(),
            stretch_pull_y_bits: self.camera.stretch.pull.y.to_bits(),
            vp_w_bits: vp_size.x.to_bits(),
            vp_h_bits: vp_size.y.to_bits(),
            dark_theme: self.dark_theme,
            interaction_rev: self.interaction_rev,
            style_rev: self.style_rev,
        };
        if self.last_batch_key != Some(batch_key) {
            let mut null_slots = NullSlotWidgetBuilder;
            self.node_layout.build_gpu_batch(
                self.graph.nodes(),
                self.graph.wires(),
                self.graph.comments(),
                &NodeBatchParams {
                    camera: &self.camera,
                    visible_world,
                    dark_theme: self.dark_theme,
                    interaction: &self.interaction,
                },
                &mut null_slots,
                &mut self.node_batch,
            );
            self.last_batch_key = Some(batch_key);
            self.node_batch_revision = self.node_batch_revision.wrapping_add(1);
        }

        // 3. 自适应连线缓存与真 GPU 视口剔除同步。
        let pointer_up_now = std::mem::take(&mut self.pending_pointer_up);
        self.wire_cache.sync_with_revision(
            rev,
            self.graph.wires(),
            self.node_layout.world_pin_positions(),
            &WireSyncParams {
                visible_world,
                zoom: self.camera.zoom,
                style: &self.wire_style,
                quality: &self.wire_quality,
                pointer_up_now,
                now,
            },
        );
        if self.wire_cache.dirty_core_ranges().is_none() {
            self.wire_gpu_needs_full_upload = true;
        }
        self.last_cpu_layout_ms = layout_t0.elapsed().as_secs_f64() * 1_000.0;

        // 4. 仅当叠加状态变化时投影画布文字并推送至当前激活页签的 StudioCanvasWidget。
        let _ = self
            .text_cache
            .observe_zoom(self.camera.zoom, &self.text_config, now);
        let overlay_key = OverlayCacheKey {
            batch: batch_key,
            page: self.page,
            text_track: self.text_config.track_mode,
            text_lod_fade: self.text_config.lod_fade_enabled,
            settled_alpha8: self.text_cache.is_settled_alpha8(),
            tablet_mode: self.tablet_mode,
            has_gpu_error: self.last_gpu_error.is_some(),
            wire_full_rebuilds: self.wire_cache.stats().full_rebuilds,
            show_obb_wireframe: self.wire_style.show_obb_wireframe,
        };
        let mut canvas_overlay_changed = false;
        if self.last_overlay_key != Some(overlay_key) {
            let text_t0 = Instant::now();
            let labels = self.text_cache.project_visible_labels(
                self.graph.nodes(),
                self.graph.comments(),
                &TextProjectParams {
                    camera: &self.camera,
                    visible_world,
                    dark_theme: self.dark_theme,
                    config: &self.text_config,
                    now,
                },
            );
            self.last_text_layout_ms = text_t0.elapsed().as_secs_f64() * 1_000.0;
            self.visible_labels_count = labels.len();

            let overlay = self.build_canvas_overlay(visible_world, labels);
            if let Some(canvas_id) = self.active_canvas_widget_id() {
                let _ = self
                    .declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(canvas_id, |w| {
                        if let Some(cw) = w.as_any_mut().downcast_mut::<StudioCanvasWidget>() {
                            canvas_overlay_changed = cw.set_overlay(overlay);
                        }
                    });
            }
            self.last_overlay_key = Some(overlay_key);
        } else {
            self.last_text_layout_ms = 0.0;
        }

        // 5. 节流刷新底部 WorkbenchBottomBar 与 Telemetry 面板绑定。
        let status_changed = self.update_telemetry_status_if_needed(now);

        let output = if ui_mutated || status_changed || canvas_overlay_changed {
            let (base, overlay_mesh) = self.declarative.runtime_mut().render_split(size);
            FrameOutput::with_overlay(base, overlay_mesh, true)
        } else {
            FrameOutput::with_overlay(frame.mesh, frame.overlay_mesh, frame.mesh_changed)
        };

        #[cfg(not(target_arch = "wasm32"))]
        if self.stress_bench.is_some() {
            let cpu_ms = now.elapsed().as_secs_f64() * 1_000.0;
            self.record_stress_bench_after_frame(raw_dt as f64 * 1_000.0, cpu_ms);
        }

        output
    }

    fn encode_gpu_frame(&mut self, frame: &mut UiGpuFrame<'_>) {
        let vp_size = self.viewport_bounds.size();
        if vp_size.x <= 1.0 || vp_size.y <= 1.0 {
            return;
        }
        let upload_start = Instant::now();
        let camera_uniform = self.camera.to_gpu_uniform(vp_size, frame.scale_factor);
        let grid_uniform = self.grid_style.to_uniform(
            Vec2::ZERO,
            vp_size,
            self.camera.view_origin_world(),
            self.camera.zoom,
            frame.scale_factor,
            false,
        );
        let wire_theme = self.wire_style.to_uniform(self.elapsed_sec);

        let dirty_wire_ranges = if self.wire_gpu_needs_full_upload {
            None
        } else {
            self.wire_cache.dirty_core_ranges()
        };
        let draw_data = GraphCanvasDrawData {
            bounds: self.viewport_bounds,
            scale_factor: frame.scale_factor,
            time_sec: self.elapsed_sec,
            camera: camera_uniform,
            grid: grid_uniform,
            wire_theme,
            core_wire_segments: self.wire_cache.core_segments(),
            dirty_wire_ranges,
            orb_wire_segments: self.wire_cache.orb_segments(),
            comment_surfaces: &self.node_batch.comment_surfaces,
            node_surfaces: &self.node_batch.node_surfaces,
            node_depths: &self.node_batch.node_depths,
            pins: &self.node_batch.pins,
            static_batch_revision: Some(self.node_batch_revision),
            elastic_pull: [self.camera.stretch.pull.x, self.camera.stretch.pull.y],
            elastic_tint_weight: if self.camera.config.elastic_tint_enabled {
                self.camera.config.elastic_tint_weight.clamp(0.0, 1.0)
            } else {
                0.0
            },
            elastic_tint_slope: self.camera.config.elastic_tint_slope.clamp(0.5, 6.0),
            elastic_tint_outer_rgb: self.camera.config.elastic_tint_outer_color,
            elastic_tint_inner_rgb: self.camera.config.elastic_tint_inner_color,
        };

        match self.gpu_target.encode(
            frame.context,
            frame.encoder,
            frame.images,
            self.canvas_image_id,
            &draw_data,
        ) {
            Ok(gpu_stats) => {
                self.wire_gpu_needs_full_upload = false;
                if self.last_gpu_error.take().is_some() {
                    self.telemetry_dirty = true;
                }
                let upload_us = upload_start.elapsed().as_secs_f64() * 1_000_000.0;
                let phys_w = (vp_size.x * frame.scale_factor.max(1.0)).ceil().max(1.0) as u32;
                let phys_h = (vp_size.y * frame.scale_factor.max(1.0)).ceil().max(1.0) as u32;
                let prev_total = self.telemetry.total_wires;
                let prev_dirty = self.telemetry.dirty_wires_uploaded;
                let prev_dc = self.telemetry.draw_calls;
                self.telemetry = GraphFrameTelemetry::from_stats(
                    self.wire_cache.stats(),
                    gpu_stats,
                    upload_us,
                    self.node_batch.mounted_slot_widgets,
                    self.fps_ema,
                )
                .with_extended_metrics(
                    self.last_cpu_layout_ms,
                    self.last_text_layout_ms,
                    (phys_w, phys_h),
                );
                if self.telemetry.total_wires != prev_total
                    || self.telemetry.dirty_wires_uploaded != prev_dirty
                    || self.telemetry.draw_calls != prev_dc
                {
                    self.telemetry_dirty = true;
                }
            }
            Err(err) => {
                log::error!("GraphCanvasGpuTarget::encode 失败: {err}");
                eprintln!("[graph_studio] GPU 编码错误: {err}");
                self.last_gpu_error = Some(err);
                self.telemetry_dirty = true;
            }
        }
    }
}

pub fn run() -> anyhow::Result<()> {
    run_app::<GraphStudioApp>(
        WindowSpec::new("Graph Studio — 声明式 Workbench 节点图实验室", (1520, 940))
            .with_min_size(1024, 660)
            .with_title_bar_overlay(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use graph_canvas::GraphCommand;

    #[test]
    fn declarative_workbench_has_titlebar_bottombar_viewgrid_and_sidebars() {
        let mut app = GraphStudioApp::init();
        // 核验声明式关键部件全部存在
        assert!(app.id("graph-workbench").is_some(), "必须存在 Workbench");
        assert!(
            app.id("theme-selector").is_some(),
            "TitleBar 右侧必须存在 Theme 分段器"
        );
        assert!(
            app.id("motion-selector").is_some(),
            "TitleBar 右侧必须存在 Motion 分段器"
        );
        assert!(
            app.id("nav-collapse").is_some(),
            "PrimarySideBar 必须存在导航 Collapse"
        );
        assert!(
            app.id("scene-view-grid").is_some(),
            "EditorArea 必须存在 WorkbenchViewGrid"
        );
        assert!(
            app.id("secondary-sidebar-host").is_some(),
            "SecondarySideBar 必须存在属性面板 SideBarHost"
        );
        assert!(
            app.id("status-left-label").is_some(),
            "BottomBar 必须存在状态栏"
        );

        // 验证宽窗与窄窗下中央画布视口均不退化为 0px
        for window_size in [Vec2::new(1520.0, 940.0), Vec2::new(1080.0, 680.0)] {
            let input = UiInputFrame::default();
            let frame = app.update(&input, window_size);
            let _ = app.process_frame(frame, window_size);

            let bounds = app.viewport_bounds();
            assert!(
                bounds.size().x >= 420.0,
                "中央 ViewGrid 画布宽度必须正常分配，window={window_size:?}, got={:?}",
                bounds.size()
            );
            assert!(
                bounds.size().y >= 540.0,
                "中央 ViewGrid 画布高度必须正常分配（不能为 0px），window={window_size:?}, got={:?}",
                bounds.size()
            );
            assert!(app.visible_labels_count > 0);
        }
    }

    #[test]
    fn cross_panel_linkage_syncs_left_nav_center_viewgrid_and_right_inspector() {
        let mut app = GraphStudioApp::init();
        let size = Vec2::new(1520.0, 940.0);
        let input = UiInputFrame::default();
        let f = app.update(&input, size);
        let _ = app.process_frame(f, size);

        // 1. 左栏导航点击打开 Stress 2,000n -> 中央 ViewGrid 新开并激活页签，右栏联动切至「性能」
        app.open_or_activate_scene("stress-2000", true);
        let f2 = app.update(&input, size);
        let _ = app.process_frame(f2, size);
        assert_eq!(app.active_scene_key(), "stress-2000");
        assert_eq!(app.graph.nodes.len(), 2_000);

        let grid_id = app.id("scene-view-grid").expect("scene-view-grid");
        let open_views: Vec<String> = app
            .runtime()
            .scene()
            .with_widget_bounded(grid_id, eui::SemanticsLimits::default(), |w| {
                w.as_any()
                    .downcast_ref::<WorkbenchViewGrid>()
                    .and_then(|g| g.group_view_keys("main"))
                    .unwrap_or_default()
            })
            .expect("read ViewGrid views");
        assert!(open_views.contains(&"wire-lab".to_owned()));
        assert!(open_views.contains(&"stress-2000".to_owned()));

        // 2. 在中央 ViewGrid 手动切回 wire-lab 页签 -> 反向联动左栏与底层图数据
        let _ = app.runtime_mut().scene_mut().with_widget_mut(grid_id, |w| {
            if let Some(g) = w.as_any_mut().downcast_mut::<WorkbenchViewGrid>() {
                assert!(g.set_active_view("main", "wire-lab"));
            }
        });
        let f3 = app.update(&input, size);
        let _ = app.process_frame(f3, size);
        assert_eq!(app.active_scene_key(), "wire-lab");
        assert_eq!(app.page, StudioPage::WireLab);

        // 3. 顶部 TitleBar 切 Theme 与 Motion 正常联动
        app.set_theme_choice(ThemeChoice::Light);
        app.set_motion_choice(MotionChoice::Expressive);
        assert!(!app.dark_theme);
        assert_eq!(app.motion_choice(), MotionChoice::Expressive);
    }

    #[test]
    fn nav_collapse_groups_cover_labs_domains_stress_and_quick_tests() {
        let mut app = GraphStudioApp::init();
        let size = Vec2::new(1520.0, 940.0);
        let frame = app.update(&UiInputFrame::default(), size);
        let _ = app.process_frame(frame, size);
        let col_id = app.id("nav-collapse").expect("nav-collapse");
        let keys: Vec<String> = app
            .runtime()
            .scene()
            .with_widget_bounded(col_id, eui::SemanticsLimits::default(), |w| {
                w.as_any()
                    .downcast_ref::<Collapse>()
                    .expect("Collapse")
                    .items()
                    .iter()
                    .map(|i| i.key().to_owned())
                    .collect()
            })
            .expect("读取导航 Collapse 分组");
        assert_eq!(keys, vec!["labs", "domains", "stress", "quick-tests"]);
    }

    #[test]
    fn preset_export_and_import_restores_all_studio_tokens() {
        let mut app = GraphStudioApp::init();
        app.wire_style.orb_tail_length = 0.78;
        app.wire_style.orb_speed_scale = 2.1;
        app.perf_toggles.early_z_enabled = false;
        app.interaction_tokens.pin_field.repulsion_enabled = false;
        app.sync_subsystems_from_tokens();

        let exported_json = app.export_current_preset().expect("导出预设 JSON");
        app.wire_style.orb_tail_length = 0.12;
        app.perf_toggles.early_z_enabled = true;
        app.interaction_tokens.pin_field.repulsion_enabled = true;

        let parsed = StudioPreset::from_json(&exported_json).expect("反序列化预设 JSON");
        app.apply_preset(parsed);
        assert!((app.wire_style.orb_tail_length - 0.78).abs() < 1.0e-5);
        assert!((app.wire_style.orb_speed_scale - 2.1).abs() < 1.0e-5);
        assert!(!app.perf_toggles.early_z_enabled);
        assert!(!app.interaction_tokens.pin_field.repulsion_enabled);
    }

    #[test]
    fn theme_switch_requires_zero_wire_buffer_rebuilds() {
        let graph = MockGraph::wire_lab();
        let pins = graph.compute_pin_positions();
        let mut cache = WireGeometryCache::new();
        let quality = WireQualityConfig::high();
        let visible = Rect::from_min_max(Vec2::new(-200.0, -200.0), Vec2::new(1400.0, 900.0));
        let now = Instant::now();

        let dark = WireStyleTokens::dark();
        cache.sync(
            graph.wires(),
            &pins,
            &WireSyncParams {
                visible_world: visible,
                zoom: 1.0,
                style: &dark,
                quality: &quality,
                pointer_up_now: false,
                now,
            },
        );
        assert_eq!(cache.stats().full_rebuilds, 1);

        let mut light = WireStyleTokens::light();
        light.base_half_width_px = dark.base_half_width_px;
        cache.sync(
            graph.wires(),
            &pins,
            &WireSyncParams {
                visible_world: visible,
                zoom: 1.0,
                style: &light,
                quality: &quality,
                pointer_up_now: false,
                now,
            },
        );
        assert_eq!(cache.stats().full_rebuilds, 1);
        assert_eq!(cache.stats().dirty_wires, 0);
    }

    #[test]
    fn stress_benchmarks_200_to_10000_nodes_and_ab_toggles() {
        let style = WireStyleTokens::dark();
        let quality_on = WireQualityConfig::high();
        let visible = Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(1440.0, 900.0));

        for &nodes in &[200usize, 500, 1_000, 2_000, 5_000, 10_000] {
            let mut graph = MockGraph::stress_benchmark_nodes(nodes, 2.5);
            let mut layout = NodeLayoutCache::new();
            let mut cache = WireGeometryCache::new();
            let mut batch = NodePinGpuBatch::default();
            let cam = GraphCamera::default();
            let mut slots = NullSlotWidgetBuilder;
            let interaction = NodePinInteractionState::default();

            layout.sync_nodes_with_revision(graph.revision(), graph.nodes());
            cache.sync_with_revision(
                graph.revision(),
                graph.wires(),
                layout.world_pin_positions(),
                &WireSyncParams {
                    visible_world: visible,
                    zoom: cam.zoom,
                    style: &style,
                    quality: &quality_on,
                    pointer_up_now: false,
                    now: Instant::now(),
                },
            );
            layout.build_gpu_batch(
                graph.nodes(),
                graph.wires(),
                graph.comments(),
                &NodeBatchParams {
                    camera: &cam,
                    visible_world: visible,
                    dark_theme: true,
                    interaction: &interaction,
                },
                &mut slots,
                &mut batch,
            );
            let s = cache.stats();

            let moved_pos = graph.nodes[0].position + Vec2::new(6.0, 4.0);
            graph.on_command(GraphCommand::MoveNodes(vec![(
                graph.nodes[0].key,
                moved_pos,
            )]));
            layout.sync_nodes_with_revision(graph.revision(), graph.nodes());
            cache.sync_with_revision(
                graph.revision(),
                graph.wires(),
                layout.world_pin_positions(),
                &WireSyncParams {
                    visible_world: visible,
                    zoom: cam.zoom,
                    style: &style,
                    quality: &quality_on,
                    pointer_up_now: false,
                    now: Instant::now(),
                },
            );
            assert_eq!(graph.nodes.len(), nodes);
            assert!(cache.stats().dirty_wires <= 6);
            assert!(s.core_segments <= s.unculled_core_segments);
        }
    }

    #[test]
    fn reroute_point_can_be_dragged_with_left_mouse_button() {
        let mut app = GraphStudioApp::init();
        let size = Vec2::new(1520.0, 940.0);
        let f0 = app.update(&UiInputFrame::default(), size);
        let _ = app.process_frame(f0, size);

        // Wire #4 in wire_lab already has RerouteKey(1) at (575.0, 110.0).
        let rr_initial = app
            .graph
            .wires
            .iter()
            .find(|w| w.key == WireKey(4))
            .and_then(|w| w.reroutes.first())
            .expect("wire 4 reroute")
            .position;
        let rr_abs = app.viewport_bounds.min + app.camera.world_to_screen(rr_initial);
        let target_abs = rr_abs + Vec2::new(64.0, -48.0);

        let mut collector = input::UiInputCollector::default();
        collector.pointer_moved(rr_abs);
        collector.primary_pressed();
        collector.pointer_moved(target_abs);
        collector.primary_released();
        let frame_in = collector.next_frame_with_delta(Some(target_abs), 1.0 / 60.0);

        let f1 = app.update(&frame_in, size);
        let _ = app.process_frame(f1, size);

        let rr_after = app
            .graph
            .wires
            .iter()
            .find(|w| w.key == WireKey(4))
            .and_then(|w| w.reroutes.first())
            .expect("wire 4 reroute after drag")
            .position;
        assert!(
            (rr_after - rr_initial).length() > 30.0,
            "left-dragging reroute dot must move it: before={rr_initial:?}, after={rr_after:?}"
        );
    }

    #[test]
    fn interact_test_sidebar_and_selection_modes_work() {
        let mut app = GraphStudioApp::init();
        assert!(app.id("btn-spawn-large-node").is_some());
        assert!(app.id("btn-spawn-pin-pair").is_some());
        assert!(app.id("btn-insert-reroute").is_some());
        assert!(app.id("btn-marquee-mode").is_some());

        let size = Vec2::new(1520.0, 940.0);
        let f0 = app.update(&UiInputFrame::default(), size);
        let _ = app.process_frame(f0, size);

        // Spawn large node and verify size & pin count.
        let large_key = app.graph.spawn_large_node(Vec2::new(120.0, 120.0));
        let large = app
            .graph
            .nodes
            .iter()
            .find(|n| n.key == large_key)
            .expect("large node");
        assert_eq!(large.size, Vec2::new(360.0, 280.0));
        assert_eq!(large.inputs.len(), 6);
        assert_eq!(large.outputs.len(), 6);

        // Test left-drag marquee in Directional (L->R Contain, R->L Crossing) and explicit modes.
        app.set_left_drag_marquee_mode(true);
        app.set_marquee_match_mode(MarqueeMatchMode::Directional);
        let p0 = app.viewport_bounds.min + app.camera.world_to_screen(Vec2::new(100.0, 100.0));
        let p1 = app.viewport_bounds.min + app.camera.world_to_screen(Vec2::new(260.0, 260.0));
        let mut collector = input::UiInputCollector::default();
        collector.pointer_moved(p0);
        collector.primary_pressed();
        collector.pointer_moved(p1);
        collector.primary_released();
        let frame_in = collector.next_frame_with_delta(Some(p1), 1.0 / 60.0);
        let f1 = app.update(&frame_in, size);
        let _ = app.process_frame(f1, size);
        // Left-to-right Directional (Contain) must NOT select the 360x280 large node when marquee only covers 160x160.
        assert!(
            !app.graph
                .nodes
                .iter()
                .any(|n| n.key == large_key && n.selected),
            "Left-to-right Contain marquee must not select partially covered large node"
        );

        // Right-to-left Directional (Crossing) starting from blank canvas to the right -> must select large node!
        let p_blank_right =
            app.viewport_bounds.min + app.camera.world_to_screen(Vec2::new(500.0, 260.0));
        let mut collector_cross = input::UiInputCollector::default();
        collector_cross.pointer_moved(p_blank_right);
        collector_cross.primary_pressed();
        collector_cross.pointer_moved(p0);
        collector_cross.primary_released();
        let frame_cross = collector_cross.next_frame_with_delta(Some(p0), 1.0 / 60.0);
        let f_cross = app.update(&frame_cross, size);
        let _ = app.process_frame(f_cross, size);
        assert!(
            app.graph
                .nodes
                .iter()
                .any(|n| n.key == large_key && n.selected),
            "Right-to-left Crossing marquee must select partially covered large node"
        );

        // Ctrl/Cmd marquee from blank canvas subtracts selected node without adding unselected ones.
        let mut collector_sub = input::UiInputCollector::default();
        collector_sub.modifiers_input(input::UiModifiers {
            control: true,
            ..Default::default()
        });
        collector_sub.pointer_moved(p_blank_right);
        collector_sub.primary_pressed();
        collector_sub.pointer_moved(p0);
        collector_sub.primary_released();
        let frame_sub = collector_sub.next_frame_with_delta(Some(p0), 1.0 / 60.0);
        let f_sub = app.update(&frame_sub, size);
        let _ = app.process_frame(f_sub, size);
        assert!(
            !app.graph
                .nodes
                .iter()
                .any(|n| n.key == large_key && n.selected),
            "Ctrl/Cmd marquee must subtract hit selected node"
        );

        // Force-marquee (Shift + Ctrl) starting INSIDE large_key (p1) dragging right-to-left to p0 -> selects large_key!
        let mut collector_force = input::UiInputCollector::default();
        collector_force.modifiers_input(input::UiModifiers {
            shift: true,
            control: true,
            ..Default::default()
        });
        collector_force.pointer_moved(p1);
        collector_force.primary_pressed();
        collector_force.pointer_moved(p0);
        let frame_force_mid = collector_force.next_frame_with_delta(Some(p0), 1.0 / 60.0);
        let f_force_mid = app.update(&frame_force_mid, size);
        let _ = app.process_frame(f_force_mid, size);
        assert!(
            app.active_marquee.is_some(),
            "Force-marquee must start inside a node"
        );
        assert!(
            app.interaction
                .marquee_preview_nodes
                .as_ref()
                .is_some_and(|s| s.contains(&large_key)),
            "Live marquee preview must highlight hit node before release"
        );
        assert!(
            !app.graph
                .nodes
                .iter()
                .any(|n| n.key == large_key && n.selected),
            "Live preview must not mutate authoritative selection before release"
        );

        // Escape cancels live marquee without mutating authoritative selection.
        collector_force.key_input(UiInputKey::Escape, true, false);
        collector_force.primary_released();
        let frame_esc = collector_force.next_frame_with_delta(Some(p0), 1.0 / 60.0);
        let f_esc = app.update(&frame_esc, size);
        let _ = app.process_frame(f_esc, size);
        assert!(app.active_marquee.is_none());
        assert!(app.interaction.marquee_preview_nodes.is_none());
        assert!(!app.graph.nodes.iter().any(|n| n.key == large_key && n.selected));

        // Explicit Intersect mode on left-to-right drag -> also selects large node.
        app.set_marquee_match_mode(MarqueeMatchMode::Intersect);
        let mut collector2 = input::UiInputCollector::default();
        collector2.pointer_moved(p0);
        collector2.primary_pressed();
        collector2.pointer_moved(p1);
        collector2.primary_released();
        let frame_in2 = collector2.next_frame_with_delta(Some(p1), 1.0 / 60.0);
        let f2 = app.update(&frame_in2, size);
        let _ = app.process_frame(f2, size);
        assert!(
            app.graph
                .nodes
                .iter()
                .any(|n| n.key == large_key && n.selected),
            "Intersect marquee must select partially covered large node"
        );
    }

    #[test]
    fn touchpad_scroll_without_started_defaults_to_discrete_and_batch_key_tracks_stretch() {
        let mut app = GraphStudioApp::init();
        let size = Vec2::new(1520.0, 940.0);
        let f0 = app.update(&UiInputFrame::default(), size);
        let _ = app.process_frame(f0, size);

        // 1. 将相机放在合法包围盒中心，验证无 Started 阶段的 TouchpadScroll 必须默认走 Discrete
        //    而非 Momentum，且界内严格 1:1 跟手、零残余速度、零漂移。
        let vp_size = app.viewport_bounds.size();
        let (min_b, max_b) = app
            .camera
            .compute_pan_bounds(vp_size, app.graph.content_bounds())
            .expect("WireLab 必须存在合法平移包围盒");
        let mid_pan = (min_b + max_b) * 0.5;
        app.camera.raw_pan = mid_pan;
        app.camera.render_pan = mid_pan;
        app.camera.pan_velocity = Vec2::ZERO;
        let step_delta = Vec2::new(
            ((max_b.x - min_b.x) * 0.25).min(24.0),
            ((max_b.y - min_b.y) * 0.25).min(16.0),
        );

        let canvas_center = app.viewport_bounds.min + vp_size * 0.5;
        let pan_before = app.camera.render_pan;
        let mut collector = input::UiInputCollector::default();
        collector.pointer_moved(canvas_center);
        collector.touchpad_scroll(step_delta);
        let frame_in = collector.next_frame_with_delta(Some(canvas_center), 1.0 / 60.0);
        let f1 = app.update(&frame_in, size);
        let _ = app.process_frame(f1, size);

        assert!(
            !app.camera.os_momentum_active,
            "无 Started 阶段的滚动必须走 Discrete，不得标记 os_momentum_active"
        );
        assert_eq!(
            app.camera.pan_velocity,
            Vec2::ZERO,
            "Discrete 滚动界内必须零残余速度"
        );
        assert_eq!(
            app.camera.render_pan,
            pan_before - step_delta,
            "Discrete 滚动界内必须按自然滚动方向 1:1 跟手"
        );

        // 2. 在 render_pan/zoom/rev 完全不变的前提下仅变更 camera.stretch，
        //    验证 NodeBatchCacheKey 必失效并递增 node_batch_revision。
        app.camera.gesture_active = true;
        let f2a = app.update(&UiInputFrame::default(), size);
        let _ = app.process_frame(f2a, size);
        let rev_before = app.node_batch_revision;
        app.camera.stretch = graph_canvas::CanvasStretchTransform {
            pivot: Vec2::new(0.0, 0.0),
            scale: Vec2::new(1.18, 1.0),
            pull: Vec2::new(0.18, 0.0),
            viewport_size: vp_size,
        };
        let f2b = app.update(&UiInputFrame::default(), size);
        let _ = app.process_frame(f2b, size);
        assert!(
            app.node_batch_revision > rev_before,
            "stretch 变更必须触发 NodeBatchCacheKey 失效并重建节点/引脚批次"
        );
    }

    fn make_pointer_event(
        kind: UiInputEventKind,
        abs_pos: Vec2,
        alt: bool,
    ) -> UiInputFrame {
        let mut collector = input::UiInputCollector::default();
        collector.pointer_moved(abs_pos);
        let mut mods = input::UiModifiers::default();
        mods.alt = alt;
        collector.modifiers_input(mods);
        if let UiInputEventKind::PointerButton {
            button,
            pressed,
        } = kind
        {
            collector.pointer_button(button, pressed, false);
        }
        collector.next_frame_with_delta(Some(abs_pos), 1.0 / 60.0)
    }

    fn sync_app_for_wire_tests(app: &mut GraphStudioApp, size: Vec2) {
        let f = app.update(&UiInputFrame::default(), size);
        let _ = app.process_frame(f, size);
    }

    #[test]
    fn alt_click_pin_disconnects_all_wires_and_drag_away_cancels() {
        let mut app = GraphStudioApp::init();
        let size = Vec2::new(1280.0, 820.0);
        sync_app_for_wire_tests(&mut app, size);
        let bounds_min = app.viewport_bounds.min;
        // PinKey(12) on Node 1 has 2 outgoing wires (WireKey(2) and WireKey(7)).
        let pin = PinKey(12);
        let pin_world = *app.node_layout.world_pin_positions().get(&pin).unwrap();
        let pin_abs = bounds_min + app.camera.world_to_screen(pin_world);
        let initial_wires = app.graph.wires.len();

        // 1. Alt+press on pin, drag far away, release -> must cancel without deleting.
        let press = make_pointer_event(
            UiInputEventKind::PointerButton {
                button: UiPointerButton::Primary,
                pressed: true,
            },
            pin_abs,
            true,
        );
        app.handle_canvas_input(&press);
        let far_abs = pin_abs + Vec2::new(160.0, 120.0);
        let release_far = make_pointer_event(
            UiInputEventKind::PointerButton {
                button: UiPointerButton::Primary,
                pressed: false,
            },
            far_abs,
            true,
        );
        app.handle_canvas_input(&release_far);
        assert_eq!(app.graph.wires.len(), initial_wires);
        assert!(app.retracting_wires.is_empty());

        // 2. Alt+press and release on pin -> disconnects both wires & spawns 2 retracting anims.
        app.handle_canvas_input(&press);
        let release_same = make_pointer_event(
            UiInputEventKind::PointerButton {
                button: UiPointerButton::Primary,
                pressed: false,
            },
            pin_abs,
            true,
        );
        app.handle_canvas_input(&release_same);
        assert_eq!(app.graph.wires.len(), initial_wires - 2);
        assert_eq!(app.retracting_wires.len(), 2);
        assert!(app.retracting_wires.iter().all(|rw| rw.retract_from_start));
        let pin_connected = app
            .graph
            .nodes
            .iter()
            .flat_map(|n| n.outputs.iter())
            .find(|p| p.key == pin)
            .unwrap()
            .connected;
        assert!(!pin_connected, "断开引脚后 connected 标志必须刷新为 false");
    }

    #[test]
    fn alt_click_wire_disconnects_and_drag_away_cancels() {
        let mut app = GraphStudioApp::init();
        let size = Vec2::new(1280.0, 820.0);
        sync_app_for_wire_tests(&mut app, size);
        let bounds_min = app.viewport_bounds.min;
        let wire = WireKey(2);
        let poly = app.wire_cache.wire_polyline_world(wire).unwrap();
        let mid_world = poly[poly.len() / 2];
        let mid_abs = bounds_min + app.camera.world_to_screen(mid_world);
        let initial_wires = app.graph.wires.len();

        // Alt+press on wire, release far away -> canceled.
        let press = make_pointer_event(
            UiInputEventKind::PointerButton {
                button: UiPointerButton::Primary,
                pressed: true,
            },
            mid_abs,
            true,
        );
        app.handle_canvas_input(&press);
        let release_far = make_pointer_event(
            UiInputEventKind::PointerButton {
                button: UiPointerButton::Primary,
                pressed: false,
            },
            mid_abs + Vec2::new(0.0, 140.0),
            true,
        );
        app.handle_canvas_input(&release_far);
        assert_eq!(app.graph.wires.len(), initial_wires);

        // Alt+press and release on same wire -> disconnected + retracting animation spawned.
        app.handle_canvas_input(&press);
        let release_same = make_pointer_event(
            UiInputEventKind::PointerButton {
                button: UiPointerButton::Primary,
                pressed: false,
            },
            mid_abs,
            true,
        );
        app.handle_canvas_input(&release_same);
        assert_eq!(app.graph.wires.len(), initial_wires - 1);
        assert!(!app.graph.wires.iter().any(|w| w.key == wire));
        assert_eq!(app.retracting_wires.len(), 1);
    }

    #[test]
    fn double_click_near_endpoint_deletes_wire_while_middle_inserts_reroute() {
        let mut app = GraphStudioApp::init();
        let size = Vec2::new(1280.0, 820.0);
        sync_app_for_wire_tests(&mut app, size);
        let bounds_min = app.viewport_bounds.min;

        // 1. Double-click near middle of WireKey(2) -> inserts a Reroute anchor.
        let poly2 = app.wire_cache.wire_polyline_world(WireKey(2)).unwrap();
        let mid_world = poly2[poly2.len() / 2];
        let mid_abs = bounds_min + app.camera.world_to_screen(mid_world);
        let click_mid = make_pointer_event(
            UiInputEventKind::PointerButton {
                button: UiPointerButton::Primary,
                pressed: true,
            },
            mid_abs,
            false,
        );
        app.handle_canvas_input(&click_mid);
        app.handle_canvas_input(&click_mid);
        let reroutes_after = app
            .graph
            .wires
            .iter()
            .find(|w| w.key == WireKey(2))
            .map(|w| w.reroutes.len())
            .unwrap_or(0);
        assert_eq!(reroutes_after, 1, "双击连线中段必须插入 Reroute 锚点");

        // 2. Double-click near start endpoint of WireKey(3) -> deletes wire & spawns retracting anim.
        let poly3 = app.wire_cache.wire_polyline_world(WireKey(3)).unwrap();
        let near_start_world = poly3[1]; // right next to start pin, within 38.5*zoom px
        let near_start_abs = bounds_min + app.camera.world_to_screen(near_start_world);
        let click_end = make_pointer_event(
            UiInputEventKind::PointerButton {
                button: UiPointerButton::Primary,
                pressed: true,
            },
            near_start_abs,
            false,
        );
        app.handle_canvas_input(&click_end);
        app.handle_canvas_input(&click_end);
        assert!(
            !app.graph.wires.iter().any(|w| w.key == WireKey(3)),
            "双击连线端点附近必须断开该连线"
        );
        assert_eq!(app.retracting_wires.len(), 1);
        assert!(app.retracting_wires[0].retract_from_start);
    }

    #[test]
    fn delete_key_and_reduced_motion_respect_retracting_wire_rules() {
        let mut app = GraphStudioApp::init();
        let size = Vec2::new(1280.0, 820.0);
        sync_app_for_wire_tests(&mut app, size);

        // Select WireKey(2) only and press Delete -> deletes wire + spawns retracting anim.
        app.graph.on_command(GraphCommand::Select {
            nodes: Vec::new(),
            wires: vec![WireKey(2)],
        });
        let mut collector = input::UiInputCollector::default();
        collector.key_input(UiInputKey::Delete, true, false);
        let del_frame = collector.next_frame_with_delta(None, 1.0 / 60.0);
        app.handle_canvas_input(&del_frame);
        assert!(!app.graph.wires.iter().any(|w| w.key == WireKey(2)));
        assert_eq!(app.retracting_wires.len(), 1);

        // Switch to Reduced motion and delete WireKey(3) -> deletes wire with 0 new anims.
        app.retracting_wires.clear();
        app.motion_choice = MotionChoice::Reduced;
        app.graph.on_command(GraphCommand::Select {
            nodes: Vec::new(),
            wires: vec![WireKey(3)],
        });
        app.handle_canvas_input(&del_frame);
        assert!(!app.graph.wires.iter().any(|w| w.key == WireKey(3)));
        assert!(
            app.retracting_wires.is_empty(),
            "Reduced 动态模式下断线不应生成回缩动画"
        );
    }

    #[test]
    fn delete_node_spawns_dissolve_and_retracting_wires_respecting_toggle() {
        let mut app = GraphStudioApp::init();
        let size = Vec2::new(1280.0, 820.0);
        sync_app_for_wire_tests(&mut app, size);

        assert!(
            app.interaction_tokens.dissolve.enabled,
            "删除特效开关默认必须为开启"
        );
        assert!(
            app.id("chk-delete-effect").is_some(),
            "属性面板必须存在 chk-delete-effect 开关"
        );

        let mut collector = input::UiInputCollector::default();
        collector.key_input(UiInputKey::Delete, true, false);
        let del_frame = collector.next_frame_with_delta(None, 1.0 / 60.0);

        // 1. 默认开启时删除已选节点：生成节点消散残影与关联连线回缩动画。
        let first_node = app.graph.nodes[0].key;
        app.graph.on_command(GraphCommand::Select {
            nodes: vec![first_node],
            wires: Vec::new(),
        });
        app.handle_canvas_input(&del_frame);
        assert!(!app.graph.nodes.iter().any(|n| n.key == first_node));
        assert!(app.dissolve_state.is_active(), "删除节点必须生成消散残影");
        assert!(!app.retracting_wires.is_empty(), "删除节点必须触发关联连线回缩");

        // 2. 通过 chk-delete-effect 关闭开关：立即清空活跃特效，且后续删除不再生成特效。
        let chk_id = app.id("chk-delete-effect").expect("chk-delete-effect");
        let mut frame = app.update(&UiInputFrame::default(), size);
        frame.actions.push(
            eui::UiAction::new(chk_id, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Bool(false)),
        );
        assert!(app.handle_declarative_actions(&frame));
        assert!(!app.interaction_tokens.dissolve.enabled);
        assert!(!app.dissolve_state.is_active());
        assert!(app.retracting_wires.is_empty());

        let second_node = app.graph.nodes[0].key;
        app.graph.on_command(GraphCommand::Select {
            nodes: vec![second_node],
            wires: Vec::new(),
        });
        app.handle_canvas_input(&del_frame);
        assert!(!app.graph.nodes.iter().any(|n| n.key == second_node));
        assert!(
            !app.dissolve_state.is_active(),
            "关闭删除特效后删除节点不应生成消散残影"
        );
        assert!(
            app.retracting_wires.is_empty(),
            "关闭删除特效后删除节点不应触发连线回缩"
        );
    }

    #[test]
    fn cmd_touchpad_scroll_and_wheel_zoom_around_cursor() {
        let mut app = GraphStudioApp::init();
        let size = Vec2::new(1520.0, 940.0);
        let f0 = app.update(&UiInputFrame::default(), size);
        let _ = app.process_frame(f0, size);

        let vp = app.viewport_bounds;
        let anchor_local = Vec2::new(vp.size().x * 0.3, vp.size().y * 0.4);
        let cursor_abs = vp.min + anchor_local;

        // 1. 按住 Cmd + 双指下拉滑动：以光标为锚点放大，且光标下世界坐标保持不变。
        let world_before = app.camera.screen_to_world(anchor_local);
        let zoom_before = app.camera.zoom;
        let mut c1 = input::UiInputCollector::default();
        c1.modifiers_input(input::UiModifiers {
            command: true,
            ..Default::default()
        });
        c1.pointer_moved(cursor_abs);
        c1.touchpad_scroll(Vec2::new(0.0, -48.0));
        let frame1 = c1.next_frame_with_delta(Some(cursor_abs), 1.0 / 60.0);
        app.handle_canvas_input(&frame1);

        assert!(app.camera.zoom > zoom_before, "Cmd + 双指下拉滑动应放大");
        let world_after_touchpad = app.camera.screen_to_world(anchor_local);
        assert!(
            (world_after_touchpad - world_before).length() < 1.0e-3,
            "Cmd + 双指滑动缩放必须锚定光标位置"
        );

        // 2. 按住 Cmd + 滚轮：以光标为锚点缩小，光标下世界坐标保持不变。
        let zoom_mid = app.camera.zoom;
        let mut c2 = input::UiInputCollector::default();
        c2.modifiers_input(input::UiModifiers {
            command: true,
            ..Default::default()
        });
        c2.pointer_moved(cursor_abs);
        c2.scroll(Vec2::new(0.0, -60.0));
        let frame2 = c2.next_frame_with_delta(Some(cursor_abs), 1.0 / 60.0);
        app.handle_canvas_input(&frame2);

        assert!(app.camera.zoom < zoom_mid, "Cmd + 滚轮向下应缩小");
        let world_after_wheel = app.camera.screen_to_world(anchor_local);
        assert!(
            (world_after_wheel - world_before).length() < 1.0e-3,
            "Cmd + 滚轮缩放必须锚定光标位置"
        );

        // 3. 未按 Cmd + 双指滑动：保持平移，不改变缩放倍率。
        let zoom_plain = app.camera.zoom;
        let pan_plain = app.camera.render_pan;
        let mut c3 = input::UiInputCollector::default();
        c3.modifiers_input(input::UiModifiers::default());
        c3.pointer_moved(cursor_abs);
        c3.touchpad_scroll(Vec2::new(12.0, -8.0));
        let frame3 = c3.next_frame_with_delta(Some(cursor_abs), 1.0 / 60.0);
        app.handle_canvas_input(&frame3);

        assert_eq!(app.camera.zoom, zoom_plain, "未按 Cmd 双指滑动不得缩放");
        assert_ne!(app.camera.render_pan, pan_plain, "未按 Cmd 双指滑动应平移");
    }

    #[test]
    fn titlebar_theme_and_motion_segmented_controls_handle_selection_actions() {
        let mut app = GraphStudioApp::init();
        let size = Vec2::new(1280.0, 820.0);
        let mut frame = app.update(&UiInputFrame::default(), size);
        let theme_id = app.id("theme-selector").expect("theme-selector");
        let motion_id = app.id("motion-selector").expect("motion-selector");

        frame.actions.push(
            eui::UiAction::new(theme_id, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 0,
                    key: Some(UiSelectionKey::Text("light".into())),
                },
            ),
        );
        frame.actions.push(
            eui::UiAction::new(motion_id, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 3,
                    key: Some(UiSelectionKey::Text("reduced".into())),
                },
            ),
        );
        assert!(app.handle_declarative_actions(&frame));
        assert_eq!(app.theme_choice, ThemeChoice::Light);
        assert!(!app.dark_theme);
        assert_eq!(app.motion_choice, MotionChoice::Reduced);
        assert!(app.camera.config.reduced_motion);
        assert!(!app.camera.config.micro_stretch_enabled);

        // 切换至「弹簧」与「利落」时，画布相机回弹频率与微拉伸同步变化。
        app.set_motion_choice(MotionChoice::Expressive);
        assert!(!app.camera.config.reduced_motion);
        assert!(app.camera.config.micro_stretch_enabled);
        assert!((app.camera.config.bounce_spring_omega - 16.0).abs() < 1.0e-4);
        assert!((app.camera.config.micro_stretch_max - 0.34).abs() < 1.0e-4);

        app.set_motion_choice(MotionChoice::Tool);
        assert!(!app.camera.config.reduced_motion);
        assert!((app.camera.config.bounce_spring_omega - 20.0).abs() < 1.0e-4);
        assert!((app.camera.config.micro_stretch_max - 0.20).abs() < 1.0e-4);
    }

    #[test]
    fn view_grid_close_requested_closes_tab_and_syncs_active_scene() {
        let mut app = GraphStudioApp::init();
        let size = Vec2::new(1280.0, 820.0);
        app.open_or_activate_scene("theme-contrast", false);
        assert_eq!(app.active_scene_key, "theme-contrast");
        assert!(app.scene_canvases.contains_key("theme-contrast"));

        let mut frame = app.update(&UiInputFrame::default(), size);
        let grid_id = app.id("scene-view-grid").expect("scene-view-grid");
        frame.actions.push(
            eui::UiAction::new(grid_id, UiActionKind::CloseRequested).with_value(
                UiActionValue::Selection {
                    index: 1,
                    key: Some(UiSelectionKey::Text("theme-contrast".into())),
                },
            ),
        );
        assert!(app.handle_declarative_actions(&frame));
        assert!(!app.scene_canvases.contains_key("theme-contrast"));
        assert_eq!(app.active_scene_key, "wire-lab");
    }

    #[test]
    fn theme_switch_preserves_custom_node_and_grid_geometry_tokens() {
        let mut app = GraphStudioApp::init();
        app.node_style.corner_radius_px = 19.0;
        app.node_style.shadow_depth = 0.85;
        app.grid_style.base_spacing = 42.0;
        app.grid_style.major_subdivisions = 8.0;

        app.dark_theme = !app.dark_theme;
        app.apply_canvas_theme_tokens();

        assert!((app.node_style.corner_radius_px - 19.0).abs() < 1.0e-4);
        assert!((app.node_style.shadow_depth - 0.85).abs() < 1.0e-4);
        assert!((app.grid_style.base_spacing - 42.0).abs() < 1.0e-4);
        assert!((app.grid_style.major_subdivisions - 8.0).abs() < 1.0e-4);
    }

    #[test]
    fn secondary_press_does_not_clobber_active_wire_drag_and_focus_loss_cancels_cleanly() {
        let mut app = GraphStudioApp::init();
        let size = Vec2::new(1280.0, 820.0);
        sync_app_for_wire_tests(&mut app, size);
        let vp = app.viewport_bounds;
        assert!(vp.size().x > 100.0 && vp.size().y > 100.0);
        let center_abs = (vp.min + vp.max) * 0.5;
        let src_pin = app.graph.nodes[0].outputs[0].key;
        app.active_gesture = Some(ActiveCanvasGesture::DraggingWire {
            source_pin: src_pin,
            source_color: Color32::from_rgb(80, 180, 255),
            press_local: Vec2::new(100.0, 100.0),
            current_local: Vec2::new(160.0, 120.0),
        });

        // 拉线期间按下右键不得覆盖为 Panning。
        let mut c1 = input::UiInputCollector::default();
        c1.pointer_moved(center_abs);
        c1.pointer_button(UiPointerButton::Secondary, true, false);
        let f1 = c1.next_frame_with_delta(Some(center_abs), 1.0 / 60.0);
        app.handle_canvas_input(&f1);
        assert!(
            matches!(app.active_gesture, Some(ActiveCanvasGesture::DraggingWire { .. })),
            "拉线期间按下右键不得覆盖活动手势"
        );

        // 窗口失焦必须统一取消拉线并清理临时状态。
        let mut c2 = input::UiInputCollector::default();
        c2.focus_lost();
        let f2 = c2.next_frame_with_delta(Some(center_abs), 1.0 / 60.0);
        app.handle_canvas_input(&f2);
        assert!(app.active_gesture.is_none());
        assert!(app.active_pin_field.is_none());
    }
}
