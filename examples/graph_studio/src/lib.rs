//! Standalone debug, visual-comparison, and stress-test studio for `graph_canvas`
//! (zero `blueprint*`, `db`, `cell_project`, or VM/Wasm dependencies).
//!
//! Pages:
//! 1. **Wire Lab**: interactive OBB `sdSegment` wires, dual-stage Early-Z deduplication,
//!    teardrop pulse orbs, Reroute double-click insertion, live `WireStyleTokens` sliders,
//!    and camera spring bounce-back.
//! 2. **Theme Contrast**: dedicated Light/Dark contrast showcase verifying zero-buffer-rebuild
//!    `WireThemeUniform` switching and Premultiplied Alpha parity.
//! 3. **Domain Pages (`Blueprint` / `Shader` / `Geometry`)**: direct-access mock graphs proving
//!    100% domain independence.
//! 4. **Text Zoom Lab**: dedicated side-by-side `MSDF` vs `ALPHA8` comparison with `< 8–9px`
//!    smooth fade-out and `150ms` settle dual-track mode.
//! 5. **Stress & Telemetry (`200` / `1000` / `5000` wires)**: Draw Calls, Segments, Orb Segs,
//!    Culling, Incremental `k / N` Dirty Upload, Overdraw, and Pin batching.

pub mod canvas_widget;
pub mod mock_graphs;

use cell_graphics::paint_image::ExternalImageId;
use eui::{
    Align, Button, FrameContainer, FrameRole, HBox, ItemLayout, Label, LinearSlot, Slider, Theme,
    UiActionKind, UiActionValue, UiFrame, UiRuntime, UiScene, VBox, Widget, WidgetId,
};
use eui_winit::{EuiApplication, FrameOutput, FramePolicy, UiGpuFrame, WindowSpec, run_app};
use graph_canvas::{
    DEFAULT_MAGNETIC_SNAP_RADIUS_PX, DEFAULT_NODE_HEADER_HEIGHT, GraphCamera, GraphCommand,
    GraphFrameTelemetry, GraphHostDelegate, GraphViewModel, GridPattern, GridStyleTokens,
    NodeBatchParams, NodeKey, NodeLayoutCache, NodePinGpuBatch, NodePinInteractionState,
    NullSlotWidgetBuilder, PinKey, ScrollPhase, TabletWireInteraction, TextProjectParams,
    WireGeometryCache, WireKey, WireQualityConfig, WireStyleTokens, WireSyncParams,
    ZoomDecoupledTextCache, ZoomTextConfig, ZoomTextTrackMode,
};
use input::{UiGesture, UiGesturePhase, UiInputEventKind, UiInputFrame, UiInputKey, UiPointerButton};
use math::{Color32, Rect, Vec2};
use render::{GraphCanvasDrawData, GraphCanvasGpuTarget};
use web_time::{Duration, Instant};

use crate::canvas_widget::{
    DiagnosticBadgeOverlay, NodeHeaderOverlay, StudioCanvasOverlay, StudioCanvasWidget,
    TextCompareOverlay, WirePreviewOverlay,
};
use crate::mock_graphs::{MockDomain, MockGraph};

const TELEMETRY_REFRESH_INTERVAL: Duration = Duration::from_millis(250); // 4 Hz throttle
const DOUBLE_CLICK_MAX_INTERVAL: Duration = Duration::from_millis(350);
const DOUBLE_CLICK_MAX_DIST_PX: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StudioPage {
    WireLab,
    ThemeContrast,
    MultiDomain(MockDomain),
    TextZoomCompare,
    StressBenchmark(usize),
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OverlayCacheKey {
    batch: NodeBatchCacheKey,
    page: StudioPage,
    text_track: ZoomTextTrackMode,
    settled_alpha8: bool,
    tablet_mode: bool,
    has_gpu_error: bool,
    wire_full_rebuilds: u64,
}

#[derive(Clone, Copy, Debug)]
enum ActiveCanvasGesture {
    Panning {
        last_local: Vec2,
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

/// Grouped toolbar, parameter sliders, telemetry status bar, and canvas widget IDs.
struct StudioToolbarWidgets {
    // Row 1: Dedicated pages
    btn_page_wire_lab: WidgetId,
    btn_page_theme: WidgetId,
    btn_page_blueprint: WidgetId,
    btn_page_shader: WidgetId,
    btn_page_geometry: WidgetId,
    btn_page_text_zoom: WidgetId,
    btn_stress_200: WidgetId,
    btn_stress_1000: WidgetId,
    btn_stress_5000: WidgetId,
    // Row 2: Live controls
    btn_toggle_theme: WidgetId,
    btn_cycle_grid: WidgetId,
    btn_cycle_quality: WidgetId,
    btn_cycle_text_track: WidgetId,
    btn_toggle_orb_split: WidgetId,
    btn_toggle_culling: WidgetId,
    btn_toggle_tablet: WidgetId,
    btn_toggle_error: WidgetId,
    btn_test_bounce: WidgetId,
    btn_reset_view: WidgetId,
    // Row 3: Real interactive WireStyleTokens sliders
    sld_width: WidgetId,
    sld_feather: WidgetId,
    sld_orb_radius: WidgetId,
    sld_tension: WidgetId,
    lbl_slider_readout: WidgetId,
    // Row 4: Telemetry & error status bar
    lbl_telemetry: WidgetId,
    // Row 5: Remaining-height canvas viewport
    canvas_widget_id: WidgetId,
}

impl StudioToolbarWidgets {
    fn build(canvas_image_id: ExternalImageId, wire_style: &WireStyleTokens) -> (Self, FrameContainer) {
        let push_btn = |row: &mut HBox, title: &str| -> WidgetId {
            let b = Button::new(title);
            let id = b.id();
            row.push(b);
            id
        };

        // Row 1: Dedicated scene pages (explicit, side-effect-free page navigation)
        let mut row1 = HBox::new();
        row1.set_spacing(6.0);
        let btn_page_wire_lab = push_btn(&mut row1, "Wire Lab");
        let btn_page_theme = push_btn(&mut row1, "Theme Contrast");
        let btn_page_blueprint = push_btn(&mut row1, "Blueprint");
        let btn_page_shader = push_btn(&mut row1, "Shader");
        let btn_page_geometry = push_btn(&mut row1, "Geometry");
        let btn_page_text_zoom = push_btn(&mut row1, "Text Zoom Lab");
        let btn_stress_200 = push_btn(&mut row1, "Stress 200");
        let btn_stress_1000 = push_btn(&mut row1, "Stress 1000");
        let btn_stress_5000 = push_btn(&mut row1, "Stress 5000");

        // Row 2: Live feature & rendering controls
        let mut row2 = HBox::new();
        row2.set_spacing(6.0);
        let btn_toggle_theme = push_btn(&mut row2, "Light / Dark");
        let btn_cycle_grid = push_btn(&mut row2, "Grid Mode");
        let btn_cycle_quality = push_btn(&mut row2, "Quality Tier");
        let btn_cycle_text_track = push_btn(&mut row2, "Text Track");
        let btn_toggle_orb_split = push_btn(&mut row2, "Orb Split");
        let btn_toggle_culling = push_btn(&mut row2, "AABB Cull");
        let btn_toggle_tablet = push_btn(&mut row2, "Tablet Kit: OFF");
        let btn_toggle_error = push_btn(&mut row2, "Error Wire");
        let btn_test_bounce = push_btn(&mut row2, "Spring Bounce");
        let btn_reset_view = push_btn(&mut row2, "Reset View");

        // Row 3: Live WireStyleTokens sliders
        let mut row3 = HBox::new();
        row3.set_spacing(10.0);
        let mut push_slider = |label: &str, min: f32, max: f32, initial: f32| -> WidgetId {
            row3.push(Label::new(label));
            let mut s = Slider::new(min, max).with_default_value(initial);
            s.set_value(initial);
            let id = s.id();
            let _ = row3.add_child_with_slot(
                Box::new(s),
                LinearSlot {
                    item: ItemLayout {
                        size: eui::LayoutSize {
                            width: eui::LayoutLength::Pixels(120.0),
                            height: eui::LayoutLength::Auto,
                        },
                        ..ItemLayout::default()
                    },
                    grow: 0.0,
                    cross_align: Align::Center,
                },
            );
            id
        };
        let sld_width = push_slider("Width:", 0.5, 2.8, wire_style.width_scale);
        let sld_feather = push_slider("Feather σ:", 0.4, 3.5, wire_style.feather_sigma_px);
        let sld_orb_radius = push_slider("Orb R:", 3.0, 18.0, wire_style.orb_radius_px);
        let sld_tension = push_slider("Tension:", 0.15, 0.95, wire_style.curve_tension);
        let slider_readout = Label::new(Self::format_slider_readout(wire_style));
        let lbl_slider_readout = slider_readout.id();
        row3.push(slider_readout);

        // Row 4: Telemetry & GPU error status bar
        let telemetry_label = Label::new("Graph Studio — ready");
        let lbl_telemetry = telemetry_label.id();

        // Row 5: Slot-filling interactive canvas widget (fills 100% of remaining viewport height)
        let canvas_widget = StudioCanvasWidget::new(canvas_image_id);
        let canvas_widget_id = canvas_widget.id();

        let mut root = VBox::new();
        root.set_spacing(5.0);
        root.set_padding(Vec2::new(8.0, 6.0));
        root.push(row1);
        root.push(row2);
        root.push(row3);
        root.push(telemetry_label);
        let _ = root.add_child_with_slot(
            Box::new(canvas_widget),
            LinearSlot {
                item: ItemLayout::default(),
                grow: 1.0,
                cross_align: Align::Stretch,
            },
        );

        let backdrop = FrameContainer::themed(FrameRole::Window, Box::new(root));

        let widgets = Self {
            btn_page_wire_lab,
            btn_page_theme,
            btn_page_blueprint,
            btn_page_shader,
            btn_page_geometry,
            btn_page_text_zoom,
            btn_stress_200,
            btn_stress_1000,
            btn_stress_5000,
            btn_toggle_theme,
            btn_cycle_grid,
            btn_cycle_quality,
            btn_cycle_text_track,
            btn_toggle_orb_split,
            btn_toggle_culling,
            btn_toggle_tablet,
            btn_toggle_error,
            btn_test_bounce,
            btn_reset_view,
            sld_width,
            sld_feather,
            sld_orb_radius,
            sld_tension,
            lbl_slider_readout,
            lbl_telemetry,
            canvas_widget_id,
        };
        (widgets, backdrop)
    }

    fn format_slider_readout(style: &WireStyleTokens) -> String {
        format!(
            "W:{:.2}x  σ:{:.2}px  Orb:{:.1}px  T:{:.2}",
            style.width_scale,
            style.feather_sigma_px,
            style.orb_radius_px,
            style.curve_tension
        )
    }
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
    const WARMUP: usize = 12;
    const SAMPLES: usize = 60;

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
            0 => "S1_Stress5000_Steady",
            1 => "S2_Stress5000_ContinuousPan",
            2 => "S3_Stress5000_ContinuousDragNode",
            3 => "S4_Stress5000_ZoomOut022_Pan",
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
    tablet_mode: bool,
    graph: MockGraph,
    camera: GraphCamera,
    wire_style: WireStyleTokens,
    wire_quality: WireQualityConfig,
    grid_style: GridStyleTokens,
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
    last_gpu_error: Option<String>,
    last_telemetry_update: Instant,
    last_telemetry_text: String,
    telemetry_dirty: bool,
    visible_labels_count: usize,
    active_gesture: Option<ActiveCanvasGesture>,
    hovered_wire: Option<WireKey>,
    interaction_rev: u64,
    last_batch_key: Option<NodeBatchCacheKey>,
    last_overlay_key: Option<OverlayCacheKey>,
    last_wire_click: Option<(WireKey, Vec2, Instant)>,
    last_pointer_local: Option<Vec2>,
    touchpad_scrolling: bool,
    pending_pointer_up: bool,
    fps_ema: f32,
    last_frame: Instant,
    elapsed_sec: f32,
    viewport_bounds: Rect,
    toolbar: StudioToolbarWidgets,
    #[cfg(not(target_arch = "wasm32"))]
    autoshot: Option<AutoshotDriver>,
    #[cfg(not(target_arch = "wasm32"))]
    stress_bench: Option<StressBenchDriver>,
}

impl GraphStudioApp {
    pub fn switch_page(&mut self, page: StudioPage) {
        self.page = page;
        self.active_gesture = None;
        self.hovered_wire = None;
        self.interaction_rev = self.interaction_rev.wrapping_add(1);
        self.last_batch_key = None;
        self.last_overlay_key = None;
        self.touch_kit.cancel();
        self.clear_compatibility_highlights();
        match page {
            StudioPage::WireLab => {
                self.graph = MockGraph::wire_lab();
                self.reset_camera_for_current_page();
            }
            StudioPage::ThemeContrast => {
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
            StudioPage::StressBenchmark(count) => {
                self.graph = MockGraph::stress_benchmark(count);
                self.reset_camera_for_current_page();
            }
        }
        self.telemetry_dirty = true;
    }

    pub fn reset_camera_for_current_page(&mut self) {
        match self.page {
            StudioPage::StressBenchmark(_) => {
                self.camera.zoom = 0.65;
                self.camera.raw_pan = Vec2::new(60.0, 60.0);
                self.camera.render_pan = Vec2::new(60.0, 60.0);
            }
            StudioPage::MultiDomain(_) | StudioPage::TextZoomCompare => {
                self.camera.zoom = 1.0;
                self.camera.raw_pan = Vec2::new(90.0, 110.0);
                self.camera.render_pan = Vec2::new(90.0, 110.0);
            }
            StudioPage::WireLab | StudioPage::ThemeContrast => {
                self.camera.zoom = 1.0;
                self.camera.raw_pan = Vec2::new(140.0, 110.0);
                self.camera.render_pan = Vec2::new(140.0, 110.0);
            }
        }
        self.camera.pan_velocity = Vec2::ZERO;
        self.wire_cache.notify_zoom_changed(self.camera.zoom);
        self.telemetry_dirty = true;
    }

    pub fn toggle_theme(&mut self) {
        self.dark_theme = !self.dark_theme;
        // Preserve live slider-tuned geometry params so theme switch touches ONLY WireThemeUniform!
        let prev_w = self.wire_style.width_scale;
        let prev_base = self.wire_style.base_half_width_px;
        let prev_sigma = self.wire_style.feather_sigma_px;
        let prev_orb = self.wire_style.orb_radius_px;
        let prev_tension = self.wire_style.curve_tension;

        let mut next_wire = if self.dark_theme {
            WireStyleTokens::dark()
        } else {
            WireStyleTokens::light()
        };
        next_wire.width_scale = prev_w;
        next_wire.base_half_width_px = prev_base;
        next_wire.feather_sigma_px = prev_sigma;
        next_wire.orb_radius_px = prev_orb;
        next_wire.curve_tension = prev_tension;
        self.wire_style = next_wire;

        let prev_pattern = self.grid_style.pattern;
        self.grid_style = if self.dark_theme {
            GridStyleTokens::dark()
        } else {
            GridStyleTokens::light()
        };
        self.grid_style.pattern = prev_pattern;

        let theme = if self.dark_theme {
            Theme::dark()
        } else {
            Theme::light()
        };
        let _ = self.runtime.scene_mut().set_theme(theme);
        self.telemetry_dirty = true;
    }

    pub fn cycle_grid_pattern(&mut self) {
        self.grid_style.pattern = match self.grid_style.pattern {
            GridPattern::Dots => GridPattern::Cross,
            GridPattern::Cross => GridPattern::Lines,
            GridPattern::Lines => GridPattern::Dots,
        };
        self.telemetry_dirty = true;
    }

    pub fn cycle_quality(&mut self) {
        self.wire_quality = if self.wire_quality.flatness_tol_px <= 0.8 {
            WireQualityConfig::balanced()
        } else if self.wire_quality.flatness_tol_px <= 1.5 {
            WireQualityConfig::performance()
        } else {
            WireQualityConfig::high()
        };
        self.telemetry_dirty = true;
    }

    pub fn cycle_text_track(&mut self) {
        self.text_config.track_mode = match self.text_config.track_mode {
            ZoomTextTrackMode::MsdfPrimary => ZoomTextTrackMode::Alpha8Legacy,
            ZoomTextTrackMode::Alpha8Legacy => ZoomTextTrackMode::DynamicMsdfStaticAlpha8,
            ZoomTextTrackMode::DynamicMsdfStaticAlpha8 => ZoomTextTrackMode::MsdfPrimary,
        };
        self.telemetry_dirty = true;
    }

    pub fn toggle_tablet_mode(&mut self) {
        self.tablet_mode = !self.tablet_mode;
        if !self.tablet_mode {
            self.touch_kit.cancel();
        }
        let label = if self.tablet_mode {
            "Tablet Kit: ON"
        } else {
            "Tablet Kit: OFF"
        };
        let id = self.toolbar.btn_toggle_tablet;
        let _ = self
            .runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |w| {
                if let Some(btn) = w.as_any_mut().downcast_mut::<Button>() {
                    btn.set_label(label);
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

    pub fn wire_style(&self) -> &WireStyleTokens {
        &self.wire_style
    }

    pub fn wire_quality(&self) -> &WireQualityConfig {
        &self.wire_quality
    }

    pub fn grid_style(&self) -> &GridStyleTokens {
        &self.grid_style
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
                        Some(ActiveCanvasGesture::DraggingNode {
                            node,
                            grab_offset_world,
                        }) => {
                            let edge_world =
                                self.camera
                                    .step_edge_auto_pan(local, vp_size, dt, pan_bounds);
                            let target_world =
                                self.camera.screen_to_world(local) - grab_offset_world + edge_world;
                            self.graph
                                .on_command(GraphCommand::MoveNodes(vec![(node, target_world)]));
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

                    // 1. Check open tablet Port Picker popup buttons first.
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

                    // 2. Hit-test pins (wire drag or Tap-to-Connect).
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
                        self.interaction_rev = self.interaction_rev.wrapping_add(1);
                        continue;
                    }

                    // 3. Hit-test nodes (select + begin incremental drag).
                    if let Some(node_key) = self.hit_test_node_local(local) {
                        self.graph.on_command(GraphCommand::Select {
                            nodes: vec![node_key],
                            wires: Vec::new(),
                        });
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

                    // 4. Hit-test wires (select, or double-click to insert Reroute anchor).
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
                            self.last_wire_click = Some((hit.wire, local, now));
                        }
                        self.telemetry_dirty = true;
                        continue;
                    }

                    // 5. Empty canvas -> clear selection & begin camera pan drag.
                    self.graph.on_command(GraphCommand::Select {
                        nodes: Vec::new(),
                        wires: Vec::new(),
                    });
                    self.touch_kit.cancel();
                    self.clear_compatibility_highlights();
                    self.camera.begin_pan_drag();
                    self.active_gesture = Some(ActiveCanvasGesture::Panning { last_local: local });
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
                        Some(ActiveCanvasGesture::DraggingNode { .. }) => {
                            self.wire_cache.notify_pointer_up();
                            self.telemetry_dirty = true;
                        }
                        Some(ActiveCanvasGesture::DraggingWire {
                            source_pin,
                            current_local,
                            ..
                        }) => {
                            if self.tablet_mode {
                                // Short tap without movement arms Tap-to-Connect!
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
                            } else if let Some((target_pin, _)) =
                                self.hit_test_pin_local(current_local, 18.0)
                                && self.graph.can_connect(source_pin, target_pin).is_allowed()
                            {
                                self.graph.on_command(GraphCommand::ConnectPins {
                                    from: source_pin,
                                    to: target_pin,
                                });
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
                        } else {
                            ScrollPhase::Momentum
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
                    self.touch_kit.cancel();
                    self.clear_compatibility_highlights();
                    self.interaction_rev = self.interaction_rev.wrapping_add(1);
                    self.telemetry_dirty = true;
                }
                _ => {}
            }
        }
    }

    fn update_slider_readout_label(&mut self) {
        let text = StudioToolbarWidgets::format_slider_readout(&self.wire_style);
        let id = self.toolbar.lbl_slider_readout;
        let _ = self
            .runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |w| {
                if let Some(lbl) = w.as_any_mut().downcast_mut::<Label>() {
                    lbl.set_text(text);
                }
            });
    }

    fn update_telemetry_label_if_needed(&mut self, now: Instant) -> bool {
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
            StudioPage::StressBenchmark(n) => format!("Stress {n}w"),
        };
        let text = if let Some(err) = &self.last_gpu_error {
            format!("[GPU ERROR] {err} | {page_str}")
        } else {
            format!(
                "[{page_str} | {} | Grid:{:?} | Zoom:{:.2}x | Pins:{} | Labels:{} | Shapes:{} | {:.0} FPS] {}",
                if self.dark_theme { "Dark" } else { "Light" },
                self.grid_style.pattern,
                self.camera.zoom,
                self.node_batch.pins.len(),
                self.visible_labels_count,
                self.text_cache.shape_invocations(),
                self.fps_ema,
                self.telemetry.format_summary()
            )
        };
        self.telemetry_dirty = false;
        self.last_telemetry_update = now;
        if text == self.last_telemetry_text {
            return false;
        }
        self.last_telemetry_text = text.clone();
        let id = self.toolbar.lbl_telemetry;
        let _ = self
            .runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |w| {
                if let Some(lbl) = w.as_any_mut().downcast_mut::<Label>() {
                    lbl.set_text(text);
                }
            });
        true
    }

    fn build_canvas_overlay(&self, visible_world: Rect, labels: Vec<graph_canvas::ProjectedGraphLabel>) -> StudioCanvasOverlay {
        let mut node_headers = Vec::with_capacity(self.node_batch.visible_nodes);
        let zoom = self.camera.zoom;
        for node in self.graph.nodes() {
            let r = node.world_rect();
            if r.max.x < visible_world.min.x
                || r.min.x > visible_world.max.x
                || r.max.y < visible_world.min.y
                || r.min.y > visible_world.max.y
            {
                continue;
            }
            let min = self.camera.world_to_screen(r.min);
            let max = self
                .camera
                .world_to_screen(Vec2::new(r.max.x, r.min.y + DEFAULT_NODE_HEADER_HEIGHT));
            node_headers.push(NodeHeaderOverlay {
                screen_rect: Rect::from_min_max(min, max),
                corner_radius: (10.0 * zoom).clamp(2.0, 14.0),
                color: node.header_color,
                opacity: if node.dimmed { 0.45 } else { 0.96 },
            });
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

        // Wire drag preview + tablet 4-piece overlays
        let mut wire_preview = None;
        let mut tablet_finger_and_reticle = None;
        let mut magnetic_snap_ring = None;

        if let Some(ActiveCanvasGesture::DraggingWire {
            source_pin,
            source_color,
            current_local,
        }) = self.active_gesture
            && let Some(&world_start) = self.node_layout.world_pin_positions().get(&source_pin)
        {
            let start_screen = self.camera.world_to_screen(world_start);
            let end_screen = if self.tablet_mode {
                self.touch_kit.reticle_screen_pos.unwrap_or(current_local)
            } else {
                current_local
            };
            let valid = if self.tablet_mode {
                self.touch_kit
                    .bubble
                    .as_ref()
                    .is_none_or(|b| b.decision.is_allowed())
            } else {
                self.interaction
                    .hovered_pin
                    .is_none_or(|p| self.interaction.compatible_pins.contains(&p))
            };
            wire_preview = Some(WirePreviewOverlay {
                start_screen,
                end_screen,
                color: source_color,
                valid,
                tension: self.wire_style.curve_tension,
            });
            if self.tablet_mode {
                tablet_finger_and_reticle = Some((current_local, end_screen));
                magnetic_snap_ring = Some((end_screen, DEFAULT_MAGNETIC_SNAP_RADIUS_PX));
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
                "Wire Lab · Drag nodes (k/N dirty) · Drag pins to connect · Double-click wire to insert Reroute · Wheel/Pinch zoom".into()
            }
            StudioPage::ThemeContrast => format!(
                "Theme Contrast ({}) · Click 'Light / Dark' to verify zero-buffer-rebuild WireThemeUniform switch (rebuilds={})",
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
            StudioPage::StressBenchmark(n) => format!(
                "Stress Benchmark: {n} Wires · Drag any node to observe incremental k/{n} dirty upload"
            ),
        });

        StudioCanvasOverlay {
            dark_theme: self.dark_theme,
            node_headers,
            labels,
            diagnostics,
            wire_preview,
            tablet_finger_and_reticle,
            magnetic_snap_ring,
            pin_bubble: self.touch_kit.bubble.clone(),
            port_picker: self.touch_kit.port_picker.clone(),
            text_compare,
            page_banner,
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
                driver.completed.store(false, std::sync::atomic::Ordering::Release);
                driver.step += 1;
                let step = driver.step;
                driver.wait_frames = match step {
                    5 => 45,
                    6 => 2,
                    _ => 5,
                };
                match step {
                    1 => {
                        // Switch to Light theme + Theme Contrast page
                        self.switch_page(StudioPage::ThemeContrast);
                        self.toggle_theme();
                        self.grid_style.pattern = GridPattern::Lines;
                    }
                    2 => {
                        // Back to Dark + Shader Material domain + tweak sliders
                        self.toggle_theme();
                        self.grid_style.pattern = GridPattern::Dots;
                        self.wire_style.width_scale = 1.45;
                        self.wire_style.orb_radius_px = 11.0;
                        self.update_slider_readout_label();
                        self.switch_page(StudioPage::MultiDomain(MockDomain::ShaderMaterial));
                    }
                    3 => {
                        // Geometry Nodes domain + drag a node + verify k/N dirty
                        self.switch_page(StudioPage::MultiDomain(MockDomain::GeometryNodes));
                        let pos = self.graph.nodes[1].position + Vec2::new(36.0, 28.0);
                        self.graph
                            .on_command(GraphCommand::MoveNodes(vec![(self.graph.nodes[1].key, pos)]));
                    }
                    4 => {
                        // Text Zoom Compare page
                        self.switch_page(StudioPage::TextZoomCompare);
                        self.camera.zoom = 1.35;
                    }
                    5 => {
                        // Stress 5000 wires steady-state (run 45 frames to settle real FPS EMA)
                        self.switch_page(StudioPage::StressBenchmark(5000));
                    }
                    6 => {
                        // Stress 5000 wires + drag 1 node (verify 3/5000 incremental upload & >=60Hz)
                        let pos = self.graph.nodes[0].position + Vec2::new(18.0, 12.0);
                        self.graph
                            .on_command(GraphCommand::MoveNodes(vec![(self.graph.nodes[0].key, pos)]));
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
            self.switch_page(StudioPage::StressBenchmark(5000));
            return;
        }
        let phase = bench.phase;
        let f = bench.frame_in_phase;
        match phase {
            0 => {
                // Steady state with live pulse orbs
            }
            1 => {
                // Smooth continuous pan every single frame
                let t = f as f32 * 0.08;
                let pan = Vec2::new(-300.0 - t.sin() * 240.0, -180.0 - t.cos() * 140.0);
                self.camera.raw_pan = pan;
                self.camera.render_pan = pan;
            }
            2 => {
                // Continuous single-node drag every single frame (k=3/5000 incremental upload)
                let t = f as f32 * 0.14;
                let base = Vec2::new(0.0, 0.0);
                let pos = base + Vec2::new(t.sin() * 35.0, t.cos() * 25.0);
                self.graph
                    .on_command(GraphCommand::MoveNodes(vec![(self.graph.nodes[0].key, pos)]));
            }
            3 => {
                // Macro zoom-out (zoom = 0.22, ~1500+ visible wires) + continuous pan
                if f == 0 {
                    self.camera.zoom = 0.22;
                    self.wire_cache.notify_zoom_changed(0.22);
                    self.pending_pointer_up = true;
                }
                let t = f as f32 * 0.06;
                let pan = Vec2::new(40.0 - t * 6.0, 40.0 - t * 3.0);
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
            if bench.phase >= 4 {
                std::process::exit(if self.last_gpu_error.is_some() { 1 } else { 0 });
            }
            if bench.phase == 2 {
                // Reset camera back to Stress 5000 default for node drag benchmark
                self.reset_camera_for_current_page();
            }
        }
    }
}

impl EuiApplication for GraphStudioApp {
    fn init() -> Self {
        let canvas_image_id = ExternalImageId::new();
        let wire_style = WireStyleTokens::dark();
        let (toolbar, root) = StudioToolbarWidgets::build(canvas_image_id, &wire_style);

        let mut scene = UiScene::new(root);
        let _ = scene.set_theme(Theme::dark());
        let runtime = UiRuntime::new(scene);

        let mut camera = GraphCamera::default();
        camera.raw_pan = Vec2::new(140.0, 110.0);
        camera.render_pan = Vec2::new(140.0, 110.0);

        let now = Instant::now();
        Self {
            runtime,
            page: StudioPage::WireLab,
            dark_theme: true,
            tablet_mode: false,
            graph: MockGraph::wire_lab(),
            camera,
            wire_style,
            wire_quality: WireQualityConfig::high(),
            grid_style: GridStyleTokens::dark(),
            text_config: ZoomTextConfig::default(),
            node_layout: NodeLayoutCache::new(),
            node_batch: NodePinGpuBatch::default(),
            interaction: NodePinInteractionState::default(),
            text_cache: ZoomDecoupledTextCache::new(),
            touch_kit: TabletWireInteraction::default(),
            wire_cache: WireGeometryCache::new(),
            gpu_target: GraphCanvasGpuTarget::default(),
            canvas_image_id,
            telemetry: GraphFrameTelemetry::default(),
            last_gpu_error: None,
            last_telemetry_update: now,
            last_telemetry_text: String::new(),
            telemetry_dirty: true,
            visible_labels_count: 0,
            active_gesture: None,
            hovered_wire: None,
            interaction_rev: 0,
            last_batch_key: None,
            last_overlay_key: None,
            last_wire_click: None,
            last_pointer_local: None,
            touchpad_scrolling: false,
            pending_pointer_up: false,
            fps_ema: 60.0,
            last_frame: now,
            elapsed_sec: 0.0,
            viewport_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            toolbar,
            #[cfg(not(target_arch = "wasm32"))]
            autoshot: AutoshotDriver::from_env(),
            #[cfg(not(target_arch = "wasm32"))]
            stress_bench: StressBenchDriver::from_env(),
        }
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

        // Dispatch canvas interactions inside the laid-out viewport rect before EUI update.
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
            0 => "01_wire_lab_dark.png",
            1 => "02_theme_contrast_light.png",
            2 => "03_shader_domain_sliders.png",
            3 => "04_geometry_domain_drag.png",
            4 => "05_text_zoom_compare.png",
            5 => "06_stress_5000_steady.png",
            6 => "07_stress_5000_drag.png",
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

        // Read the exact real laid-out canvas bounds from VBox LinearSlot — ZERO hardcoded fallback!
        let canvas_id = self.toolbar.canvas_widget_id;
        if let Ok(bounds) = self.runtime.scene().with_widget_bounded(
            canvas_id,
            eui::SemanticsLimits::default(),
            |w| w.bounds(),
        ) {
            self.viewport_bounds = bounds;
        }

        let mut ui_mutated = false;
        let mut slider_mutated = false;

        for action in &frame.actions {
            let src = action.source;
            if action.kind == UiActionKind::Activated {
                if src == self.toolbar.btn_page_wire_lab {
                    self.switch_page(StudioPage::WireLab);
                    ui_mutated = true;
                } else if src == self.toolbar.btn_page_theme {
                    self.switch_page(StudioPage::ThemeContrast);
                    ui_mutated = true;
                } else if src == self.toolbar.btn_page_blueprint {
                    self.switch_page(StudioPage::MultiDomain(MockDomain::BlueprintFlow));
                    ui_mutated = true;
                } else if src == self.toolbar.btn_page_shader {
                    self.switch_page(StudioPage::MultiDomain(MockDomain::ShaderMaterial));
                    ui_mutated = true;
                } else if src == self.toolbar.btn_page_geometry {
                    self.switch_page(StudioPage::MultiDomain(MockDomain::GeometryNodes));
                    ui_mutated = true;
                } else if src == self.toolbar.btn_page_text_zoom {
                    self.switch_page(StudioPage::TextZoomCompare);
                    ui_mutated = true;
                } else if src == self.toolbar.btn_stress_200 {
                    self.switch_page(StudioPage::StressBenchmark(200));
                    ui_mutated = true;
                } else if src == self.toolbar.btn_stress_1000 {
                    self.switch_page(StudioPage::StressBenchmark(1000));
                    ui_mutated = true;
                } else if src == self.toolbar.btn_stress_5000 {
                    self.switch_page(StudioPage::StressBenchmark(5000));
                    ui_mutated = true;
                } else if src == self.toolbar.btn_toggle_theme {
                    self.toggle_theme();
                    ui_mutated = true;
                } else if src == self.toolbar.btn_cycle_grid {
                    self.cycle_grid_pattern();
                    ui_mutated = true;
                } else if src == self.toolbar.btn_cycle_quality {
                    self.cycle_quality();
                    ui_mutated = true;
                } else if src == self.toolbar.btn_cycle_text_track {
                    self.cycle_text_track();
                    ui_mutated = true;
                } else if src == self.toolbar.btn_toggle_orb_split {
                    self.wire_quality.orb_layer_split = !self.wire_quality.orb_layer_split;
                    self.telemetry_dirty = true;
                    ui_mutated = true;
                } else if src == self.toolbar.btn_toggle_culling {
                    self.wire_quality.viewport_culling = !self.wire_quality.viewport_culling;
                    self.telemetry_dirty = true;
                    ui_mutated = true;
                } else if src == self.toolbar.btn_toggle_tablet {
                    self.toggle_tablet_mode();
                    ui_mutated = true;
                } else if src == self.toolbar.btn_toggle_error {
                    self.graph.toggle_error_demo();
                    self.telemetry_dirty = true;
                    ui_mutated = true;
                } else if src == self.toolbar.btn_test_bounce {
                    self.trigger_bounce_demo();
                    ui_mutated = true;
                } else if src == self.toolbar.btn_reset_view {
                    self.reset_camera_for_current_page();
                    ui_mutated = true;
                }
            } else if matches!(
                action.kind,
                UiActionKind::ValueChanged | UiActionKind::Moved | UiActionKind::EditConfirmed
            ) && let UiActionValue::Number(val) = action.value
            {
                let val = val as f32;
                if src == self.toolbar.sld_width {
                    self.wire_style.width_scale = val;
                    slider_mutated = true;
                } else if src == self.toolbar.sld_feather {
                    self.wire_style.feather_sigma_px = val;
                    slider_mutated = true;
                } else if src == self.toolbar.sld_orb_radius {
                    self.wire_style.orb_radius_px = val;
                    slider_mutated = true;
                } else if src == self.toolbar.sld_tension {
                    self.wire_style.curve_tension = val;
                    slider_mutated = true;
                }
            }
        }

        if slider_mutated {
            self.update_slider_readout_label();
            self.telemetry_dirty = true;
            ui_mutated = true;
        }

        self.graph.advance_pulses(dt);
        let vp_size = self.viewport_bounds.size();
        let bounds = self
            .camera
            .compute_pan_bounds(vp_size, self.graph.content_bounds());
        let _ = self.camera.step_bounce_back(dt, vp_size, bounds);

        let rev = self.graph.revision();

        // 1. Sync cached `zoom = 1.0` node & pin geometry (`O(1)` skip when revision unchanged).
        self.node_layout
            .sync_nodes_with_revision(rev, self.graph.nodes());
        let visible_world = if vp_size.x > 1.0 && vp_size.y > 1.0 {
            self.camera.visible_world_rect(vp_size, 64.0)
        } else {
            Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
        };

        // 2. Build culled 96B node surfaces + 32B pin instances only when camera/graph/interaction changed.
        let batch_key = NodeBatchCacheKey {
            graph_revision: rev,
            zoom_bits: self.camera.zoom.to_bits(),
            pan_x_bits: self.camera.render_pan.x.to_bits(),
            pan_y_bits: self.camera.render_pan.y.to_bits(),
            vp_w_bits: vp_size.x.to_bits(),
            vp_h_bits: vp_size.y.to_bits(),
            dark_theme: self.dark_theme,
            interaction_rev: self.interaction_rev,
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

        // 4. Project zoom-decoupled MSDF / ALPHA8 labels & rebuild canvas overlay ONLY when inputs changed.
        let _ = self
            .text_cache
            .observe_zoom(self.camera.zoom, &self.text_config, now);
        let overlay_key = OverlayCacheKey {
            batch: batch_key,
            page: self.page,
            text_track: self.text_config.track_mode,
            settled_alpha8: self.text_cache.is_settled_alpha8(),
            tablet_mode: self.tablet_mode,
            has_gpu_error: self.last_gpu_error.is_some(),
            wire_full_rebuilds: self.wire_cache.stats().full_rebuilds,
        };
        let mut canvas_overlay_changed = false;
        if self.last_overlay_key != Some(overlay_key) {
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
        }

        // 5. Refresh telemetry / GPU error status bar cleanly (throttled ~8 Hz or immediate on change).
        let label_changed = self.update_telemetry_label_if_needed(now);

        let output = if ui_mutated || label_changed || canvas_overlay_changed {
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

        let draw_data = GraphCanvasDrawData {
            bounds: self.viewport_bounds,
            scale_factor: frame.scale_factor,
            time_sec: self.elapsed_sec,
            camera: camera_uniform,
            grid: grid_uniform,
            wire_theme,
            core_wire_segments: self.wire_cache.core_segments(),
            dirty_wire_ranges: self.wire_cache.dirty_core_ranges(),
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
                if self.last_gpu_error.take().is_some() {
                    self.telemetry_dirty = true;
                }
                let upload_us = upload_start.elapsed().as_secs_f64() * 1_000_000.0;
                let prev_total = self.telemetry.total_wires;
                let prev_dirty = self.telemetry.dirty_wires_uploaded;
                let prev_dc = self.telemetry.draw_calls;
                self.telemetry = GraphFrameTelemetry::from_stats(
                    self.wire_cache.stats(),
                    gpu_stats,
                    upload_us,
                    self.node_batch.mounted_slot_widgets,
                    self.fps_ema,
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
        WindowSpec::new("Graph Studio — graph_canvas 调试与压测台", (1480, 920))
            .with_min_size(960, 640)
            .with_title_bar_overlay(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use graph_canvas::GraphCommand;

    #[test]
    fn canvas_widget_fills_remaining_viewport_height_without_zero_height_bug() {
        let mut app = GraphStudioApp::init();
        let window_size = Vec2::new(1440.0, 900.0);
        let input = UiInputFrame::default();
        let frame = app.update(&input, window_size);
        let _ = app.process_frame(frame, window_size);

        let bounds = app.viewport_bounds();
        assert!(
            bounds.size().x >= 1350.0,
            "canvas width must fill window width, got {:?}",
            bounds.size()
        );
        assert!(
            bounds.size().y >= 600.0,
            "canvas height must fill remaining viewport height (not 0px!), got {:?}",
            bounds.size()
        );
        assert!(
            app.visible_labels_count > 0,
            "projected canvas text labels must be emitted and rendered"
        );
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
    fn stress_benchmarks_200_1000_5000_wires_telemetry() {
        let style = WireStyleTokens::dark();
        let quality = WireQualityConfig::high();
        let visible = Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(1440.0, 900.0));

        for &target in &[200usize, 1000, 5000] {
            let mut graph = MockGraph::stress_benchmark(target);
            let mut layout = NodeLayoutCache::new();
            let mut cache = WireGeometryCache::new();
            let mut batch = NodePinGpuBatch::default();
            let cam = GraphCamera::default();
            let mut slots = NullSlotWidgetBuilder;
            let interaction = NodePinInteractionState::default();

            let t0 = Instant::now();
            layout.sync_nodes(graph.nodes());
            cache.sync(
                graph.wires(),
                layout.world_pin_positions(),
                &WireSyncParams {
                    visible_world: visible,
                    zoom: cam.zoom,
                    style: &style,
                    quality: &quality,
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
            let full_stats = cache.stats();

            let moved_pos = graph.nodes[0].position + Vec2::new(4.0, 3.0);
            graph.on_command(GraphCommand::MoveNodes(vec![(graph.nodes[0].key, moved_pos)]));
            let t1 = Instant::now();
            layout.sync_nodes(graph.nodes());
            cache.sync(
                graph.wires(),
                layout.world_pin_positions(),
                &WireSyncParams {
                    visible_world: visible,
                    zoom: cam.zoom,
                    style: &style,
                    quality: &quality,
                    pointer_up_now: false,
                    now: t1,
                },
            );
            let inc_us = t1.elapsed().as_secs_f64() * 1_000_000.0;
            let inc_stats = cache.stats();

            eprintln!(
                "[STRESS {target}w] full_sync={full_us:.0}µs segs={} orb_segs={} visible_w={}/{} culled_w={} visible_n={}/{} pins={} overdraw={:.3}x | drag_1_node: dirty={}/{target} inc_sync={inc_us:.0}µs",
                full_stats.core_segments,
                full_stats.orb_segments,
                full_stats.visible_wires,
                full_stats.total_wires,
                full_stats.culled_wires,
                batch.visible_nodes,
                graph.nodes.len(),
                batch.pins.len(),
                full_stats.estimated_overdraw,
                inc_stats.dirty_wires,
            );

            assert_eq!(full_stats.total_wires, target);
            assert!(
                inc_stats.dirty_wires <= 6,
                "dragging 1 node must touch only connected k wires, got {}/{}",
                inc_stats.dirty_wires,
                target
            );
            assert_eq!(layout.position_only_updates(), 1);
            assert!(
                full_stats.orb_segments < full_stats.core_segments,
                "decoupled orb layer must be strictly smaller than core segments"
            );
        }
    }
}
