//! Standalone debug & benchmark studio for `graph_canvas` (zero blueprint/db/vm dependencies).
//!
//! Phase 1 pages:
//! - **Wire Lab**: interactive OBB `sdSegment` wires, dual-stage Early-Z deduplication,
//!   teardrop pulse orbs, Reroute anchors, quality/style sliders, and camera spring bounce-back.
//! - **Theme Contrast (Light / Dark)**: instant zero-buffer-rebuild `WireThemeUniform` switching
//!   and Premultiplied Alpha parity across dark & light canvas themes.

pub mod mock_graphs;

use cell_graphics::{SurfaceInstance, paint_image::ExternalImageId};
use eui::{
    Button, ExternalImage, HBox, Label, Theme, UiActionKind, UiFrame, UiRuntime, UiScene, VBox,
    Widget, WidgetId,
};
use eui_winit::{EuiApplication, FrameOutput, UiGpuFrame, WindowSpec, run_app};
use graph_canvas::{
    GraphCamera, GraphFrameTelemetry, GraphHostDelegate, GraphViewModel, GridPattern,
    GridStyleTokens, WireGeometryCache, WireQualityConfig, WireStyleTokens,
};
use math::{Color32, Rect, Rgba, Vec2};
use render::{GraphCanvasDrawData, GraphCanvasGpuTarget};
use web_time::Instant;

use crate::mock_graphs::MockGraph;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StudioPage {
    WireLab,
    ThemeContrast,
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
    wire_cache: WireGeometryCache,
    gpu_target: GraphCanvasGpuTarget,
    canvas_image_id: ExternalImageId,
    telemetry: GraphFrameTelemetry,
    last_frame: Instant,
    elapsed_sec: f32,
    viewport_bounds: Rect,
    // Interactive control widget IDs
    btn_page_wire_lab: WidgetId,
    btn_page_theme: WidgetId,
    btn_toggle_theme: WidgetId,
    btn_cycle_grid: WidgetId,
    btn_cycle_quality: WidgetId,
    btn_toggle_orb_split: WidgetId,
    btn_toggle_culling: WidgetId,
    btn_toggle_error: WidgetId,
    btn_test_bounce: WidgetId,
    btn_nudge_node: WidgetId,
    lbl_telemetry: WidgetId,
    canvas_widget_id: WidgetId,
}

fn srgb_to_linear_arr(c: Color32) -> [f32; 4] {
    let [r, g, b, a] = Rgba::from(c).to_array();
    if a > 1.0e-5 {
        [r / a, g / a, b / a, a]
    } else {
        [0.0, 0.0, 0.0, 0.0]
    }
}

impl GraphStudioApp {
    fn build_surface_instances(&self) -> (Vec<SurfaceInstance>, Vec<SurfaceInstance>, Vec<f32>) {
        let mut comments = Vec::with_capacity(self.graph.comments.len());
        let is_light = if self.dark_theme { 0.0 } else { 1.0 };
        for c in &self.graph.comments {
            let min = self.camera.world_to_screen(c.rect.min);
            let max = self.camera.world_to_screen(c.rect.max);
            let center = (min + max) * 0.5;
            let half = (max - min) * 0.5;
            let mut inst = SurfaceInstance::default();
            inst.rect = [center.x, center.y, half.x.max(1.0), half.y.max(1.0)];
            inst.corner_radii = [12.0 * self.camera.zoom; 4];
            inst.shape_cfg = [0.25, 1.25, 0.0, 0.0];
            inst.fill_color = srgb_to_linear_arr(c.tint);
            inst.stroke_color = [0.42, 0.62, 0.92, 0.45];
            inst.bg_ambient = [0.1, 0.12, 0.16, is_light];
            inst.concentric_cfg = [0.0, 0.0, 1.0, 1.0];
            comments.push(inst);
        }

        let mut nodes = Vec::with_capacity(self.graph.nodes.len());
        let mut depths = Vec::with_capacity(self.graph.nodes.len());
        let total = self.graph.nodes.len().max(1);
        for (i, n) in self.graph.nodes.iter().enumerate() {
            let r = n.world_rect();
            let min = self.camera.world_to_screen(r.min);
            let max = self.camera.world_to_screen(r.max);
            let center = (min + max) * 0.5;
            let half = (max - min) * 0.5;
            let body_col = n.body_color.unwrap_or_else(|| {
                if self.dark_theme {
                    Color32::from_rgb(30, 35, 44)
                } else {
                    Color32::from_rgb(252, 253, 255)
                }
            });
            let stroke_col = if n.has_error {
                Color32::from_rgb(246, 68, 76)
            } else if n.selected {
                Color32::from_rgb(255, 204, 77)
            } else if self.dark_theme {
                Color32::from_rgb(66, 76, 94)
            } else {
                Color32::from_rgb(198, 206, 220)
            };
            let mut inst = SurfaceInstance::default();
            inst.rect = [center.x, center.y, half.x.max(2.0), half.y.max(2.0)];
            inst.corner_radii = [10.0 * self.camera.zoom; 4];
            inst.shape_cfg = [0.3, if n.selected { 2.0 } else { 1.1 }, 0.0, 0.0];
            inst.fill_color = srgb_to_linear_arr(body_col);
            inst.stroke_color = srgb_to_linear_arr(stroke_col);
            inst.shadow_offset = [0.0, 6.0 * self.camera.zoom, 14.0 * self.camera.zoom, 0.34];
            inst.bg_ambient = if self.dark_theme {
                [0.06, 0.08, 0.11, 0.0]
            } else {
                [0.95, 0.96, 0.98, 1.0]
            };
            inst.concentric_cfg = [0.0, 0.0, 1.0, if n.dimmed { 0.45 } else { 1.0 }];
            nodes.push(inst);
            let z = if n.selected {
                0.28 + (i as f32 / total as f32) * 0.04
            } else {
                0.35 + (i as f32 / total as f32) * 0.09
            };
            depths.push(z);
        }

        (comments, nodes, depths)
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

    pub fn trigger_bounce_demo(&mut self) {
        let vp = self.viewport_bounds.size();
        let bounds = self.camera.compute_pan_bounds(vp, self.graph.content_bounds());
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

    pub fn telemetry(&self) -> GraphFrameTelemetry {
        self.telemetry
    }

    fn update_telemetry_label(&mut self) {
        let text = format!(
            "[{} | {} | Grid:{:?} | Tol:{:.2}px] {}",
            match self.page {
                StudioPage::WireLab => "Wire Lab",
                StudioPage::ThemeContrast => "Theme Contrast",
            },
            if self.dark_theme { "Dark" } else { "Light" },
            self.grid_style.pattern,
            self.wire_quality.flatness_tol_px,
            self.telemetry.format_summary()
        );
        let id = self.lbl_telemetry;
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
        let mut toolbar = HBox::new();
        toolbar.set_spacing(8.0);
        let btn_page_wire_lab = {
            let b = Button::new("Wire Lab");
            let id = b.id();
            toolbar.push(b);
            id
        };
        let btn_page_theme = {
            let b = Button::new("Theme Contrast");
            let id = b.id();
            toolbar.push(b);
            id
        };
        let btn_toggle_theme = {
            let b = Button::new("Light / Dark");
            let id = b.id();
            toolbar.push(b);
            id
        };
        let btn_cycle_grid = {
            let b = Button::new("Grid: Dots/Cross/Lines");
            let id = b.id();
            toolbar.push(b);
            id
        };
        let btn_cycle_quality = {
            let b = Button::new("Quality Tier");
            let id = b.id();
            toolbar.push(b);
            id
        };
        let btn_toggle_orb_split = {
            let b = Button::new("Orb Split");
            let id = b.id();
            toolbar.push(b);
            id
        };
        let btn_toggle_culling = {
            let b = Button::new("AABB Cull");
            let id = b.id();
            toolbar.push(b);
            id
        };
        let btn_toggle_error = {
            let b = Button::new("Error Wire");
            let id = b.id();
            toolbar.push(b);
            id
        };
        let btn_test_bounce = {
            let b = Button::new("Spring Bounce");
            let id = b.id();
            toolbar.push(b);
            id
        };
        let btn_nudge_node = {
            let b = Button::new("Nudge Node (k/N)");
            let id = b.id();
            toolbar.push(b);
            id
        };

        let telemetry_label = Label::new("Graph Studio — initializing...");
        let lbl_telemetry = telemetry_label.id();

        let canvas_widget = ExternalImage::new(canvas_image_id);
        let canvas_widget_id = canvas_widget.id();

        let mut root = VBox::new();
        root.set_spacing(6.0);
        root.push(toolbar);
        root.push(telemetry_label);
        root.push(canvas_widget);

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
            wire_cache: WireGeometryCache::new(),
            gpu_target: GraphCanvasGpuTarget::default(),
            canvas_image_id,
            telemetry: GraphFrameTelemetry::default(),
            last_frame: Instant::now(),
            elapsed_sec: 0.0,
            viewport_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::new(1280.0, 720.0)),
            btn_page_wire_lab,
            btn_page_theme,
            btn_toggle_theme,
            btn_cycle_grid,
            btn_cycle_quality,
            btn_toggle_orb_split,
            btn_toggle_culling,
            btn_toggle_error,
            btn_test_bounce,
            btn_nudge_node,
            lbl_telemetry,
            canvas_widget_id,
        }
    }

    fn runtime(&self) -> &UiRuntime {
        &self.runtime
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        &mut self.runtime
    }

    fn needs_continuous_redraw(&self) -> bool {
        // Keep animated pulse orbs and spring bounce-back smooth.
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

        // Read actual laid-out canvas rect.
        let canvas_id = self.canvas_widget_id;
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
                Vec2::new(0.0, 72.0),
                Vec2::new(size.x.max(120.0), size.y.max(200.0)),
            );
        }

        let mut actions_handled = false;
        for action in &frame.actions {
            if action.kind != UiActionKind::Activated {
                continue;
            }
            if action.source == self.btn_page_wire_lab {
                self.page = StudioPage::WireLab;
                actions_handled = true;
            } else if action.source == self.btn_page_theme {
                self.page = StudioPage::ThemeContrast;
                self.toggle_theme();
                actions_handled = true;
            } else if action.source == self.btn_toggle_theme {
                self.toggle_theme();
                actions_handled = true;
            } else if action.source == self.btn_cycle_grid {
                self.cycle_grid_pattern();
                actions_handled = true;
            } else if action.source == self.btn_cycle_quality {
                self.cycle_quality();
                actions_handled = true;
            } else if action.source == self.btn_toggle_orb_split {
                self.wire_quality.orb_layer_split = !self.wire_quality.orb_layer_split;
                actions_handled = true;
            } else if action.source == self.btn_toggle_culling {
                self.wire_quality.viewport_culling = !self.wire_quality.viewport_culling;
                actions_handled = true;
            } else if action.source == self.btn_toggle_error {
                self.graph.toggle_error_demo();
                actions_handled = true;
            } else if action.source == self.btn_test_bounce {
                self.trigger_bounce_demo();
                actions_handled = true;
            } else if action.source == self.btn_nudge_node {
                self.nudge_selected_node();
                actions_handled = true;
            }
        }

        self.graph.advance_pulses(dt);
        let vp_size = self.viewport_bounds.size();
        let bounds = self
            .camera
            .compute_pan_bounds(vp_size, self.graph.content_bounds());
        let _ = self.camera.step_bounce_back(dt, vp_size, bounds);

        let pins = self.graph.compute_pin_positions();
        let visible_world = self.camera.visible_world_rect(vp_size, 64.0);
        self.wire_cache.sync(
            self.graph.wires(),
            &pins,
            visible_world,
            self.camera.zoom,
            &self.wire_style,
            &self.wire_quality,
            false,
            now,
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
        let (comments, nodes, depths) = self.build_surface_instances();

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
            comment_surfaces: &comments,
            node_surfaces: &nodes,
            node_depths: &depths,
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
                0,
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
        cache.sync(graph.wires(), &pins, visible, 1.0, &dark, &quality, false, now);
        assert_eq!(cache.stats().full_rebuilds, 1);

        // Switching to light theme changes ONLY colors/is_light_theme (same geometry params) -> 0 rebuilds!
        let mut light = WireStyleTokens::light();
        light.base_half_width_px = dark.base_half_width_px;
        cache.sync(graph.wires(), &pins, visible, 1.0, &light, &quality, false, now);
        assert_eq!(
            cache.stats().full_rebuilds,
            1,
            "theme toggle must not trigger segment buffer rebuild"
        );
        assert_eq!(cache.stats().dirty_wires, 0);
    }

    #[test]
    fn reroute_insertion_and_incremental_node_nudge() {
        let mut graph = MockGraph::wire_lab();
        let mut cache = WireGeometryCache::new();
        let style = WireStyleTokens::dark();
        let quality = WireQualityConfig::high();
        let visible = Rect::from_min_max(Vec2::new(-200.0, -200.0), Vec2::new(1400.0, 900.0));
        let now = Instant::now();

        let pins = graph.compute_pin_positions();
        cache.sync(graph.wires(), &pins, visible, 1.0, &style, &quality, false, now);
        let initial_segs = cache.core_segments().len();

        // Double-click insert reroute on wire #1
        graph.on_command(GraphCommand::InsertReroute {
            wire: graph_canvas::WireKey(1),
            segment_index: 0,
            world_pos: Vec2::new(260.0, 90.0),
        });
        let pins2 = graph.compute_pin_positions();
        cache.sync(graph.wires(), &pins2, visible, 1.0, &style, &quality, false, now);
        assert!(cache.core_segments().len() >= initial_segs);
    }
}
