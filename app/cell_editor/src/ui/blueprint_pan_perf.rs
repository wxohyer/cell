//! Opt-in whole-editor pan benchmark. Uses real Project Commands and semantic input.
//! `CELL_BLUEPRINT_PAN_REPORT=/tmp/pan.json cargo test --locked --profile perf -p
//! cell_editor --lib blueprint_pan_performance -- --ignored --nocapture --test-threads=1`
//! GPU completion includes driver scheduling/wait overhead; it is not input-to-photon.
use super::*;
use crate::command::ProjectSelection;
use blueprint_editor::{BlueprintEditor, BlueprintNode, NodeId, NodeTemplate};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[path = "blueprint_pan_capture.rs"]
mod evidence;
#[path = "blueprint_gpu_timing.rs"]
mod gpu_timing;

const WIDTH: u32 = 1600;
const HEIGHT: u32 = 1000;
const SIZE: Vec2 = Vec2::new(WIDTH as f32, HEIGHT as f32);
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

fn settle(app: &mut CellEditor, outcome: Option<ProjectControllerOutcome>) {
    if let Some(outcome) = outcome {
        assert!(outcome.error_code.is_none(), "{outcome:?}");
        app.apply_project_outcome(outcome);
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(outcome) = app.project_controller.poll_async_without_publication() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        }
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
        if !app.project_controller.has_pending_operation()
            && !app.project_controller.has_pending_author_operation()
            && !app.project_controller.has_pending_publication()
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "performance fixture did not settle"
        );
        std::thread::yield_now();
    }
}
pub(super) fn fixture() -> (tempfile::TempDir, CellEditor) {
    let temporary = tempfile::tempdir().unwrap();
    let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
        eui_winit::PlatformKind::Windows,
    ));
    app.project_controller
        .set_user_state_root_for_test(temporary.path().join("user-state"));
    let outcome = app
        .project_controller
        .create_project(ProjectSelection::NativePath(
            temporary
                .path()
                .join("pan.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut app, Some(outcome));
    let mut graph = BlueprintEditor::new();
    let mut nodes = Vec::new();
    for index in 0u128..200 {
        let id = NodeId::from_bytes((index + 1).to_be_bytes()).unwrap();
        let node = BlueprintNode::new(
            id,
            if index == 0 {
                NodeTemplate::BeginPlay
            } else {
                NodeTemplate::PrintString
            },
            Vec2::new((index % 20) as f32 * 290., (index / 20) as f32 * 300.),
        );
        graph.nodes.push(node);
        nodes.push(id);
    }
    for (index, pair) in nodes.windows(2).enumerate() {
        graph
            .connect(pair[0], if index == 0 { 0 } else { 7 }, pair[1], 0)
            .unwrap();
    }
    graph
        .to_graph_data()
        .expect("benchmark fixture must encode to valid graph data")
        .validate(blueprint_editor::DefinitionLimits::default())
        .expect("benchmark fixture must pass definition validation");
    let project = app.project_controller.current_project_id().unwrap();
    let outcome = app.project_controller.handle(
        "project",
        ProjectExplorerAction::ImportFiles {
            destination_key: project.to_string(),
            files: vec![eui_components::ProjectExplorerImportFile {
                name: "Pan 200.bp".into(),
                bytes: crate::run_compile::test_support::encode_graph_for_import(&graph),
            }],
        },
    );
    settle(&mut app, Some(outcome));
    // Publish imported fixture resources before the measured no-author-write
    // interval; selection is not an explicit document-open intent.
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    let asset = app
        .project_controller
        .automation_session()
        .unwrap()
        .current_catalog()
        .unwrap()
        .assets
        .values()
        .find(|asset| asset.path.as_str().rsplit('/').next() == Some("Pan 200.bp"))
        .unwrap()
        .id;
    let opened = app.project_controller.open_document(project, asset);
    settle(&mut app, Some(opened));
    app.blueprint_views
        .fit_canvas(app.declarative.runtime_mut().scene_mut());
    settle(&mut app, None);
    let graph = &app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document;
    assert_eq!(graph.nodes.len(), 200);
    assert_eq!(graph.connections.len(), 199);
    (temporary, app)
}
fn manager(app: &CellEditor) -> input::InputManager {
    let mut manager = input::InputManager::new();
    manager
        .apply_config(CellEditorCommandRegistry::new().input_config())
        .unwrap();
    let geometry = app.blueprint_views.canvas_geometry().unwrap();
    let point = (geometry.bounds.min + geometry.bounds.max) * 0.5;
    manager.handle_window_event(&winit::event::WindowEvent::CursorMoved {
        device_id: winit::event::DeviceId::dummy(),
        position: winit::dpi::PhysicalPosition::new(f64::from(point.x), f64::from(point.y)),
    });
    manager
}
fn pan_input(
    manager: &mut input::InputManager,
    index: usize,
    drag_point: Option<&mut Vec2>,
) -> input::InputFrame {
    // Closed 120-frame orbit: exercise both directions without progressively panning off the graph.
    let sign = if index % 120 < 60 { 1. } else { -1. };
    if let Some(point) = drag_point {
        *point += Vec2::new(sign as f32 * 0.5, sign as f32 * 0.25);
        manager.handle_window_event(&winit::event::WindowEvent::CursorMoved {
            device_id: winit::event::DeviceId::dummy(),
            position: winit::dpi::PhysicalPosition::new(f64::from(point.x), f64::from(point.y)),
        });
    } else {
        manager.handle_window_event(&winit::event::WindowEvent::MouseWheel {
            device_id: winit::event::DeviceId::dummy(),
            delta: winit::event::MouseScrollDelta::PixelDelta(winit::dpi::PhysicalPosition::new(
                sign * 0.5,
                sign * 0.25,
            )),
            phase: winit::event::TouchPhase::Moved,
        });
    }
    manager.next_frame_with_delta(0.)
}
fn statistics(values: &[f64]) -> Value {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let percentile = |p: f64| sorted[((sorted.len() as f64 * p).ceil() as usize).saturating_sub(1)];
    json!({"p50": percentile(0.5), "p95": percentile(0.95), "p99": percentile(0.99), "max": sorted.last().unwrap(), "mean": sorted.iter().sum::<f64>() / sorted.len() as f64})
}
fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.
}

fn observe_gpu_completion(ctx: &render::RenderContext<'_>) {
    use std::sync::atomic::{AtomicBool, Ordering};
    let completed = Arc::new(AtomicBool::new(false));
    let signal = Arc::clone(&completed);
    ctx.queue()
        .on_submitted_work_done(move || signal.store(true, Ordering::Release));
    let started = Instant::now();
    while !completed.load(Ordering::Acquire) {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "GPU completion callback timed out after 20 seconds"
        );
        ctx.device().poll(wgpu::PollType::Poll).unwrap();
        if !completed.load(Ordering::Acquire) {
            std::thread::yield_now();
        }
    }
}

fn trace_layout(app: &CellEditor, phase: &str) {
    fn visit(widget: &dyn eui::Widget) {
        if widget.type_name().contains("Hierarchy") || widget.type_name().contains("ScrollView") {
            eprintln!(
                "layout-slot {} {:?} bounds={:?}",
                widget.type_name(),
                widget.id(),
                widget.bounds()
            );
            if let Some(scroll) = widget.as_any().downcast_ref::<eui::widgets::ScrollView>() {
                eprintln!(
                    "layout-scroll {:?} viewport={:?} offset={:?}",
                    widget.id(),
                    scroll.viewport_rect(),
                    scroll.scroll_offset()
                );
            }
        }
        if widget.invalidation() == eui::WidgetInvalidation::Layout {
            eprintln!("layout-dirty {} {:?}", widget.type_name(), widget.id());
        }
        widget.visit_children(&mut visit);
    }
    eprintln!("layout-trace {phase}");
    visit(app.declarative.runtime().scene().root());
}

#[test]
#[ignore = "explicit whole CellEditor CPU and real GPU performance run"]
fn blueprint_pan_performance() {
    let smoke = std::env::var_os("CELL_BLUEPRINT_PAN_SMOKE").is_some();
    let diagnostics = std::env::var_os("CELL_BLUEPRINT_PAN_GPU_PROBE").is_some();
    assert!(
        smoke || !cfg!(debug_assertions),
        "Use --profile perf for the baseline, or CELL_BLUEPRINT_PAN_SMOKE=1 for a debug smoke run"
    );
    let warmup = if smoke { 12 } else { 120 };
    let samples = if smoke { 60 } else { 360 };
    let (_temporary, mut app) = fixture();
    let before_context = app.project_controller.blueprint_edit_context().unwrap();
    let before_document = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .to_graph_data()
        .unwrap();
    let before_revision = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document_revision;
    let before_history = app.project_controller.history_state_for_test();
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        let info = adapter.get_info();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_features: if diagnostics {
                    gpu_timing::required_features(&adapter)
                } else {
                    wgpu::Features::empty()
                },
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .unwrap();
        let ctx = render::RenderContext::new(
            instance,
            device,
            queue,
            None,
            Some(wgpu::SurfaceConfiguration {
                color_space: wgpu::SurfaceColorSpace::Auto,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format: FORMAT,
                width: WIDTH,
                height: HEIGHT,
                present_mode: wgpu::PresentMode::Fifo,
                desired_maximum_frame_latency: 2,
                alpha_mode: wgpu::CompositeAlphaMode::Opaque,
                view_formats: vec![],
            }),
        );
        let mut renderer = render::UiMeshRenderer::new_with_format(&ctx, FORMAT);
        renderer.update_viewport(&ctx, WIDTH, HEIGHT);
        let texture = ctx.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("Blueprint pan benchmark"),
            size: wgpu::Extent3d {
                width: WIDTH,
                height: HEIGHT,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let target = texture.create_view(&Default::default());
        let probe = diagnostics
            .then(|| gpu_timing::GpuProbe::new(&ctx))
            .flatten();
        let mut scenarios = Vec::new();
        for name in [
            "fit_200_visible",
            "one_to_one_local",
            "mouse_drag_fit_200_visible",
        ] {
            app.blueprint_views
                .fit_canvas(app.declarative.runtime_mut().scene_mut());
            settle(&mut app, None);
            let mut input_manager = manager(&app);
            if name == "one_to_one_local" {
                for _ in 0..16 {
                    let scale = app.blueprint_views.canvas_geometry().unwrap().scale;
                    if (scale - 1.).abs() < 0.001 {
                        break;
                    }
                    input_manager.handle_input_event(input::InputEvent::TouchpadPinch(
                        (1. / scale).clamp(0.5, 1.5) - 1.,
                    ));
                    let input = input_manager.next_frame_with_delta(0.);
                    app.process_input(&input, SIZE);
                    let frame = app.update(input.ui(), SIZE);
                    app.process_frame(frame, SIZE);
                }
                assert!((app.blueprint_views.canvas_geometry().unwrap().scale - 1.).abs() < 0.001);
            }
            let initial = app.blueprint_views.canvas_geometry().unwrap();
            let mut drag_point = (initial.bounds.min + initial.bounds.max) * 0.5;
            let mouse_drag = name.starts_with("mouse_drag");
            if mouse_drag {
                input_manager.handle_window_event(&winit::event::WindowEvent::MouseInput {
                    device_id: winit::event::DeviceId::dummy(),
                    state: winit::event::ElementState::Pressed,
                    button: winit::event::MouseButton::Right,
                });
                let input = input_manager.next_frame_with_delta(0.);
                app.process_input(&input, SIZE);
                let frame = app.update(input.ui(), SIZE);
                app.process_frame(frame, SIZE);
            }
            let mut cold_frame = Value::Null;
            let mut previous_origin = initial.origin;
            let mut measures: std::collections::BTreeMap<&str, Vec<f64>> = Default::default();
            let mut layouts = 0u64;
            let mut rebuilt = 0usize;
            let mut vertices = 0usize;
            let mut warm_counters = (0, 0, 0);
            for index in 0..warmup + samples {
                if index == warmup {
                    warm_counters = app
                        .blueprint_views
                        .pan_counters_for_test(app.declarative.runtime().scene());
                }
                let start = Instant::now();
                let input = pan_input(
                    &mut input_manager,
                    index,
                    mouse_drag.then_some(&mut drag_point),
                );
                let input_at = Instant::now();
                app.process_input(&input, SIZE);
                if index == warmup && std::env::var_os("CELL_BLUEPRINT_PAN_TRACE_LAYOUT").is_some()
                {
                    trace_layout(&app, "after_input");
                }
                let semantic_at = Instant::now();
                let frame = app.update(input.ui(), SIZE);
                let update_at = Instant::now();
                let timings = frame.timings;
                let output = app.process_frame(frame, SIZE);
                if index == warmup && std::env::var_os("CELL_BLUEPRINT_PAN_TRACE_LAYOUT").is_some()
                {
                    trace_layout(&app, "after_process_frame");
                }
                let process_at = Instant::now();
                renderer.update_font_atlas(&ctx, &app.declarative.runtime().scene().font_atlas());
                renderer.update_image_atlas(&ctx, &app.declarative.runtime().scene().image_atlas());
                if output.mesh_changed {
                    renderer.upload_mesh(&ctx, &output.mesh);
                }
                let upload_at = Instant::now();
                let mut encoder =
                    ctx.device()
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("Blueprint benchmark frame"),
                        });
                let mut pins = ctx.device_resources().new_frame().unwrap();
                if let Some(probe) = &probe {
                    probe.begin(&mut encoder);
                }
                app.encode_gpu_frame(&mut eui_winit::UiGpuFrame {
                    resources: &mut render::core::frame_resources::FrameResourceBudget::new(
                        Default::default(),
                    ),
                    context: &ctx,
                    encoder: &mut encoder,
                    pins: &mut pins,
                    images: renderer.external_images_mut(),
                    logical_size: SIZE,
                    physical_size: (WIDTH, HEIGHT),
                    scale_factor: 1.,
                });
                renderer.encode_to_view_with_grid(&mut encoder, &target, wgpu::Color::BLACK, None);
                if let Some(probe) = &probe {
                    probe.end(&mut encoder);
                }
                let encode_at = Instant::now();
                ctx.device_resources()
                    .submit_tracked(encoder.finish(), pins)
                    .unwrap();
                let submitted_at = Instant::now();
                observe_gpu_completion(&ctx);
                let complete_at = Instant::now();
                let gpu_ms = probe.as_ref().map(|probe| probe.read(&ctx).unwrap());
                let geometry = app.blueprint_views.canvas_geometry().unwrap();
                let sign = if index % 120 < 60 { 1. } else { -1. };
                assert!(
                    (geometry.origin - previous_origin - Vec2::new(sign * 0.5, sign * 0.25))
                        .length()
                        < 0.02,
                    "pan input must move the actual canvas each frame"
                );
                previous_origin = geometry.origin;
                let frame_measures = [
                    ("input_collection_ms", ms(input_at - start)),
                    ("semantic_input_ms", ms(semantic_at - input_at)),
                    ("app_update_ms", ms(update_at - semantic_at)),
                    ("process_frame_ms", ms(process_at - update_at)),
                    ("ui_layout_ms", ms(timings.layout)),
                    ("ui_interaction_ms", ms(timings.interaction)),
                    ("ui_mesh_ms", ms(timings.mesh)),
                    ("gpu_upload_cpu_ms", ms(upload_at - process_at)),
                    ("gpu_encode_cpu_ms", ms(encode_at - upload_at)),
                    ("gpu_submit_cpu_ms", ms(submitted_at - encode_at)),
                    ("gpu_completion_wait_ms", ms(complete_at - submitted_at)),
                    ("cpu_frame_ms", ms(submitted_at - start)),
                    ("input_to_gpu_complete_ms", ms(complete_at - start)),
                ];
                if index == 0 {
                    cold_frame = json!(
                        frame_measures
                            .into_iter()
                            .collect::<std::collections::BTreeMap<_, _>>()
                    );
                }
                if index >= warmup {
                    if let Some(gpu_ms) = gpu_ms {
                        measures.entry("gpu_timestamp_ms").or_default().push(gpu_ms);
                    }
                    for (key, value) in frame_measures {
                        measures.entry(key).or_default().push(value);
                    }
                    layouts += u64::from(timings.layout_passes);
                    rebuilt += usize::from(timings.mesh_rebuilt);
                    vertices = vertices.max(output.mesh.vertices.len());
                }
            }
            if mouse_drag {
                input_manager.handle_window_event(&winit::event::WindowEvent::MouseInput {
                    device_id: winit::event::DeviceId::dummy(),
                    state: winit::event::ElementState::Released,
                    button: winit::event::MouseButton::Right,
                });
                let input = input_manager.next_frame_with_delta(0.);
                app.process_input(&input, SIZE);
                let frame = app.update(input.ui(), SIZE);
                app.process_frame(frame, SIZE);
            }
            let final_geometry = app.blueprint_views.canvas_geometry().unwrap();
            assert_eq!(initial.context, final_geometry.context);
            assert_eq!(initial.scale, final_geometry.scale);
            // 480 measured+warmup frames make four closed input orbits.
            if !smoke {
                assert!((final_geometry.origin - initial.origin).length() < 0.02);
            }
            let summary: serde_json::Map<String, Value> = measures
                .iter()
                .map(|(key, values)| ((*key).to_owned(), statistics(values)))
                .collect();
            let result = json!({"name": name, "scale": initial.scale, "viewport": {"min": [initial.bounds.min.x, initial.bounds.min.y], "max": [initial.bounds.max.x, initial.bounds.max.y]}, "samples": samples, "warmup": warmup, "layout_passes": layouts, "mesh_rebuilt_frames": rebuilt, "max_vertices": vertices, "timings_ms": summary, "cold_first_pan_frame_ms": cold_frame, "cpu_over_10ms_frames": measures["cpu_frame_ms"].iter().filter(|value| **value > 10.).count(), "gpu_complete_over_10ms_frames": measures["input_to_gpu_complete_ms"].iter().filter(|value| **value > 10.).count()});
            eprintln!("{}", serde_json::to_string_pretty(&result).unwrap());
            let mut result = result;
            result["raw_timings_ms"] = json!(measures);
            let final_counters = app
                .blueprint_views
                .pan_counters_for_test(app.declarative.runtime().scene());
            result["cached_geometry_rebuilds"] = json!(final_counters.0 - warm_counters.0);
            result["cached_geometry_hits"] = json!(final_counters.1 - warm_counters.1);
            result["retained_mesh_uploads"] = json!(final_counters.2 - warm_counters.2);
            if let Some(stats) = app
                .blueprint_views
                .pan_gpu_stats_for_test(app.declarative.runtime().scene())
            {
                result["retained_gpu_vertices"] = json!(stats.vertices);
                result["retained_gpu_indices"] = json!(stats.indices);
                result["retained_gpu_draw_calls"] = json!(stats.draw_calls);
            }
            if let Some(path) = evidence::capture(&ctx, &texture, name) {
                result["capture"] = json!(path);
            }
            scenarios.push(result);
        }
        assert_eq!(
            app.project_controller.blueprint_edit_context().unwrap(),
            before_context
        );
        assert_eq!(
            app.project_controller
                .blueprint_snapshot()
                .unwrap()
                .document_revision,
            before_revision
        );
        assert_eq!(
            app.project_controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .to_graph_data()
                .unwrap(),
            before_document
        );
        assert_eq!(
            app.project_controller.history_state_for_test(),
            before_history
        );
        let report = json!({"schema_id": "cell.report.blueprint-pan", "schema_version": 1, "benchmark": "whole_cell_editor_blueprint_pan", "profile": if cfg!(debug_assertions) {"debug"} else {"optimized"}, "adapter": format!("{info:?}"), "nodes": 200, "connections": 199, "window_logical_px": [WIDTH, HEIGHT], "scale_factor": 1, "measurement": "offscreen serialized nonblocking poll/yield completion; includes driver scheduling; excludes display/vsync; not GPU timestamp duration", "author_context_document_revision_graph_and_history_projection_unchanged": true, "scenarios": scenarios});
        let mut report = report;
        report["gpu_diagnostics"] = json!(diagnostics);
        if diagnostics {
            report["clear_only"] = json!(
                gpu_timing::clear_only(
                    &ctx,
                    &target,
                    probe.as_ref(),
                    60,
                    120,
                    |ctx, _submission| {
                        let started = Instant::now();
                        observe_gpu_completion(ctx);
                        Ok(started.elapsed())
                    }
                )
                .unwrap()
            );
        }
        let path = std::env::var("CELL_BLUEPRINT_PAN_REPORT")
            .unwrap_or_else(|_| "/tmp/cell-blueprint-pan.json".into());
        if let Some(parent) = std::path::Path::new(&path).parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
        eprintln!("Blueprint performance report: {path}");
        let enforce_all = std::env::var_os("CELL_BLUEPRINT_PAN_ENFORCE_BUDGET").is_some();
        let enforce_cpu = std::env::var_os("CELL_BLUEPRINT_PAN_ENFORCE_CPU_BUDGET").is_some();
        if enforce_all || enforce_cpu {
            for scenario in report["scenarios"].as_array().unwrap() {
                assert_eq!(
                    scenario["layout_passes"], 0,
                    "pan must not relayout widgets"
                );
                assert_eq!(
                    scenario["cached_geometry_rebuilds"], 0,
                    "pan must not rebuild geometry"
                );
                assert_eq!(
                    scenario["retained_mesh_uploads"], 0,
                    "pan must not upload retained geometry"
                );
                for metric in ["cpu_frame_ms", "input_to_gpu_complete_ms"] {
                    if metric == "input_to_gpu_complete_ms" && !enforce_all {
                        continue;
                    }
                    for percentile in ["p95", "p99"] {
                        let value = scenario["timings_ms"][metric][percentile].as_f64().unwrap();
                        assert!(
                            value <= 10.,
                            "{} {metric} {percentile} = {value:.3} ms exceeds 10 ms; report saved to {path}",
                            scenario["name"]
                        );
                    }
                }
            }
        }
    });
}
