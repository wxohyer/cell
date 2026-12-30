//! Standalone domain-agnostic Workbench studio for `graph_canvas`
//! (zero `blueprint*`, `db`, `cell_project`, or VM/Wasm dependencies).
//!
//! Layout (`eui_components::Workbench`):
//! - Left `PrimarySideBar` (`Labs` tab, `ScrollView` + `Collapse` 4 retained groups):
//!   1. **测试与场景 (`Scenes & Quick Tests`)**: all scene & quick-test buttons bundled cleanly.
//!   2. **外观 (`Appearance`)**: Node/Wire, dedicated Flow/Orb sub-tab, and Muted vs Classic Grid.
//!   3. **交互 (`Interaction`)**: Camera damping/spring, Tablet 4-Piece Kit, `PinFieldFeedback`
//!      (compatible attraction + incompatible repulsion), Marquee select, and drop-to-create node.
//!   4. **压测与性能 (`Stress & Perf`)**: `200 / 500 / 1k / 2k / 5k / 10k` node tiers,
//!      8 A/B optimization toggles, and `StudioPreset` JSON export/import.
//! - Center `Editor`: exclusive `StudioCanvasWidget` filling 100% of remaining viewport (zero 0px bug).
//! - Bottom `Panel` (toggleable): live Telemetry breakdown + Preset JSON viewer.
//! - Bottom `StatusBar`: lightweight live FPS / Zoom / Grid / VRAM / GPU error bar.

pub mod canvas_widget;
pub mod labs_panel;
pub mod mock_graphs;
pub mod preset_io;

use cell_graphics::paint_image::ExternalImageId;
use eui::{
    Button, Checkbox, Label, Theme, UiActionKind, UiActionValue, UiFrame, UiRuntime, UiScene,
    WidgetId,
};
use eui_components::{Workbench, WorkbenchRegion};
use eui_winit::{EuiApplication, FrameOutput, FramePolicy, UiGpuFrame, WindowSpec, run_app};
use graph_canvas::{
    DEFAULT_NODE_HEADER_HEIGHT, GraphCamera, GraphCommand, GraphFrameTelemetry, GraphHostDelegate,
    GraphViewModel, GridPattern, GridStyleTokens, InteractionTokens, NodeBatchParams,
    NodeHeaderStyle, NodeKey, NodeLayoutCache, NodePinGpuBatch, NodePinInteractionState,
    NodeStyleTokens, NullSlotWidgetBuilder, PerfToggleConfig, PinFieldCandidate, PinFieldFeedback,
    PinFieldOutcome, PinKey, ScrollPhase, StudioPreset, TabletWireInteraction, TextProjectParams,
    WireGeometryCache, WireKey, WireQualityConfig, WireStyleTokens, WireSyncParams,
    ZoomDecoupledTextCache, ZoomTextConfig, ZoomTextTrackMode,
};
use input::{UiGesture, UiGesturePhase, UiInputEventKind, UiInputFrame, UiInputKey, UiPointerButton};
use math::{Color32, Rect, Vec2};
use render::{GraphCanvasDrawData, GraphCanvasGpuTarget};
use web_time::{Duration, Instant};

use crate::canvas_widget::{
    DiagnosticBadgeOverlay, NodeCreatePopup, NodeCreateTemplate, NodeHeaderOverlay,
    PinFieldOverlay, StudioCanvasOverlay, StudioCanvasWidget, TextCompareOverlay,
    WirePreviewOverlay,
};
use crate::labs_panel::StudioWorkbenchWidgets;
use crate::mock_graphs::{MockDomain, MockGraph};
use crate::preset_io::{export_preset_json, import_preset_json, snapshot_preset};

const TELEMETRY_REFRESH_INTERVAL: Duration = Duration::from_millis(250); // 4 Hz throttle
const DOUBLE_CLICK_MAX_INTERVAL: Duration = Duration::from_millis(350);
const DOUBLE_CLICK_MAX_DIST_PX: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StudioPage {
    WireLab,
    ThemeContrast,
    MultiDomain(MockDomain),
    TextZoomCompare,
    /// Node-count stress benchmark (`200 / 500 / 1_000 / 2_000 / 5_000 / 10_000` nodes).
    StressNodes(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct NodeBatchCacheKey {
    graph_revision: u64,
    zoom_bits: u32,
    pan_x_bits: u32,
    pan_y_bits: u32,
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
    },
    MarqueeSelect {
        start_local: Vec2,
        current_local: Vec2,
    },
    DraggingNode {
        node: NodeKey,
        grab_offset_world: Vec2,
    },
    DraggingWire {
        source_pin: PinKey,
        source_color: Color32,
        current_local: Vec2,
    },
}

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

pub struct GraphStudioApp {
    runtime: UiRuntime,
    page: StudioPage,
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
    last_telemetry_update: Instant,
    last_status_text: String,
    telemetry_dirty: bool,
    visible_labels_count: usize,
    active_gesture: Option<ActiveCanvasGesture>,
    active_pin_field: Option<PinFieldOutcome>,
    node_create_popup: Option<NodeCreatePopup>,
    hovered_wire: Option<WireKey>,
    interaction_rev: u64,
    style_rev: u64,
    last_batch_key: Option<NodeBatchCacheKey>,
    last_overlay_key: Option<OverlayCacheKey>,
    last_wire_click: Option<(WireKey, Vec2, Instant)>,
    last_pointer_local: Option<Vec2>,
    touchpad_scrolling: bool,
    pending_pointer_up: bool,
    wire_gpu_needs_full_upload: bool,
    last_exported_json: Option<String>,
    fps_ema: f32,
    last_frame: Instant,
    elapsed_sec: f32,
    viewport_bounds: Rect,
    widgets: StudioWorkbenchWidgets,
    #[cfg(not(target_arch = "wasm32"))]
    autoshot: Option<AutoshotDriver>,
    #[cfg(not(target_arch = "wasm32"))]
    stress_bench: Option<StressBenchDriver>,
}

impl GraphStudioApp {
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

    pub fn switch_page(&mut self, page: StudioPage) {
        self.page = page;
        self.active_gesture = None;
        self.active_pin_field = None;
        self.node_create_popup = None;
        self.hovered_wire = None;
        self.interaction_rev = self.interaction_rev.wrapping_add(1);
        self.last_batch_key = None;
        self.last_overlay_key = None;
        self.touch_kit.cancel();
        self.clear_compatibility_highlights();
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
        self.telemetry_dirty = true;
    }

    pub fn reset_camera_for_current_page(&mut self) {
        match self.page {
            StudioPage::StressNodes(_) => {
                self.camera.zoom = 0.65;
                self.camera.raw_pan = Vec2::new(40.0, 40.0);
                self.camera.render_pan = Vec2::new(40.0, 40.0);
            }
            StudioPage::MultiDomain(_) | StudioPage::TextZoomCompare => {
                self.camera.zoom = 1.0;
                self.camera.raw_pan = Vec2::new(70.0, 90.0);
                self.camera.render_pan = Vec2::new(70.0, 90.0);
            }
            StudioPage::WireLab | StudioPage::ThemeContrast => {
                self.camera.zoom = 1.0;
                self.camera.raw_pan = Vec2::new(100.0, 90.0);
                self.camera.render_pan = Vec2::new(100.0, 90.0);
            }
        }
        self.camera.pan_velocity = Vec2::ZERO;
        self.wire_cache.notify_zoom_changed(self.camera.zoom);
        self.telemetry_dirty = true;
    }

    pub fn toggle_theme(&mut self) {
        self.dark_theme = !self.dark_theme;
        // Preserve live slider-tuned geometry params so theme switch touches ONLY WireThemeUniform!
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

        let prev_hdr = self.node_style.header_style;
        self.node_style = if self.dark_theme {
            NodeStyleTokens::dark()
        } else {
            NodeStyleTokens::light()
        };
        self.node_style.header_style = prev_hdr;

        self.sync_subsystems_from_tokens();
        let theme = if self.dark_theme {
            Theme::dark()
        } else {
            Theme::light()
        };
        let _ = self.runtime.scene_mut().set_theme(theme);
        self.sync_ui_readouts();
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
        let label = if self.classic_grid_active {
            "切回弱化网格 (Muted)"
        } else {
            "对比原版高对比网格"
        };
        self.set_button_label(self.widgets.btn_grid_muted_vs_classic, label);
        self.widgets.sync_all_controls(
            self.runtime.scene_mut(),
            &self.node_style,
            &self.wire_style,
            &self.wire_quality,
            &self.grid_style,
            &self.interaction_tokens,
            &self.perf_toggles,
            self.tablet_mode,
        );
        self.telemetry_dirty = true;
    }

    pub fn cycle_grid_pattern(&mut self) {
        self.grid_style.pattern = match self.grid_style.pattern {
            GridPattern::Dots => GridPattern::Cross,
            GridPattern::Cross => GridPattern::Lines,
            GridPattern::Lines => GridPattern::Dots,
        };
        let label = format!("样式:{:?}", self.grid_style.pattern);
        self.set_button_label(self.widgets.btn_grid_pattern_in_tab, &label);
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
        self.set_button_label(self.widgets.btn_node_header_style, label);
        self.sync_subsystems_from_tokens();
        self.telemetry_dirty = true;
    }

    pub fn cycle_quality(&mut self) {
        let mut next = if self.wire_quality.flatness_tol_px <= 0.8 {
            WireQualityConfig::balanced()
        } else if self.wire_quality.flatness_tol_px <= 1.5 {
            WireQualityConfig::performance()
        } else {
            WireQualityConfig::high()
        };
        next.viewport_culling = self.perf_toggles.viewport_culling;
        next.orb_layer_split = self.perf_toggles.orb_layer_split;
        next.adaptive_subdivision = self.perf_toggles.adaptive_subdivision;
        next.incremental_dirty_upload = self.perf_toggles.incremental_dirty_upload;
        self.wire_quality = next;
        self.sync_ui_readouts();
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
        self.set_button_label(self.widgets.btn_perf_text_track, label);
        self.sync_ui_readouts();
        self.telemetry_dirty = true;
    }

    pub fn toggle_tablet_mode(&mut self) {
        self.tablet_mode = !self.tablet_mode;
        if !self.tablet_mode {
            self.touch_kit.cancel();
        }
        self.set_button_label(
            self.widgets.btn_toggle_tablet,
            if self.tablet_mode {
                "Tablet:ON"
            } else {
                "Tablet:OFF"
            },
        );
        let chk_id = self.widgets.chk_tablet_mode;
        let val = self.tablet_mode;
        let _ = self
            .runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(chk_id, |w| {
                if let Some(c) = w.as_any_mut().downcast_mut::<Checkbox>() {
                    c.set_checked(val);
                }
            });
        self.interaction_rev = self.interaction_rev.wrapping_add(1);
        self.telemetry_dirty = true;
    }

    pub fn toggle_bottom_panel(&mut self) {
        self.panel_visible = !self.panel_visible;
        let wb_id = self.widgets.workbench_id;
        let vis = self.panel_visible;
        let _ = self
            .runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(wb_id, |w| {
                if let Some(wb) = w.as_any_mut().downcast_mut::<Workbench>() {
                    wb.set_region_visible(WorkbenchRegion::Panel, vis);
                }
            });
        self.telemetry_dirty = true;
    }

    pub fn trigger_bounce_demo(&mut self) {
        let vp = self.viewport_bounds.size();
        let bounds = self
            .camera
            .compute_pan_bounds(vp, self.graph.content_bounds());
        self.camera.begin_pan_drag();
        self.camera
            .apply_pan_drag(Vec2::new(680.0, -320.0), 1.0 / 60.0, vp, bounds);
        self.camera.end_pan_drag();
        self.telemetry_dirty = true;
    }

    pub fn export_current_preset(&mut self) -> Result<String, String> {
        let preset = snapshot_preset(
            if self.dark_theme {
                "Graph Studio Dark Preset"
            } else {
                "Graph Studio Light Preset"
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
                self.set_label_text(self.widgets.lbl_preset_status, summary.message.clone());
                let preview = if summary.json.len() > 900 {
                    format!("{}...\n({} bytes total)", &summary.json[..900], summary.bytes)
                } else {
                    summary.json.clone()
                };
                self.set_label_text(self.widgets.lbl_panel_preset_json, preview);
                Ok(summary.json)
            }
            Err(err) => {
                self.set_label_text(self.widgets.lbl_preset_status, err.clone());
                Err(err)
            }
        }
    }

    pub fn apply_preset(&mut self, preset: StudioPreset) {
        self.dark_theme = preset.dark_theme;
        self.node_style = preset.node_style;
        self.wire_style = preset.wire_style;
        self.wire_quality = preset.wire_quality;
        self.grid_style = preset.grid_style;
        self.interaction_tokens = preset.interaction;
        self.perf_toggles = preset.perf;
        self.classic_grid_active = self.grid_style.minor_opacity > 0.30;
        self.sync_subsystems_from_tokens();

        let theme = if self.dark_theme {
            Theme::dark()
        } else {
            Theme::light()
        };
        let _ = self.runtime.scene_mut().set_theme(theme);
        self.widgets.sync_all_controls(
            self.runtime.scene_mut(),
            &self.node_style,
            &self.wire_style,
            &self.wire_quality,
            &self.grid_style,
            &self.interaction_tokens,
            &self.perf_toggles,
            self.tablet_mode,
        );
        self.set_label_text(
            self.widgets.lbl_preset_status,
            format!("Applied: {}", preset.name),
        );
        self.telemetry_dirty = true;
    }

    pub fn import_saved_preset(&mut self) -> Result<(), String> {
        let fallback = self.last_exported_json.as_deref();
        match import_preset_json(fallback) {
            Ok((preset, msg)) => {
                self.apply_preset(preset);
                self.set_label_text(self.widgets.lbl_preset_status, msg);
                Ok(())
            }
            Err(err) => {
                self.set_label_text(self.widgets.lbl_preset_status, err.clone());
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

    pub fn touch_kit(&self) -> &TabletWireInteraction {
        &self.touch_kit
    }

    pub fn telemetry(&self) -> GraphFrameTelemetry {
        self.telemetry
    }

    pub fn viewport_bounds(&self) -> Rect {
        self.viewport_bounds
    }

    pub fn collapse_widget_id(&self) -> WidgetId {
        self.widgets.collapse_id
    }

    fn set_button_label(&mut self, id: WidgetId, text: &str) {
        let owned = text.to_owned();
        let _ = self
            .runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |w| {
                if let Some(btn) = w.as_any_mut().downcast_mut::<Button>() {
                    btn.set_label(owned);
                }
            });
    }

    fn set_label_text(&mut self, id: WidgetId, text: String) {
        let _ = self
            .runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |w| {
                if let Some(lbl) = w.as_any_mut().downcast_mut::<Label>() {
                    lbl.set_text(text);
                }
            });
    }

    fn sync_ui_readouts(&mut self) {
        let w = StudioWorkbenchWidgets::format_wire_readout(&self.wire_style, &self.wire_quality);
        let o = StudioWorkbenchWidgets::format_orb_readout(&self.wire_style);
        let g = StudioWorkbenchWidgets::format_grid_readout(&self.grid_style);
        let i = StudioWorkbenchWidgets::format_interaction_readout(&self.interaction_tokens);
        let p = StudioWorkbenchWidgets::format_perf_readout(&self.perf_toggles);
        self.set_label_text(self.widgets.lbl_wire_readout, w);
        self.set_label_text(self.widgets.lbl_orb_readout, o);
        self.set_label_text(self.widgets.lbl_grid_readout, g);
        self.set_label_text(self.widgets.lbl_interaction_readout, i);
        self.set_label_text(self.widgets.lbl_perf_readout, p);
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
        let node_hit = if pin_hit.is_none() {
            self.hit_test_node_local(local_screen)
        } else {
            None
        };
        if self.interaction.hovered_pin != pin_hit || self.interaction.hovered_node != node_hit {
            self.interaction.hovered_pin = pin_hit;
            self.interaction.hovered_node = node_hit;
            self.interaction_rev = self.interaction_rev.wrapping_add(1);
        }

        let world_pt = self.camera.screen_to_world(local_screen);
        let wire_hit = if pin_hit.is_none() && node_hit.is_none() {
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

        for event in input.events() {
            let abs_pos = event.pointer_position.or(input.pointer_position);
            let local_pos = abs_pos.map(|p| p - bounds.min);
            let in_canvas = abs_pos.is_some_and(contains_abs);

            match &event.kind {
                UiInputEventKind::PointerMove => {
                    let Some(local) = local_pos else { continue };
                    self.last_pointer_local = Some(local);
                    match self.active_gesture {
                        Some(ActiveCanvasGesture::Panning { last_local }) => {
                            let delta = local - last_local;
                            self.camera.apply_pan_drag(delta, dt, vp_size, pan_bounds);
                            self.active_gesture =
                                Some(ActiveCanvasGesture::Panning { last_local: local });
                        }
                        Some(ActiveCanvasGesture::MarqueeSelect { start_local, .. }) => {
                            self.active_gesture = Some(ActiveCanvasGesture::MarqueeSelect {
                                start_local,
                                current_local: local,
                            });
                            self.interaction_rev = self.interaction_rev.wrapping_add(1);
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
                            // Multi-node drag: move all selected nodes by the same delta!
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
                        Some(ActiveCanvasGesture::DraggingWire {
                            source_pin,
                            source_color,
                            ..
                        }) => {
                            self.active_gesture = Some(ActiveCanvasGesture::DraggingWire {
                                source_pin,
                                source_color,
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
                        None => {
                            if in_canvas {
                                self.update_hover_state(local);
                            } else if self.interaction.hovered_pin.is_some()
                                || self.interaction.hovered_node.is_some()
                                || self.hovered_wire.is_some()
                            {
                                self.interaction.hovered_pin = None;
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

                    // 1. Check open Quick Node Create popup buttons first.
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

                    // 2. Check open tablet Port Picker popup buttons.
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

                    // 3. Hit-test pins (wire drag or Tap-to-Connect).
                    let pin_radius = if self.tablet_mode { 20.0 } else { 14.0 };
                    if let Some((pin_key, pin_color)) = self.hit_test_pin_local(local, pin_radius) {
                        if self.tablet_mode && self.touch_kit.tap_armed_source.is_some() {
                            let _ = self.touch_kit.on_tap_pin(pin_key, &mut self.graph);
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
                            current_local: local,
                        });
                        self.active_pin_field =
                            Some(self.evaluate_pin_field(pin_key, pin_color, local));
                        self.interaction_rev = self.interaction_rev.wrapping_add(1);
                        continue;
                    }

                    // 4. Hit-test nodes (select / preserve multi-selection + begin drag).
                    if let Some(node_key) = self.hit_test_node_local(local) {
                        let already_selected = self
                            .graph
                            .nodes
                            .iter()
                            .any(|n| n.key == node_key && n.selected);
                        if !already_selected {
                            let mut next_nodes = if input.modifiers().shift {
                                self.graph
                                    .nodes
                                    .iter()
                                    .filter(|n| n.selected)
                                    .map(|n| n.key)
                                    .collect()
                            } else {
                                Vec::new()
                            };
                            next_nodes.push(node_key);
                            self.graph.on_command(GraphCommand::Select {
                                nodes: next_nodes,
                                wires: Vec::new(),
                            });
                            if self.dim_unselected {
                                self.graph.set_dim_unselected(true);
                            }
                        }
                        if let Some(node) = self.graph.nodes.iter().find(|n| n.key == node_key) {
                            let grab_offset = self.camera.screen_to_world(local) - node.position;
                            self.active_gesture = Some(ActiveCanvasGesture::DraggingNode {
                                node: node_key,
                                grab_offset_world: grab_offset,
                            });
                        }
                        self.telemetry_dirty = true;
                        continue;
                    }

                    // 5. Hit-test wires (select, or double-click to insert Reroute anchor).
                    let world_pt = self.camera.screen_to_world(local);
                    if let Some(hit) = self
                        .wire_cache
                        .hit_test(world_pt, 10.0 / self.camera.zoom.max(0.1))
                    {
                        let now = Instant::now();
                        let is_double_click = self.last_wire_click.is_some_and(|(w, prev_pos, t)| {
                            w == hit.wire
                                && now.saturating_duration_since(t) <= DOUBLE_CLICK_MAX_INTERVAL
                                && (local - prev_pos).length() <= DOUBLE_CLICK_MAX_DIST_PX
                        });
                        if is_double_click {
                            self.graph.on_command(GraphCommand::InsertReroute {
                                wire: hit.wire,
                                segment_index: hit.span_index,
                                world_pos: hit.world_pos,
                            });
                            self.last_wire_click = None;
                        } else {
                            self.graph.on_command(GraphCommand::Select {
                                nodes: Vec::new(),
                                wires: vec![hit.wire],
                            });
                            if self.dim_unselected {
                                self.graph.set_dim_unselected(true);
                            }
                            self.last_wire_click = Some((hit.wire, local, now));
                        }
                        self.telemetry_dirty = true;
                        continue;
                    }

                    // 6. Empty canvas -> Shift-drag Marquee box select OR camera pan drag.
                    if self.interaction_tokens.marquee_select_enabled && input.modifiers().shift {
                        self.active_gesture = Some(ActiveCanvasGesture::MarqueeSelect {
                            start_local: local,
                            current_local: local,
                        });
                        self.interaction_rev = self.interaction_rev.wrapping_add(1);
                    } else {
                        self.graph.on_command(GraphCommand::Select {
                            nodes: Vec::new(),
                            wires: Vec::new(),
                        });
                        if self.dim_unselected {
                            self.graph.set_dim_unselected(false);
                        }
                        self.touch_kit.cancel();
                        self.clear_compatibility_highlights();
                        self.camera.begin_pan_drag();
                        self.active_gesture =
                            Some(ActiveCanvasGesture::Panning { last_local: local });
                    }
                }
                UiInputEventKind::PointerButton {
                    button: UiPointerButton::Primary,
                    pressed: false,
                } => {
                    self.pending_pointer_up = true;
                    match self.active_gesture.take() {
                        Some(ActiveCanvasGesture::Panning { .. }) => {
                            self.camera.end_pan_drag();
                        }
                        Some(ActiveCanvasGesture::MarqueeSelect {
                            start_local,
                            current_local,
                        }) => {
                            let min_l = Vec2::new(
                                start_local.x.min(current_local.x),
                                start_local.y.min(current_local.y),
                            );
                            let max_l = Vec2::new(
                                start_local.x.max(current_local.x),
                                start_local.y.max(current_local.y),
                            );
                            let w_min = self.camera.screen_to_world(min_l);
                            let w_max = self.camera.screen_to_world(max_l);
                            let sel_nodes: Vec<NodeKey> = self
                                .graph
                                .nodes
                                .iter()
                                .filter(|n| {
                                    let r = n.world_rect();
                                    r.max.x >= w_min.x
                                        && r.min.x <= w_max.x
                                        && r.max.y >= w_min.y
                                        && r.min.y <= w_max.y
                                })
                                .map(|n| n.key)
                                .collect();
                            self.graph.on_command(GraphCommand::Select {
                                nodes: sel_nodes,
                                wires: Vec::new(),
                            });
                            if self.dim_unselected {
                                self.graph.set_dim_unselected(true);
                            }
                            self.interaction_rev = self.interaction_rev.wrapping_add(1);
                            self.telemetry_dirty = true;
                        }
                        Some(ActiveCanvasGesture::DraggingNode { .. }) => {
                            self.wire_cache.notify_pointer_up();
                            self.telemetry_dirty = true;
                        }
                        Some(ActiveCanvasGesture::DraggingWire {
                            source_pin,
                            current_local,
                            ..
                        }) => {
                            let field_target = self
                                .active_pin_field
                                .take()
                                .and_then(|f| f.attracted_pin);
                            if self.tablet_mode {
                                let moved_far = self
                                    .node_layout
                                    .world_pin_positions()
                                    .get(&source_pin)
                                    .is_some_and(|&wp| {
                                        (self.camera.world_to_screen(wp) - current_local).length()
                                            > 12.0
                                    });
                                if !moved_far {
                                    self.touch_kit.drag_source = None;
                                    self.touch_kit.reticle_screen_pos = None;
                                    let _ = self.touch_kit.on_tap_pin(source_pin, &mut self.graph);
                                } else {
                                    let nodes_snapshot = self.graph.nodes().to_vec();
                                    self.touch_kit.end_touch_drag(
                                        &nodes_snapshot,
                                        &self.camera,
                                        &mut self.graph,
                                    );
                                }
                            } else if let Some(target_pin) = field_target
                                .or_else(|| self.hit_test_pin_local(current_local, 18.0).map(|(p, _)| p))
                                && self.graph.can_connect(source_pin, target_pin).is_allowed()
                            {
                                self.graph.on_command(GraphCommand::ConnectPins {
                                    from: source_pin,
                                    to: target_pin,
                                });
                            } else if self.hit_test_node_local(current_local).is_none() {
                                // Dropped on empty canvas -> open Quick Node Create popup!
                                let moved_far = self
                                    .node_layout
                                    .world_pin_positions()
                                    .get(&source_pin)
                                    .is_some_and(|&wp| {
                                        (self.camera.world_to_screen(wp) - current_local).length()
                                            > 28.0
                                    });
                                if moved_far {
                                    self.node_create_popup = Some(NodeCreatePopup {
                                        screen_pos: current_local,
                                        world_pos: self.camera.screen_to_world(current_local),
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
                        None => {}
                    }
                }
                UiInputEventKind::PointerButton {
                    button: UiPointerButton::Secondary | UiPointerButton::Middle,
                    pressed: true,
                } => {
                    if in_canvas && let Some(local) = local_pos {
                        self.camera.begin_pan_drag();
                        self.active_gesture =
                            Some(ActiveCanvasGesture::Panning { last_local: local });
                    }
                }
                UiInputEventKind::PointerButton {
                    button: UiPointerButton::Secondary | UiPointerButton::Middle,
                    pressed: false,
                } => {
                    if matches!(self.active_gesture, Some(ActiveCanvasGesture::Panning { .. })) {
                        self.active_gesture = None;
                        self.camera.end_pan_drag();
                    }
                }
                UiInputEventKind::Wheel(delta) => {
                    if in_canvas {
                        let anchor = local_pos.unwrap_or(vp_size * 0.5);
                        let factor = (1.0 + delta.y * 0.0022).clamp(0.75, 1.35);
                        self.camera.zoom_around(factor, anchor);
                        self.wire_cache.notify_zoom_changed(self.camera.zoom);
                        self.telemetry_dirty = true;
                    }
                }
                UiInputEventKind::Pinch(delta) => {
                    if in_canvas {
                        let anchor = local_pos.unwrap_or(vp_size * 0.5);
                        let factor = delta.exp().clamp(0.7, 1.45);
                        self.camera.zoom_around(factor, anchor);
                        self.wire_cache.notify_zoom_changed(self.camera.zoom);
                        self.telemetry_dirty = true;
                    }
                }
                UiInputEventKind::TouchpadScroll(delta) => {
                    if in_canvas {
                        let phase = if self.touchpad_scrolling {
                            ScrollPhase::Changed
                        } else if self.interaction_tokens.trackpad_momentum_enabled {
                            ScrollPhase::Momentum
                        } else {
                            continue;
                        };
                        self.camera
                            .handle_scroll(*delta, phase, dt, vp_size, pan_bounds);
                        self.telemetry_dirty = true;
                    }
                }
                UiInputEventKind::Gesture { gesture, phase } => match (gesture, phase) {
                    (UiGesture::Scroll, UiGesturePhase::Started) => {
                        self.touchpad_scrolling = true;
                        self.camera.handle_scroll(
                            Vec2::ZERO,
                            ScrollPhase::Began,
                            dt,
                            vp_size,
                            pan_bounds,
                        );
                    }
                    (UiGesture::Scroll, UiGesturePhase::Ended | UiGesturePhase::Cancelled) => {
                        self.touchpad_scrolling = false;
                        self.camera.handle_scroll(
                            Vec2::ZERO,
                            ScrollPhase::Ended,
                            dt,
                            vp_size,
                            pan_bounds,
                        );
                    }
                    (UiGesture::ScrollMomentum, UiGesturePhase::Ended | UiGesturePhase::Cancelled) => {
                        self.touchpad_scrolling = false;
                        self.camera.handle_scroll(
                            Vec2::ZERO,
                            ScrollPhase::Ended,
                            dt,
                            vp_size,
                            pan_bounds,
                        );
                    }
                    _ => {}
                },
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
                    let sel_wires: Vec<WireKey> = self
                        .graph
                        .wires
                        .iter()
                        .filter(|w| w.selected)
                        .map(|w| w.key)
                        .collect();
                    if !sel_nodes.is_empty() || !sel_wires.is_empty() {
                        self.graph.on_command(GraphCommand::DeleteSelection {
                            nodes: sel_nodes,
                            wires: sel_wires,
                        });
                        self.telemetry_dirty = true;
                    }
                }
                UiInputEventKind::Key {
                    key: UiInputKey::Escape,
                    pressed: true,
                    ..
                } => {
                    self.active_gesture = None;
                    self.active_pin_field = None;
                    self.node_create_popup = None;
                    self.touch_kit.cancel();
                    self.clear_compatibility_highlights();
                    self.interaction_rev = self.interaction_rev.wrapping_add(1);
                    self.telemetry_dirty = true;
                }
                _ => {}
            }
        }
    }

    fn update_telemetry_status_if_needed(&mut self, now: Instant) -> bool {
        let due = self.telemetry_dirty
            || self.last_gpu_error.is_some()
            || now.saturating_duration_since(self.last_telemetry_update)
                >= TELEMETRY_REFRESH_INTERVAL;
        if !due {
            return false;
        }
        let page_str = match self.page {
            StudioPage::WireLab => "Wire Lab".to_string(),
            StudioPage::ThemeContrast => "Theme Contrast".to_string(),
            StudioPage::MultiDomain(d) => format!("Domain: {}", d.label()),
            StudioPage::TextZoomCompare => format!("Text Zoom: {:?}", self.text_config.track_mode),
            StudioPage::StressNodes(n) => format!("Stress {n}n/{}w", self.graph.wires.len()),
        };
        let status = if let Some(err) = &self.last_gpu_error {
            format!("[GPU ERROR] {err} | {page_str}")
        } else {
            format!(
                "{page_str} · {} · Grid:{:?}({}) · Zoom:{:.2}x · {:.0} FPS · {}",
                if self.dark_theme { "Dark" } else { "Light" },
                self.grid_style.pattern,
                if self.classic_grid_active { "Classic" } else { "Muted" },
                self.camera.zoom,
                self.fps_ema,
                self.telemetry.format_summary()
            )
        };
        self.telemetry_dirty = false;
        self.last_telemetry_update = now;
        if status == self.last_status_text {
            return false;
        }
        self.last_status_text = status.clone();

        // Update Workbench StatusBar left text (zero layout invalidation, repaint only!).
        let wb_id = self.widgets.workbench_id;
        let _ = self
            .runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(wb_id, |w| {
                if let Some(wb) = w.as_any_mut().downcast_mut::<Workbench>() {
                    wb.set_status_left(status.clone());
                }
            });

        // Update Bottom Panel detailed telemetry when visible.
        if self.panel_visible {
            let detail = format!(
                "{page_str} | {:.1} FPS | CPU Layout: {:.2}ms | Text: {:.2}ms | GPU Upload: {:.1}KB / {:.0}µs | Draw Calls: {} | OBB Segs: {}/{} (Orb: {}) | Nodes: {} | Pins: {} | Slot Widgets: {} | VRAM: {:.2} MB | Overdraw: {:.2}x | Toggles: {}",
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
                self.telemetry.mounted_slot_widgets,
                self.telemetry.estimated_vram_bytes as f64 / (1024.0 * 1024.0),
                self.telemetry.estimated_overdraw,
                StudioWorkbenchWidgets::format_perf_readout(&self.perf_toggles),
            );
            self.set_label_text(self.widgets.lbl_panel_telemetry, detail);
        }
        true
    }

    fn build_canvas_overlay(
        &self,
        visible_world: Rect,
        labels: Vec<graph_canvas::ProjectedGraphLabel>,
    ) -> StudioCanvasOverlay {
        let mut node_headers = Vec::with_capacity(self.node_batch.visible_nodes);
        let zoom = self.camera.zoom;
        let hdr_style = self.node_style.header_style;
        let corner_r = (self.node_style.corner_radius_px * zoom).clamp(1.5, 22.0);
        for node in self.graph.nodes() {
            let r = node.world_rect();
            if self.perf_toggles.viewport_culling
                && (r.max.x < visible_world.min.x
                    || r.min.x > visible_world.max.x
                    || r.max.y < visible_world.min.y
                    || r.min.y > visible_world.max.y)
            {
                continue;
            }
            let min = self.camera.world_to_screen(r.min);
            let max = self
                .camera
                .world_to_screen(Vec2::new(r.max.x, r.min.y + DEFAULT_NODE_HEADER_HEIGHT));
            node_headers.push(NodeHeaderOverlay {
                screen_rect: Rect::from_min_max(min, max),
                corner_radius: corner_r,
                color: node.header_color,
                opacity: if node.dimmed { 0.45 } else { 0.96 },
                style: hdr_style,
            });
        }

        // Optional OBB Wireframe debug overlay (capped at 600 quads for safety on 10k scenes).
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

        // Diagnostic badges on error nodes & wires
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

        // Wire drag preview + PinFieldFeedback + tablet 4-piece overlays + Marquee rect
        let mut wire_preview = None;
        let mut pin_field_overlay = None;
        let mut tablet_finger_and_reticle = None;
        let mut magnetic_snap_ring = None;
        let mut marquee_rect = None;

        if let Some(ActiveCanvasGesture::MarqueeSelect {
            start_local,
            current_local,
        }) = self.active_gesture
        {
            marquee_rect = Some(Rect::from_min_max(
                Vec2::new(start_local.x.min(current_local.x), start_local.y.min(current_local.y)),
                Vec2::new(start_local.x.max(current_local.x), start_local.y.max(current_local.y)),
            ));
        }

        if let Some(ActiveCanvasGesture::DraggingWire {
            source_pin,
            source_color,
            current_local,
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

        let page_banner = Some(match self.page {
            StudioPage::WireLab => {
                "Wire Lab · Drag pins (PinField attract/repel, drop on empty to create) · Shift+drag Marquee · Double-click wire for Reroute".into()
            }
            StudioPage::ThemeContrast => format!(
                "Theme Contrast ({}) · Zero-buffer-rebuild WireThemeUniform switch (rebuilds={})",
                if self.dark_theme { "Dark" } else { "Light" },
                self.wire_cache.stats().full_rebuilds
            ),
            StudioPage::MultiDomain(d) => format!(
                "Domain Showcase: {} · Domain-agnostic GraphViewModel + 96B Nodes + 32B Pins",
                d.label()
            ),
            StudioPage::TextZoomCompare => {
                "Text Zoom Lab · Continuous MSDF vs Pixel-Snapped ALPHA8 · Scroll/Zoom to test <8-9px fade & 150ms settle".into()
            }
            StudioPage::StressNodes(n) => format!(
                "Stress Benchmark: {n} Nodes / {} Wires · Drag any node for incremental k/N upload",
                self.graph.wires.len()
            ),
        });

        let corner_hud = Some(format!(
            "Zoom {:.2}x · Segs {}/{} · VRAM {:.1}MB · Dirty {}",
            self.camera.zoom,
            self.telemetry.core_segments,
            self.telemetry.unculled_core_segments.max(self.telemetry.core_segments),
            self.telemetry.estimated_vram_bytes as f64 / (1024.0 * 1024.0),
            self.telemetry.dirty_wires_uploaded,
        ));

        StudioCanvasOverlay {
            dark_theme: self.dark_theme,
            node_headers,
            labels,
            diagnostics,
            obb_wireframes,
            wire_preview,
            marquee_rect,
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
                    4 => 12,
                    5 => 12,
                    _ => 5,
                };
                match step {
                    1 => {
                        // Light Theme + Classic vs Muted Grid comparison
                        self.switch_page(StudioPage::ThemeContrast);
                        self.toggle_theme();
                        self.grid_style.pattern = GridPattern::Lines;
                    }
                    2 => {
                        // Back to Dark + Shader domain + OBB wireframe & long orb tail
                        self.toggle_theme();
                        self.grid_style.pattern = GridPattern::Dots;
                        self.wire_style.show_obb_wireframe = true;
                        self.wire_style.orb_tail_length = 0.65;
                        self.sync_subsystems_from_tokens();
                        self.switch_page(StudioPage::MultiDomain(MockDomain::ShaderMaterial));
                    }
                    3 => {
                        // Turn off OBB wireframe + open bottom Telemetry Panel + Text Zoom Lab
                        self.wire_style.show_obb_wireframe = false;
                        self.sync_subsystems_from_tokens();
                        self.toggle_bottom_panel();
                        self.switch_page(StudioPage::TextZoomCompare);
                        self.camera.zoom = 1.30;
                    }
                    4 => {
                        // Stress 2,000 nodes (5,000 wires) + drag 1 node
                        self.switch_page(StudioPage::StressNodes(2_000));
                        let pos = self.graph.nodes[0].position + Vec2::new(18.0, 12.0);
                        self.graph.on_command(GraphCommand::MoveNodes(vec![(
                            self.graph.nodes[0].key,
                            pos,
                        )]));
                    }
                    5 => {
                        // Stress 10,000 nodes (25,000 wires)
                        self.switch_page(StudioPage::StressNodes(10_000));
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
            self.switch_page(StudioPage::StressNodes(2_000));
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
                    self.switch_page(StudioPage::StressNodes(10_000));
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

    fn handle_ui_actions(&mut self, frame: &UiFrame) -> bool {
        let mut ui_mutated = false;
        let mut readout_dirty = false;

        for action in &frame.actions {
            let src = action.source;
            if action.kind == UiActionKind::Activated {
                if src == self.widgets.btn_page_wire_lab {
                    self.switch_page(StudioPage::WireLab);
                    ui_mutated = true;
                } else if src == self.widgets.btn_page_theme {
                    self.switch_page(StudioPage::ThemeContrast);
                    ui_mutated = true;
                } else if src == self.widgets.btn_page_blueprint {
                    self.switch_page(StudioPage::MultiDomain(MockDomain::BlueprintFlow));
                    ui_mutated = true;
                } else if src == self.widgets.btn_page_shader {
                    self.switch_page(StudioPage::MultiDomain(MockDomain::ShaderMaterial));
                    ui_mutated = true;
                } else if src == self.widgets.btn_page_geometry {
                    self.switch_page(StudioPage::MultiDomain(MockDomain::GeometryNodes));
                    ui_mutated = true;
                } else if src == self.widgets.btn_page_text_zoom {
                    self.switch_page(StudioPage::TextZoomCompare);
                    ui_mutated = true;
                } else if src == self.widgets.btn_toggle_theme {
                    self.toggle_theme();
                    ui_mutated = true;
                } else if src == self.widgets.btn_cycle_grid
                    || src == self.widgets.btn_grid_pattern_in_tab
                {
                    self.cycle_grid_pattern();
                    ui_mutated = true;
                } else if src == self.widgets.btn_grid_muted_vs_classic {
                    self.toggle_muted_vs_classic_grid();
                    ui_mutated = true;
                } else if src == self.widgets.btn_node_header_style {
                    self.cycle_header_style();
                    ui_mutated = true;
                } else if src == self.widgets.btn_cycle_quality {
                    self.cycle_quality();
                    ui_mutated = true;
                } else if src == self.widgets.btn_cycle_text_track
                    || src == self.widgets.btn_perf_text_track
                {
                    self.cycle_text_track();
                    ui_mutated = true;
                } else if src == self.widgets.btn_toggle_tablet {
                    self.toggle_tablet_mode();
                    ui_mutated = true;
                } else if src == self.widgets.btn_toggle_error {
                    self.graph.toggle_error_demo();
                    self.telemetry_dirty = true;
                    ui_mutated = true;
                } else if src == self.widgets.btn_test_bounce {
                    self.trigger_bounce_demo();
                    ui_mutated = true;
                } else if src == self.widgets.btn_reset_view {
                    self.reset_camera_for_current_page();
                    ui_mutated = true;
                } else if src == self.widgets.btn_toggle_panel {
                    self.toggle_bottom_panel();
                    ui_mutated = true;
                } else if src == self.widgets.btn_select_all {
                    let all_nodes: Vec<NodeKey> = self.graph.nodes.iter().map(|n| n.key).collect();
                    self.graph.on_command(GraphCommand::Select {
                        nodes: all_nodes,
                        wires: Vec::new(),
                    });
                    if self.dim_unselected {
                        self.graph.set_dim_unselected(true);
                    }
                    ui_mutated = true;
                } else if src == self.widgets.btn_clear_selection {
                    self.graph.on_command(GraphCommand::Select {
                        nodes: Vec::new(),
                        wires: Vec::new(),
                    });
                    self.graph.set_dim_unselected(false);
                    ui_mutated = true;
                } else if src == self.widgets.btn_stress_n200 {
                    self.switch_page(StudioPage::StressNodes(200));
                    ui_mutated = true;
                } else if src == self.widgets.btn_stress_n500 {
                    self.switch_page(StudioPage::StressNodes(500));
                    ui_mutated = true;
                } else if src == self.widgets.btn_stress_n1000 {
                    self.switch_page(StudioPage::StressNodes(1_000));
                    ui_mutated = true;
                } else if src == self.widgets.btn_stress_n2000 {
                    self.switch_page(StudioPage::StressNodes(2_000));
                    ui_mutated = true;
                } else if src == self.widgets.btn_stress_n5000 {
                    self.switch_page(StudioPage::StressNodes(5_000));
                    ui_mutated = true;
                } else if src == self.widgets.btn_stress_n10000 {
                    self.switch_page(StudioPage::StressNodes(10_000));
                    ui_mutated = true;
                } else if src == self.widgets.btn_cycle_density {
                    self.stress_wire_density = if self.stress_wire_density < 2.0 {
                        2.5
                    } else if self.stress_wire_density < 3.5 {
                        4.0
                    } else {
                        1.5
                    };
                    let lbl = format!("连线密度: {:.1}x", self.stress_wire_density);
                    self.set_button_label(self.widgets.btn_cycle_density, &lbl);
                    if let StudioPage::StressNodes(n) = self.page {
                        self.switch_page(StudioPage::StressNodes(n));
                    }
                    ui_mutated = true;
                } else if src == self.widgets.btn_preset_export {
                    let _ = self.export_current_preset();
                    ui_mutated = true;
                } else if src == self.widgets.btn_preset_import {
                    let _ = self.import_saved_preset();
                    ui_mutated = true;
                } else if src == self.widgets.btn_preset_dark {
                    self.apply_preset(StudioPreset::dark_default());
                    ui_mutated = true;
                } else if src == self.widgets.btn_preset_light {
                    self.apply_preset(StudioPreset::light_default());
                    ui_mutated = true;
                }
            } else if action.kind == UiActionKind::ValueChanged
                && let UiActionValue::Bool(val) = action.value
            {
                if src == self.widgets.chk_wire_obb {
                    self.wire_style.show_obb_wireframe = val;
                } else if src == self.widgets.chk_wire_dual_depth {
                    self.wire_style.use_dual_stage_depth_dedup = val;
                } else if src == self.widgets.chk_orb_enabled {
                    self.wire_style.orb_enabled = val;
                } else if src == self.widgets.chk_orb_split_appearance
                    || src == self.widgets.chk_perf_orb_split
                {
                    self.perf_toggles.orb_layer_split = val;
                    let other = if src == self.widgets.chk_orb_split_appearance {
                        self.widgets.chk_perf_orb_split
                    } else {
                        self.widgets.chk_orb_split_appearance
                    };
                    let _ = self
                        .runtime
                        .scene_mut()
                        .with_widget_mut_preserving_structure(other, |w| {
                            if let Some(c) = w.as_any_mut().downcast_mut::<Checkbox>() {
                                c.set_checked(val);
                            }
                        });
                } else if src == self.widgets.chk_grid_axes {
                    self.grid_style.show_origin_axes = val;
                } else if src == self.widgets.chk_cam_stretch {
                    self.interaction_tokens.camera.micro_stretch_enabled = val;
                } else if src == self.widgets.chk_trackpad_momentum {
                    self.interaction_tokens.trackpad_momentum_enabled = val;
                } else if src == self.widgets.chk_edge_auto_pan {
                    self.interaction_tokens.edge_auto_pan_enabled = val;
                } else if src == self.widgets.chk_marquee_select {
                    self.interaction_tokens.marquee_select_enabled = val;
                } else if src == self.widgets.chk_tablet_mode {
                    if self.tablet_mode != val {
                        self.toggle_tablet_mode();
                    }
                } else if src == self.widgets.chk_tablet_tap {
                    self.interaction_tokens.touch.tap_to_connect_enabled = val;
                } else if src == self.widgets.chk_tablet_picker {
                    self.interaction_tokens.touch.node_body_port_picker_enabled = val;
                } else if src == self.widgets.chk_field_attract {
                    self.interaction_tokens.pin_field.attraction_enabled = val;
                } else if src == self.widgets.chk_field_repel {
                    self.interaction_tokens.pin_field.repulsion_enabled = val;
                } else if src == self.widgets.chk_dim_unselected {
                    self.dim_unselected = val;
                    self.graph.set_dim_unselected(val);
                } else if src == self.widgets.chk_perf_culling {
                    self.perf_toggles.viewport_culling = val;
                } else if src == self.widgets.chk_perf_early_z {
                    self.perf_toggles.early_z_enabled = val;
                } else if src == self.widgets.chk_perf_adaptive {
                    self.perf_toggles.adaptive_subdivision = val;
                } else if src == self.widgets.chk_perf_incremental {
                    self.perf_toggles.incremental_dirty_upload = val;
                } else if src == self.widgets.chk_perf_text_fade {
                    self.perf_toggles.text_lod_fade_enabled = val;
                }
                self.sync_subsystems_from_tokens();
                readout_dirty = true;
                ui_mutated = true;
            } else if matches!(
                action.kind,
                UiActionKind::ValueChanged | UiActionKind::Moved | UiActionKind::EditConfirmed
            ) && let UiActionValue::Number(raw) = action.value
            {
                let val = raw as f32;
                if src == self.widgets.sld_node_radius {
                    self.node_style.corner_radius_px = val;
                } else if src == self.widgets.sld_node_squircle {
                    self.node_style.squircle_curvature = val;
                } else if src == self.widgets.sld_node_shadow {
                    self.node_style.shadow_depth = val;
                } else if src == self.widgets.sld_node_border {
                    self.node_style.border_width_px = val;
                } else if src == self.widgets.sld_node_highlight {
                    self.node_style.inner_highlight = val;
                } else if src == self.widgets.sld_wire_base_w {
                    self.wire_style.base_half_width_px = val;
                } else if src == self.widgets.sld_wire_scale {
                    self.wire_style.width_scale = val;
                } else if src == self.widgets.sld_wire_exec_mult {
                    self.wire_style.exec_width_multiplier = val;
                } else if src == self.widgets.sld_wire_tension {
                    self.wire_style.curve_tension = val;
                } else if src == self.widgets.sld_wire_feather {
                    self.wire_style.feather_sigma_px = val;
                } else if src == self.widgets.sld_wire_flatness {
                    self.wire_quality.flatness_tol_px = val;
                } else if src == self.widgets.sld_wire_max_depth {
                    self.wire_quality.max_depth = (val.round() as u8).clamp(1, 8);
                } else if src == self.widgets.sld_orb_radius {
                    self.wire_style.orb_radius_px = val;
                } else if src == self.widgets.sld_orb_tail {
                    self.wire_style.orb_tail_length = val;
                } else if src == self.widgets.sld_orb_speed {
                    self.wire_style.orb_speed_scale = val;
                } else if src == self.widgets.sld_orb_glow {
                    self.wire_style.orb_glow_intensity = val;
                } else if src == self.widgets.sld_grid_minor {
                    self.grid_style.minor_opacity = val;
                } else if src == self.widgets.sld_grid_major {
                    self.grid_style.major_opacity = val;
                } else if src == self.widgets.sld_grid_axis_alpha {
                    self.grid_style.axis_opacity = val;
                } else if src == self.widgets.sld_grid_vignette {
                    self.grid_style.vignette_strength = val;
                } else if src == self.widgets.sld_grid_spacing {
                    self.grid_style.base_spacing = val;
                } else if src == self.widgets.sld_grid_subdiv {
                    self.grid_style.major_subdivisions = val;
                } else if src == self.widgets.sld_grid_lod_span {
                    self.grid_style.lod_crossfade_span = val;
                } else if src == self.widgets.sld_cam_padding {
                    self.interaction_tokens.camera.content_padding_world = val;
                } else if src == self.widgets.sld_cam_stiffness {
                    self.interaction_tokens.camera.rubber_band_stiffness_px = val;
                } else if src == self.widgets.sld_cam_overscroll {
                    self.interaction_tokens.camera.max_overscroll_px = val;
                } else if src == self.widgets.sld_cam_omega {
                    self.interaction_tokens.camera.bounce_spring_omega = val;
                } else if src == self.widgets.sld_cam_stretch_max {
                    self.interaction_tokens.camera.micro_stretch_max = val;
                } else if src == self.widgets.sld_tablet_reticle {
                    self.interaction_tokens.touch.reticle_offset_px = val;
                } else if src == self.widgets.sld_tablet_snap {
                    self.interaction_tokens.touch.magnetic_snap_radius_px = val;
                } else if src == self.widgets.sld_field_data_r {
                    self.interaction_tokens.pin_field.data_attract_radius_world = val;
                } else if src == self.widgets.sld_field_exec_r {
                    self.interaction_tokens.pin_field.exec_attract_radius_world = val;
                } else if src == self.widgets.sld_field_pull {
                    self.interaction_tokens.pin_field.data_magnetic_pull = val;
                    self.interaction_tokens.pin_field.exec_magnetic_pull = (val * 1.4).min(1.0);
                } else if src == self.widgets.sld_field_color_mix {
                    self.interaction_tokens.pin_field.target_color_mix = val;
                } else if src == self.widgets.sld_field_repel_r {
                    self.interaction_tokens.pin_field.repulsion_range_world = val;
                } else if src == self.widgets.sld_field_brush_limit {
                    self.interaction_tokens.pin_field.brush_limit_world = val;
                } else if src == self.widgets.sld_field_pressure {
                    self.interaction_tokens.pin_field.pressure = val;
                } else if src == self.widgets.sld_perf_lod_zoom {
                    self.perf_toggles.lod_widget_min_zoom = val;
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
}

impl EuiApplication for GraphStudioApp {
    fn init() -> Self {
        let canvas_image_id = ExternalImageId::new();
        let node_style = NodeStyleTokens::dark();
        let wire_style = WireStyleTokens::dark();
        let wire_quality = WireQualityConfig::high();
        let grid_style = GridStyleTokens::dark(); // Muted low-interference default!
        let interaction_tokens = InteractionTokens::default();
        let perf_toggles = PerfToggleConfig::default();

        let (widgets, workbench) = StudioWorkbenchWidgets::build(
            canvas_image_id,
            &node_style,
            &wire_style,
            &wire_quality,
            &grid_style,
            &interaction_tokens,
            &perf_toggles,
        );

        let mut scene = UiScene::new(workbench);
        let _ = scene.set_theme(Theme::dark());
        let runtime = UiRuntime::new(scene);

        let mut camera = GraphCamera::new(interaction_tokens.camera);
        camera.raw_pan = Vec2::new(100.0, 90.0);
        camera.render_pan = Vec2::new(100.0, 90.0);

        let now = Instant::now();
        let mut app = Self {
            runtime,
            page: StudioPage::WireLab,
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
            last_telemetry_update: now,
            last_status_text: String::new(),
            telemetry_dirty: true,
            visible_labels_count: 0,
            active_gesture: None,
            active_pin_field: None,
            node_create_popup: None,
            hovered_wire: None,
            interaction_rev: 0,
            style_rev: 0,
            last_batch_key: None,
            last_overlay_key: None,
            last_wire_click: None,
            last_pointer_local: None,
            touchpad_scrolling: false,
            pending_pointer_up: false,
            wire_gpu_needs_full_upload: true,
            last_exported_json: None,
            fps_ema: 60.0,
            last_frame: now,
            elapsed_sec: 0.0,
            viewport_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            widgets,
            #[cfg(not(target_arch = "wasm32"))]
            autoshot: AutoshotDriver::from_env(),
            #[cfg(not(target_arch = "wasm32"))]
            stress_bench: StressBenchDriver::from_env(),
        };
        app.sync_subsystems_from_tokens();
        app
    }

    fn runtime(&self) -> &UiRuntime {
        &self.runtime
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        &mut self.runtime
    }

    fn needs_continuous_redraw(&self) -> bool {
        true
    }

    fn frame_policy(&self) -> FramePolicy {
        // Drive focused frames directly at Metal/display VSync cadence (60/120 Hz)
        // without WaitUntil timer oversleep; unfocused windows remain background-throttled.
        FramePolicy::Max
    }

    fn update(&mut self, input: &UiInputFrame, size: Vec2) -> UiFrame {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.step_autoshot_before_frame();
            self.step_stress_bench_before_frame();
        }

        // Dispatch canvas interactions inside the laid-out Workbench Editor rect before EUI update.
        self.handle_canvas_input(input);
        self.runtime.update_with_input(size, input)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn take_screenshot_request(&mut self) -> Option<eui_winit::HostScreenshotRequest> {
        let driver = self.autoshot.as_mut()?;
        if driver.pending_capture || driver.wait_frames > 0 {
            return None;
        }
        let step_name = match driver.step {
            0 => "01_workbench_wire_lab_dark.png",
            1 => "02_workbench_theme_light.png",
            2 => "03_workbench_shader_obb.png",
            3 => "04_workbench_text_panel.png",
            4 => "05_workbench_stress_2000n.png",
            5 => "06_workbench_stress_10000n.png",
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

        // Read the exact real laid-out canvas bounds from Workbench Editor slot — ZERO 0px fallback!
        let canvas_id = self.widgets.canvas_widget_id;
        if let Ok(bounds) = self.runtime.scene().with_widget_bounded(
            canvas_id,
            eui::SemanticsLimits::default(),
            |w| w.bounds(),
        ) {
            self.viewport_bounds = bounds;
        }

        let ui_mutated = self.handle_ui_actions(&frame);

        if self.wire_style.orb_enabled {
            self.graph
                .advance_pulses(dt, self.wire_style.orb_speed_scale);
        }
        let vp_size = self.viewport_bounds.size();
        let bounds = self
            .camera
            .compute_pan_bounds(vp_size, self.graph.content_bounds());
        let _ = self.camera.step_bounce_back(dt, vp_size, bounds);

        let rev = self.graph.revision();
        let layout_t0 = Instant::now();

        // 1. Sync cached `zoom = 1.0` node & pin geometry (`O(1)` skip when revision unchanged).
        self.node_layout
            .sync_nodes_with_revision(rev, self.graph.nodes());
        let visible_world = if vp_size.x > 1.0 && vp_size.y > 1.0 {
            self.camera.visible_world_rect(vp_size, 64.0)
        } else {
            Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
        };

        // 2. Build culled 96B node surfaces + 32B pin instances only when inputs changed.
        let batch_key = NodeBatchCacheKey {
            graph_revision: rev,
            zoom_bits: self.camera.zoom.to_bits(),
            pan_x_bits: self.camera.render_pan.x.to_bits(),
            pan_y_bits: self.camera.render_pan.y.to_bits(),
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
        }

        // 3. Sync adaptive wire geometry cache with true GPU culling + revision-gated fast path.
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

        // 4. Project zoom-decoupled MSDF / ALPHA8 labels & rebuild canvas overlay ONLY when changed.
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
            let _ = self
                .runtime
                .scene_mut()
                .with_widget_mut_preserving_structure(canvas_id, |w| {
                    if let Some(cw) = w.as_any_mut().downcast_mut::<StudioCanvasWidget>() {
                        canvas_overlay_changed = cw.set_overlay(overlay);
                    }
                });
            self.last_overlay_key = Some(overlay_key);
        } else {
            self.last_text_layout_ms = 0.0;
        }

        // 5. Refresh Workbench StatusBar & Bottom Telemetry Panel cleanly (throttled ~4 Hz).
        let status_changed = self.update_telemetry_status_if_needed(now);

        let output = if ui_mutated || status_changed || canvas_overlay_changed {
            let (base, overlay_mesh) = self.runtime.render_split(size);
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
                log::error!("GraphCanvasGpuTarget::encode failed: {err}");
                eprintln!("[graph_studio] GPU encode error: {err}");
                self.last_gpu_error = Some(err);
                self.telemetry_dirty = true;
            }
        }
    }
}

pub fn run() -> anyhow::Result<()> {
    run_app::<GraphStudioApp>(
        WindowSpec::new("Graph Studio — Workbench 节点图调试与压测台", (1480, 920))
            .with_min_size(960, 640)
            .with_title_bar_overlay(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::Collapse;
    use graph_canvas::GraphCommand;

    #[test]
    fn canvas_widget_fills_workbench_editor_without_zero_height_bug() {
        let mut app = GraphStudioApp::init();
        for window_size in [Vec2::new(1440.0, 900.0), Vec2::new(960.0, 640.0)] {
            let input = UiInputFrame::default();
            let frame = app.update(&input, window_size);
            let _ = app.process_frame(frame, window_size);

            let bounds = app.viewport_bounds();
            assert!(
                bounds.size().x >= window_size.x - 380.0,
                "Editor canvas width must fill remaining Workbench width for {window_size:?}, got {:?}",
                bounds.size()
            );
            assert!(
                bounds.size().y >= window_size.y - 80.0,
                "Editor canvas height must fill Workbench height without 0px bug for {window_size:?}, got {:?}",
                bounds.size()
            );
            assert!(
                app.visible_labels_count > 0,
                "projected canvas text labels must be emitted and rendered"
            );
        }
    }

    #[test]
    fn collapse_groups_include_bundled_test_buttons_and_retain_state() {
        let mut app = GraphStudioApp::init();
        let collapse_id = app.collapse_widget_id();
        let keys: Vec<String> = app
            .runtime()
            .scene()
            .with_widget_bounded(collapse_id, eui::SemanticsLimits::default(), |w| {
                let c = w
                    .as_any()
                    .downcast_ref::<Collapse>()
                    .expect("Collapse widget must exist in Labs sidebar");
                c.items().iter().map(|i| i.key().to_owned()).collect()
            })
            .expect("must find Collapse widget");

        assert_eq!(
            keys,
            vec!["tests_scenes", "appearance", "interaction", "stress_perf"],
            "Labs sidebar must bundle tests/scenes + 3 core groups inside Collapse"
        );

        // Collapse all groups and verify child widgets remain retained in scene!
        let _ = app
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(collapse_id, |w| {
                if let Some(c) = w.as_any_mut().downcast_mut::<Collapse>() {
                    c.set_active_keys(std::iter::empty::<&str>());
                }
            });
        let still_exists = app
            .runtime()
            .scene()
            .with_widget_bounded(
                app.widgets.btn_toggle_theme,
                eui::SemanticsLimits::default(),
                |w| w.id(),
            )
            .is_ok();
        assert!(
            still_exists,
            "Collapsing a CollapseItem must retain child test widgets and state"
        );
    }

    #[test]
    fn preset_export_and_import_restores_all_studio_tokens() {
        let mut app = GraphStudioApp::init();
        app.wire_style.orb_tail_length = 0.78;
        app.wire_style.orb_speed_scale = 2.1;
        app.perf_toggles.early_z_enabled = false;
        app.interaction_tokens.pin_field.repulsion_enabled = false;
        app.sync_subsystems_from_tokens();

        let exported_json = app.export_current_preset().expect("export preset");
        // Mutate away from exported state.
        app.wire_style.orb_tail_length = 0.12;
        app.perf_toggles.early_z_enabled = true;
        app.interaction_tokens.pin_field.repulsion_enabled = true;

        let parsed = StudioPreset::from_json(&exported_json).expect("parse exported preset");
        app.apply_preset(parsed);
        assert!((app.wire_style.orb_tail_length - 0.78).abs() < 1.0e-5);
        assert!((app.wire_style.orb_speed_scale - 2.1).abs() < 1.0e-5);
        assert!(!app.perf_toggles.early_z_enabled);
        assert!(!app.interaction_tokens.pin_field.repulsion_enabled);
    }

    #[test]
    fn page_switches_are_side_effect_free_and_preserve_theme_and_text_track() {
        let mut app = GraphStudioApp::init();
        assert!(app.dark_theme);
        assert_eq!(app.text_config.track_mode, ZoomTextTrackMode::MsdfPrimary);

        app.switch_page(StudioPage::ThemeContrast);
        assert!(app.dark_theme, "switching to ThemeContrast must not flip theme");

        app.switch_page(StudioPage::TextZoomCompare);
        assert_eq!(
            app.text_config.track_mode,
            ZoomTextTrackMode::MsdfPrimary,
            "switching to TextZoomCompare must not mutate text track"
        );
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
    fn multi_domain_mock_scenes_validate_domain_independence() {
        for domain in [
            MockDomain::BlueprintFlow,
            MockDomain::ShaderMaterial,
            MockDomain::GeometryNodes,
        ] {
            let graph = MockGraph::for_domain(domain);
            let mut layout = NodeLayoutCache::new();
            layout.sync_nodes(graph.nodes());
            let mut batch = NodePinGpuBatch::default();
            let cam = GraphCamera::default();
            let visible = Rect::from_min_max(Vec2::new(-200.0, -200.0), Vec2::new(1400.0, 900.0));
            let mut slots = NullSlotWidgetBuilder;
            let interaction = NodePinInteractionState::default();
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
            assert!(!batch.node_surfaces.is_empty(), "{domain:?} must emit nodes");
            assert!(!batch.pins.is_empty(), "{domain:?} must emit 32B pins");
        }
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

            let t0 = Instant::now();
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
                    now: t0,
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
            let full_us = t0.elapsed().as_secs_f64() * 1_000_000.0;
            let s = cache.stats();
            let vram_mb = GraphFrameTelemetry::estimate_vram_bytes(
                batch.node_surfaces.len() as u32,
                batch.pins.len() as u32,
                s.core_segments,
                s.orb_segments,
                (2300, 1600),
            ) as f64
                / (1024.0 * 1024.0);

            // Drag 1 node -> verify incremental k/N upload
            let moved_pos = graph.nodes[0].position + Vec2::new(6.0, 4.0);
            graph.on_command(GraphCommand::MoveNodes(vec![(graph.nodes[0].key, moved_pos)]));
            let t1 = Instant::now();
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
                    now: t1,
                },
            );
            let inc_us = t1.elapsed().as_secs_f64() * 1_000_000.0;
            let inc_s = cache.stats();

            eprintln!(
                "[STRESS {nodes}n/{}w] full={full_us:.0}µs | segs={}/{} orb={} vis_w={}/{} vis_n={}/{} pins={} vram={vram_mb:.2}MB | drag_1: dirty={}/{} inc={inc_us:.0}µs",
                graph.wires.len(),
                s.core_segments,
                s.unculled_core_segments,
                s.orb_segments,
                s.visible_wires,
                s.total_wires,
                batch.visible_nodes,
                graph.nodes.len(),
                batch.pins.len(),
                inc_s.dirty_wires,
                graph.wires.len(),
            );

            assert_eq!(graph.nodes.len(), nodes);
            assert!(inc_s.dirty_wires <= 6);
            assert!(s.core_segments <= s.unculled_core_segments);
        }

        // A/B verification on 2,000 nodes (5,000 wires): culling ON vs OFF, adaptive ON vs OFF, orb_split ON vs OFF.
        let graph = MockGraph::stress_benchmark_nodes(2_000, 2.5);
        let mut layout = NodeLayoutCache::new();
        layout.sync_nodes(graph.nodes());
        let pins = layout.world_pin_positions();

        let mut cache_cull_off = WireGeometryCache::new();
        let mut q_cull_off = WireQualityConfig::high();
        q_cull_off.viewport_culling = false;
        cache_cull_off.sync(
            graph.wires(),
            pins,
            &WireSyncParams {
                visible_world: visible,
                zoom: 1.0,
                style: &style,
                quality: &q_cull_off,
                pointer_up_now: false,
                now: Instant::now(),
            },
        );
        let mut cache_cull_on = WireGeometryCache::new();
        cache_cull_on.sync(
            graph.wires(),
            pins,
            &WireSyncParams {
                visible_world: visible,
                zoom: 1.0,
                style: &style,
                quality: &quality_on,
                pointer_up_now: false,
                now: Instant::now(),
            },
        );
        assert!(
            cache_cull_on.core_segments().len() * 10 < cache_cull_off.core_segments().len(),
            "viewport_culling ON must slash GPU core_segments by >10x"
        );

        let mut cache_fixed = WireGeometryCache::new();
        let mut q_fixed = WireQualityConfig::high();
        q_fixed.adaptive_subdivision = false;
        q_fixed.fixed_segments = 16;
        cache_fixed.sync(
            graph.wires(),
            pins,
            &WireSyncParams {
                visible_world: visible,
                zoom: 0.35,
                style: &style,
                quality: &q_fixed,
                pointer_up_now: false,
                now: Instant::now(),
            },
        );
        let mut cache_adapt = WireGeometryCache::new();
        cache_adapt.sync(
            graph.wires(),
            pins,
            &WireSyncParams {
                visible_world: visible,
                zoom: 0.35,
                style: &style,
                quality: &quality_on,
                pointer_up_now: false,
                now: Instant::now(),
            },
        );
        assert!(
            cache_adapt.stats().unculled_core_segments < cache_fixed.stats().unculled_core_segments,
            "adaptive De Casteljau at 0.35x zoom must emit strictly fewer segments than fixed 16-seg tessellation"
        );
    }
}
