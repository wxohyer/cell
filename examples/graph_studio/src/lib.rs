//! Standalone debug & benchmark studio for `graph_canvas` (zero blueprint/db/vm dependencies).
//!
//! Pages:
//! 1. **Wire Lab**: interactive OBB `sdSegment` wires, dual-stage Early-Z deduplication,
//!    teardrop pulse orbs, Reroute anchors, quality/style tokens, and camera spring bounce-back.
//! 2. **Theme Contrast (Light / Dark)**: zero-buffer-rebuild `WireThemeUniform` switching
//!    and Premultiplied Alpha parity.
//! 3. **Multi-Domain Mock Scenes**: Blueprint Flow, Shader Material Graph, Geometry Nodes.
//! 4. **Text Zoom Compare (`ALPHA8` vs `MSDF`)**: zoom-decoupled shaping, `< 8-9px` fade,
//!    and `150ms` settle dual-track mode.
//! 5. **Stress & Telemetry (`200` / `1000` / `5000` wires)**: Draw Calls, Segments, Orb Segs,
//!    Culling, Incremental `k/N` Dirty Upload, Overdraw, and Pin batching.

pub mod mock_graphs;

use cell_graphics::paint_image::ExternalImageId;
use eui::{
    Button, ExternalImage, HBox, Label, Theme, UiActionKind, UiFrame, UiRuntime, UiScene, VBox,
    Widget, WidgetId,
};
use eui_winit::{EuiApplication, FrameOutput, UiGpuFrame, WindowSpec, run_app};
use graph_canvas::{
    GraphCamera, GraphFrameTelemetry, GraphHostDelegate, GraphViewModel, GridPattern,
    GridStyleTokens, NodeBatchParams, NodeLayoutCache, NodePinGpuBatch, NodePinInteractionState,
    NullSlotWidgetBuilder, TabletWireInteraction, TextProjectParams, WireGeometryCache,
    WireQualityConfig, WireStyleTokens, WireSyncParams, ZoomDecoupledTextCache, ZoomTextConfig,
    ZoomTextTrackMode,
};
use math::{Rect, Vec2};
use render::{GraphCanvasDrawData, GraphCanvasGpuTarget};
use web_time::Instant;

use crate::mock_graphs::{MockDomain, MockGraph};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StudioPage {
    WireLab,
    ThemeContrast,
    MultiDomain(MockDomain),
    TextZoomCompare,
    StressBenchmark(usize),
}

/// Grouped toolbar, telemetry label, and canvas viewport widget IDs for [`GraphStudioApp`].
struct StudioToolbarWidgets {
    btn_page_wire_lab: WidgetId,
    btn_page_theme: WidgetId,
    btn_page_domain: WidgetId,
    btn_page_text_zoom: WidgetId,
    btn_stress_200: WidgetId,
    btn_stress_1000: WidgetId,
    btn_stress_5000: WidgetId,
    btn_toggle_theme: WidgetId,
    btn_cycle_grid: WidgetId,
    btn_cycle_quality: WidgetId,
    btn_cycle_text_track: WidgetId,
    btn_toggle_orb_split: WidgetId,
    btn_toggle_culling: WidgetId,
    btn_toggle_error: WidgetId,
    btn_test_bounce: WidgetId,
    btn_nudge_node: WidgetId,
    lbl_telemetry: WidgetId,
    canvas_widget_id: WidgetId,
}

impl StudioToolbarWidgets {
    fn build(canvas_image_id: ExternalImageId) -> (Self, VBox) {
        let mut row1 = HBox::new();
        row1.set_spacing(6.0);
        let push_btn = |row: &mut HBox, title: &str| -> WidgetId {
            let b = Button::new(title);
            let id = b.id();
            row.push(b);
            id
        };

        let btn_page_wire_lab = push_btn(&mut row1, "Wire Lab");
        let btn_page_theme = push_btn(&mut row1, "Theme Contrast");
        let btn_page_domain = push_btn(&mut row1, "Domain: BP/Shader/Geo");
        let btn_page_text_zoom = push_btn(&mut row1, "Text: ALPHA8/MSDF");
        let btn_stress_200 = push_btn(&mut row1, "Stress 200");
        let btn_stress_1000 = push_btn(&mut row1, "Stress 1000");
        let btn_stress_5000 = push_btn(&mut row1, "Stress 5000");

        let mut row2 = HBox::new();
        row2.set_spacing(6.0);
        let btn_toggle_theme = push_btn(&mut row2, "Light / Dark");
        let btn_cycle_grid = push_btn(&mut row2, "Grid Mode");
        let btn_cycle_quality = push_btn(&mut row2, "Quality Tier");
        let btn_cycle_text_track = push_btn(&mut row2, "Text Track");
        let btn_toggle_orb_split = push_btn(&mut row2, "Orb Split");
        let btn_toggle_culling = push_btn(&mut row2, "AABB Cull");
        let btn_toggle_error = push_btn(&mut row2, "Error Wire");
        let btn_test_bounce = push_btn(&mut row2, "Spring Bounce");
        let btn_nudge_node = push_btn(&mut row2, "Nudge Node (k/N)");

        let telemetry_label = Label::new("Graph Studio — initializing...");
        let lbl_telemetry = telemetry_label.id();

        let canvas_widget = ExternalImage::new(canvas_image_id);
        let canvas_widget_id = canvas_widget.id();

        let mut root = VBox::new();
        root.set_spacing(5.0);
        root.push(row1);
        root.push(row2);
        root.push(telemetry_label);
        root.push(canvas_widget);

        let widgets = Self {
            btn_page_wire_lab,
            btn_page_theme,
            btn_page_domain,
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
            btn_toggle_error,
            btn_test_bounce,
            btn_nudge_node,
            lbl_telemetry,
            canvas_widget_id,
        };
        (widgets, root)
    }
}

pub struct GraphStudioApp {
    runtime: UiRuntime,
    page: StudioPage,
    dark_theme: bool,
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
    visible_labels_count: usize,
    last_frame: Instant,
    elapsed_sec: f32,
    viewport_bounds: Rect,
    toolbar: StudioToolbarWidgets,
}

impl GraphStudioApp {
    pub fn switch_page(&mut self, page: StudioPage) {
        self.page = page;
        match page {
            StudioPage::WireLab => {
                self.graph = MockGraph::wire_lab();
                self.camera.zoom = 1.0;
                self.camera.raw_pan = Vec2::new(140.0, 120.0);
                self.camera.render_pan = Vec2::new(140.0, 120.0);
            }
            StudioPage::ThemeContrast => {
                self.toggle_theme();
            }
            StudioPage::MultiDomain(domain) => {
                self.graph = MockGraph::for_domain(domain);
                self.camera.zoom = 1.0;
                self.camera.raw_pan = Vec2::new(110.0, 110.0);
                self.camera.render_pan = Vec2::new(110.0, 110.0);
            }
            StudioPage::TextZoomCompare => {
                self.graph = MockGraph::shader_material_scene();
                self.cycle_text_track();
            }
            StudioPage::StressBenchmark(count) => {
                self.graph = MockGraph::stress_benchmark(count);
                self.camera.zoom = 0.65;
                self.camera.raw_pan = Vec2::new(60.0, 60.0);
                self.camera.render_pan = Vec2::new(60.0, 60.0);
            }
        }
    }

    pub fn toggle_theme(&mut self) {
        self.dark_theme = !self.dark_theme;
        if self.dark_theme {
            self.wire_style = WireStyleTokens::dark();
            self.grid_style = GridStyleTokens::dark();
            let _ = self.runtime.scene_mut().set_theme(Theme::dark());
        } else {
            self.wire_style = WireStyleTokens::light();
            self.grid_style = GridStyleTokens::light();
            let _ = self.runtime.scene_mut().set_theme(Theme::light());
        }
    }

    pub fn cycle_grid_pattern(&mut self) {
        self.grid_style.pattern = match self.grid_style.pattern {
            GridPattern::Dots => GridPattern::Cross,
            GridPattern::Cross => GridPattern::Lines,
            GridPattern::Lines => GridPattern::Dots,
        };
    }

    pub fn cycle_quality(&mut self) {
        self.wire_quality = if self.wire_quality.flatness_tol_px <= 0.8 {
            WireQualityConfig::balanced()
        } else if self.wire_quality.flatness_tol_px <= 1.5 {
            WireQualityConfig::performance()
        } else {
            WireQualityConfig::high()
        };
    }

    pub fn cycle_text_track(&mut self) {
        self.text_config.track_mode = match self.text_config.track_mode {
            ZoomTextTrackMode::MsdfPrimary => ZoomTextTrackMode::Alpha8Legacy,
            ZoomTextTrackMode::Alpha8Legacy => ZoomTextTrackMode::DynamicMsdfStaticAlpha8,
            ZoomTextTrackMode::DynamicMsdfStaticAlpha8 => ZoomTextTrackMode::MsdfPrimary,
        };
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
    }

    pub fn nudge_selected_node(&mut self) {
        if let Some(node) = self.graph.nodes.iter().find(|n| n.selected) {
            let next = node.position + Vec2::new(18.0, 12.0);
            self.graph
                .on_command(graph_canvas::GraphCommand::MoveNodes(vec![(node.key, next)]));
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

    pub fn touch_kit(&self) -> &TabletWireInteraction {
        &self.touch_kit
    }

    pub fn telemetry(&self) -> GraphFrameTelemetry {
        self.telemetry
    }

    fn update_telemetry_label(&mut self) {
        let page_str = match self.page {
            StudioPage::WireLab => "Wire Lab".to_string(),
            StudioPage::ThemeContrast => "Theme Contrast".to_string(),
            StudioPage::MultiDomain(d) => format!("Domain: {}", d.label()),
            StudioPage::TextZoomCompare => format!("Text: {:?}", self.text_config.track_mode),
            StudioPage::StressBenchmark(n) => format!("Stress {n}w"),
        };
        let text = format!(
            "[{page_str} | {} | Grid:{:?} | Zoom:{:.2}x | Pins:{} | Labels:{} | Shapes:{}] {}",
            if self.dark_theme { "Dark" } else { "Light" },
            self.grid_style.pattern,
            self.camera.zoom,
            self.node_batch.pins.len(),
            self.visible_labels_count,
            self.text_cache.shape_invocations(),
            self.telemetry.format_summary()
        );
        let id = self.toolbar.lbl_telemetry;
        let _ = self
            .runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |w| {
                if let Some(lbl) = w.as_any_mut().downcast_mut::<Label>() {
                    lbl.set_text(text);
                }
            });
    }
}

impl EuiApplication for GraphStudioApp {
    fn init() -> Self {
        let canvas_image_id = ExternalImageId::new();
        let (toolbar, root) = StudioToolbarWidgets::build(canvas_image_id);

        let mut scene = UiScene::new(root);
        let _ = scene.set_theme(Theme::dark());
        let runtime = UiRuntime::new(scene);

        let mut camera = GraphCamera::default();
        camera.raw_pan = Vec2::new(140.0, 120.0);
        camera.render_pan = Vec2::new(140.0, 120.0);

        Self {
            runtime,
            page: StudioPage::WireLab,
            dark_theme: true,
            graph: MockGraph::wire_lab(),
            camera,
            wire_style: WireStyleTokens::dark(),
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
            visible_labels_count: 0,
            last_frame: Instant::now(),
            elapsed_sec: 0.0,
            viewport_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::new(1280.0, 720.0)),
            toolbar,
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

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_frame)
            .as_secs_f32()
            .clamp(0.0, 0.05);
        self.last_frame = now;
        self.elapsed_sec += dt;

        let canvas_id = self.toolbar.canvas_widget_id;
        if let Ok(bounds) = self.runtime.scene().with_widget_bounded(
            canvas_id,
            eui::SemanticsLimits::default(),
            |w| w.bounds(),
        ) && bounds.size().x > 1.0
            && bounds.size().y > 1.0
        {
            self.viewport_bounds = bounds;
        } else {
            self.viewport_bounds = Rect::from_min_max(
                Vec2::new(0.0, 108.0),
                Vec2::new(size.x.max(120.0), size.y.max(240.0)),
            );
        }

        let mut actions_handled = false;
        for action in &frame.actions {
            if action.kind != UiActionKind::Activated {
                continue;
            }
            let src = action.source;
            if src == self.toolbar.btn_page_wire_lab {
                self.switch_page(StudioPage::WireLab);
                actions_handled = true;
            } else if src == self.toolbar.btn_page_theme {
                self.switch_page(StudioPage::ThemeContrast);
                actions_handled = true;
            } else if src == self.toolbar.btn_page_domain {
                let next = match self.page {
                    StudioPage::MultiDomain(d) => d.next(),
                    _ => MockDomain::ShaderMaterial,
                };
                self.switch_page(StudioPage::MultiDomain(next));
                actions_handled = true;
            } else if src == self.toolbar.btn_page_text_zoom {
                self.switch_page(StudioPage::TextZoomCompare);
                actions_handled = true;
            } else if src == self.toolbar.btn_stress_200 {
                self.switch_page(StudioPage::StressBenchmark(200));
                actions_handled = true;
            } else if src == self.toolbar.btn_stress_1000 {
                self.switch_page(StudioPage::StressBenchmark(1000));
                actions_handled = true;
            } else if src == self.toolbar.btn_stress_5000 {
                self.switch_page(StudioPage::StressBenchmark(5000));
                actions_handled = true;
            } else if src == self.toolbar.btn_toggle_theme {
                self.toggle_theme();
                actions_handled = true;
            } else if src == self.toolbar.btn_cycle_grid {
                self.cycle_grid_pattern();
                actions_handled = true;
            } else if src == self.toolbar.btn_cycle_quality {
                self.cycle_quality();
                actions_handled = true;
            } else if src == self.toolbar.btn_cycle_text_track {
                self.cycle_text_track();
                actions_handled = true;
            } else if src == self.toolbar.btn_toggle_orb_split {
                self.wire_quality.orb_layer_split = !self.wire_quality.orb_layer_split;
                actions_handled = true;
            } else if src == self.toolbar.btn_toggle_culling {
                self.wire_quality.viewport_culling = !self.wire_quality.viewport_culling;
                actions_handled = true;
            } else if src == self.toolbar.btn_toggle_error {
                self.graph.toggle_error_demo();
                actions_handled = true;
            } else if src == self.toolbar.btn_test_bounce {
                self.trigger_bounce_demo();
                actions_handled = true;
            } else if src == self.toolbar.btn_nudge_node {
                self.nudge_selected_node();
                actions_handled = true;
            }
        }

        // Smooth automatic zoom oscillation on TextZoomCompare page to verify zero re-shaping.
        if self.page == StudioPage::TextZoomCompare {
            self.camera.zoom = 1.05 + 0.65 * (self.elapsed_sec * 1.1).sin();
            self.wire_cache.notify_zoom_changed(self.camera.zoom);
        }

        self.graph.advance_pulses(dt);
        let vp_size = self.viewport_bounds.size();
        let bounds = self
            .camera
            .compute_pan_bounds(vp_size, self.graph.content_bounds());
        let _ = self.camera.step_bounce_back(dt, vp_size, bounds);

        // 1. Sync cached `zoom = 1.0` node & pin geometry (position-only on drags).
        self.node_layout.sync_nodes(self.graph.nodes());
        let visible_world = self.camera.visible_world_rect(vp_size, 64.0);

        // 2. Build culled 96B node surfaces + 32B pin instances + LOD slot widgets (`zoom >= 0.45`).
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

        // 3. Project zoom-decoupled MSDF / ALPHA8 labels with `< 8-9px` smooth fade-out.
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

        // 4. Sync adaptive wire geometry cache with incremental `k / N` dirty tracking.
        self.wire_cache.sync(
            self.graph.wires(),
            self.node_layout.world_pin_positions(),
            &WireSyncParams {
                visible_world,
                zoom: self.camera.zoom,
                style: &self.wire_style,
                quality: &self.wire_quality,
                pointer_up_now: false,
                now,
            },
        );

        self.update_telemetry_label();

        if actions_handled {
            let (base, overlay) = self.runtime.render_split(size);
            FrameOutput::with_overlay(base, overlay, true)
        } else {
            FrameOutput::with_overlay(frame.mesh, frame.overlay_mesh, frame.mesh_changed)
        }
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

        if let Ok(gpu_stats) = self.gpu_target.encode(
            frame.context,
            frame.encoder,
            frame.images,
            self.canvas_image_id,
            &draw_data,
        ) {
            let upload_us = upload_start.elapsed().as_secs_f64() * 1_000_000.0;
            self.telemetry = GraphFrameTelemetry::from_stats(
                self.wire_cache.stats(),
                gpu_stats,
                upload_us,
                self.node_batch.mounted_slot_widgets,
                60.0,
            );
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

            // Simulate dragging 1 node and verify incremental `k / N` dirty upload!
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
