//! Explicit opt-in artifact capture through the real project, retained UI and GPU pipeline.
//! Run with --ignored; this is an offscreen GPU image, not a window interaction test.
use super::*;
use crate::{
    blueprint_actions::{BlueprintEditAction, BlueprintEditKind},
    command::ProjectSelection,
    project_controller::ProjectAssetTemplate,
};
use blueprint_editor::{NodeId, NodeTemplate};
use std::{io::Write, sync::Arc, time::Duration};

const WIDTH: u32 = 1600;
const HEIGHT: u32 = 1000;
const SIZE: Vec2 = Vec2::new(WIDTH as f32, HEIGHT as f32);
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

pub(super) fn capture_effect_dialog_gpu(app: &mut CellEditor, prefix: &str) {
    capture_workbench_page_gpu(
        app,
        prefix,
        "Real Cell Editor Scene Effect binding dialog with authorized Effect draft.",
    );
}

pub(super) fn capture_workbench_page_gpu(app: &mut CellEditor, prefix: &str, description: &str) {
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
                required_features: render::fire_preview::OPTIONAL_FEATURES,
                required_limits: wgpu::Limits::default()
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
        if description=="Intake trail" {
            let phases=std::env::var("CELL_INTAKE_PHASES").unwrap_or("0.58".into());
            for (index,t) in phases.split(',').enumerate() {
                app.editor_documents.active_effect_mut().unwrap().seek_particle_phase(t.parse().unwrap());
                for _ in 0..4 {
                    let frame=app.update(&Default::default(),SIZE);
                    app.process_frame(frame,SIZE);
                }
                capture(app, &ctx, &info, &format!("{prefix}-{index:03}"),description,false).await;
            }
        } else {
            capture(app, &ctx, &info, prefix, description, false).await;
        }
    });
}

fn settle(app: &mut CellEditor, initial: Option<ProjectControllerOutcome>) {
    if let Some(outcome) = initial {
        assert!(outcome.error_code.is_none(), "{outcome:?}");
        app.apply_project_outcome(outcome);
    }
    for _ in 0..32 {
        if app.project_controller.has_pending_operation() {
            // These opt-in GPU captures validate appearance, not latency. A cold
            // temporary project can exceed the regular test helper's five-second
            // budget while other builds contend for disk and CPU.
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
            let outcome = loop {
                if let Some(outcome) = app.project_controller.poll_async() {
                    break outcome;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "visual fixture task timed out"
                );
                std::thread::sleep(std::time::Duration::from_millis(1));
            };
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        }
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
        if !app.project_controller.has_pending_operation() {
            let frame = app.update(&Default::default(), SIZE);
            app.process_frame(frame, SIZE);
            if !app.project_controller.has_pending_operation() {
                return;
            }
        }
    }
    panic!("visual fixture project operations did not settle");
}
fn edit(app: &mut CellEditor, kind: BlueprintEditKind) {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction { context, kind });
    settle(app, None);
}
fn create_node(app: &mut CellEditor, template: NodeTemplate, position: Vec2) -> NodeId {
    let old: Vec<_> = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|node| node.id)
        .collect();
    edit(app, BlueprintEditKind::Create { template, position });
    app.project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|node| !old.contains(&node.id))
        .unwrap()
        .id
}
fn connect(app: &mut CellEditor, from: NodeId, from_index: usize, to: NodeId, to_index: usize) {
    let graph = &app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document;
    let kind = BlueprintEditKind::Connect {
        from_node: from,
        from_pin: graph.node(from).unwrap().pin_id(from_index).unwrap(),
        to_node: to,
        to_pin: graph.node(to).unwrap().pin_id(to_index).unwrap(),
    };
    edit(app, kind);
}
fn fixture() -> (tempfile::TempDir, CellEditor) {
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
                .join("visual-blueprint.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut app, Some(outcome));
    let outcome = app
        .project_controller
        .create_asset(None, ProjectAssetTemplate::Blueprint);
    settle(&mut app, Some(outcome));
    let asset = app
        .project_controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(_, _, kind)| *kind == crate::editor_registry::EditorKind::Blueprint)
        .unwrap()
        .0;
    app.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::Select {
            key: asset.to_string(),
        },
    });
    settle(&mut app, None);
    let begin = create_node(&mut app, NodeTemplate::BeginPlay, Vec2::new(30., 40.));
    let branch = create_node(&mut app, NodeTemplate::Branch, Vec2::new(340., 40.));
    let delay = create_node(&mut app, NodeTemplate::Delay, Vec2::new(660., 40.));
    let print = create_node(&mut app, NodeTemplate::PrintString, Vec2::new(980., 40.));
    let boolean = create_node(&mut app, NodeTemplate::Boolean, Vec2::new(30., 310.));
    let format = create_node(&mut app, NodeTemplate::FormatText, Vec2::new(640., 310.));
    connect(&mut app, begin, 0, branch, 0);
    connect(&mut app, boolean, 0, branch, 1);
    connect(&mut app, branch, 2, delay, 0);
    connect(&mut app, delay, 2, print, 0);
    connect(&mut app, format, 2, print, 1);
    let outcome = app.project_controller.blueprint_select_node(Some(branch));
    settle(&mut app, Some(outcome));
    app.blueprint_views
        .fit_canvas(app.declarative.runtime_mut().scene_mut());
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .len(),
        6
    );
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .connections
            .len(),
        5
    );
    (temporary, app)
}

async fn capture(
    app: &mut CellEditor,
    ctx: &render::RenderContext<'_>,
    adapter_info: &wgpu::AdapterInfo,
    prefix: &str,
    scene_description: &str,
    require_grid: bool,
) {
    capture_with_input(
        app,
        ctx,
        adapter_info,
        prefix,
        scene_description,
        require_grid,
        &Default::default(),
    )
    .await;
}

async fn capture_with_input(
    app: &mut CellEditor,
    ctx: &render::RenderContext<'_>,
    adapter_info: &wgpu::AdapterInfo,
    prefix: &str,
    scene_description: &str,
    require_grid: bool,
    input: &eui::UiInputFrame,
) {
    let validation = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let frame = app.update(input, SIZE);
    let output = app.process_frame(frame, SIZE);
    let mut gpu = render::UiMeshRenderer::new_with_format(ctx, FORMAT);
    gpu.update_viewport(ctx, WIDTH, HEIGHT);
    gpu.update_font_atlas(ctx, &app.declarative.runtime().scene().font_atlas());
    gpu.update_image_atlas(ctx, &app.declarative.runtime().scene().image_atlas());
    gpu.upload_mesh(ctx, &output.mesh);
    assert!(gpu.vector_errors().is_empty(), "{:?}", gpu.vector_errors());
    // Match the host's encode -> one shared upload pump -> tracked submit lifecycle.
    // A first encode can publish the editor background while its Mesh uploads are pending.
    let uploads =
        render::core::upload_scheduler::UploadScheduler::shared(ctx.device_resources()).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    let mut prepared_frames = 0usize;
    loop {
        assert!(
            std::time::Instant::now() < deadline,
            "Workbench GPU preparation did not settle"
        );
        let mut encoder = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("CellEditor visual preparation frame"),
            });
        let mut pins = ctx.device_resources().new_frame().unwrap();
        let mut budget =
            render::core::frame_resources::FrameResourceBudget::new(Default::default());
        app.encode_gpu_frame(&mut eui_winit::UiGpuFrame {
            resources: &mut budget,
            context: ctx,
            encoder: &mut encoder,
            pins: &mut pins,
            images: gpu.external_images_mut(),
            logical_size: SIZE,
            physical_size: (WIDTH, HEIGHT),
            scale_factor: 1.,
        });
        uploads.collect_completed();
        let cap = budget.begin_upload_pump().unwrap();
        let report = uploads.pump(cap).unwrap();
        budget
            .finish_upload_pump(
                report.staging_bytes,
                report.payload_bytes,
                report.blocked.is_some(),
            )
            .unwrap();
        ctx.device_resources()
            .submit_tracked(encoder.finish(), pins)
            .unwrap();
        ctx.device()
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(20)),
            })
            .unwrap();
        uploads.collect_completed();
        if scene_description=="Intake trail" {
            let view=app.editor_documents.active_effect_mut().unwrap();
            view.gpu_frame_presented(true);
            view.flush_feedback(&mut app.declarative);
            if view.feedback_pending() { continue; }
        }
        prepared_frames += 1;
        let demand = app.gpu_frame_demand();
        if prepared_frames >= 2
            && !demand.cpu_preparation_pending
            && !demand.budget_deferred
            && uploads.work_status().queued_jobs == 0
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    eprintln!("Workbench visual preparation frames: {prepared_frames}");
    let extent = wgpu::Extent3d {
        width: WIDTH,
        height: HEIGHT,
        depth_or_array_layers: 1,
    };
    let target = ctx.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("CellEditor full UI visual capture"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let row_bytes = WIDTH * 4;
    let padded_row =
        row_bytes.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let readback = ctx.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("CellEditor visual pixel readback"),
        size: u64::from(padded_row) * u64::from(HEIGHT),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = ctx
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("CellEditor grid, full UI, readback"),
        });
    let mut pins = ctx.device_resources().new_frame().unwrap();
    app.encode_gpu_frame(&mut eui_winit::UiGpuFrame {
        resources: &mut render::core::frame_resources::FrameResourceBudget::new(Default::default()),
        context: ctx,
        encoder: &mut encoder,
        pins: &mut pins,
        images: gpu.external_images_mut(),
        logical_size: SIZE,
        physical_size: (WIDTH, HEIGHT),
        scale_factor: 1.,
    });
    let external = gpu.external_images().stats();
    if require_grid {
        assert!(
            external.images > 0,
            "Blueprint grid did not register its GPU image"
        );
    }
    gpu.encode_to_view_with_grid(
        &mut encoder,
        &target.create_view(&Default::default()),
        wgpu::Color::BLACK,
        None,
    );
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &target,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_row),
                rows_per_image: Some(HEIGHT),
            },
        },
        extent,
    );
    ctx.device_resources()
        .submit_tracked(encoder.finish(), pins)
        .unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    readback
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(20)),
        })
        .expect("GPU readback timed out");
    rx.recv_timeout(Duration::from_secs(20))
        .expect("GPU map callback missing")
        .expect("GPU mapping failed");
    let mapped = readback
        .slice(..)
        .get_mapped_range()
        .expect("GPU readback range must be mapped");
    let mut rgba = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
    for row in mapped
        .chunks_exact(padded_row as usize)
        .take(HEIGHT as usize)
    {
        rgba.extend_from_slice(&row[..row_bytes as usize]);
    }
    drop(mapped);
    readback.unmap();
    let error = validation.pop().await;
    assert!(error.is_none(), "GPU validation error: {error:?}");
    let colors: std::collections::HashSet<_> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| [pixel[0], pixel[1], pixel[2]])
        .collect();
    assert!(
        colors.len() > 64,
        "capture looks blank: {} distinct colors",
        colors.len()
    );
    std::fs::write(format!("{prefix}.rgba"), &rgba).unwrap();
    image::save_buffer_with_format(
        format!("{prefix}.png"),
        &rgba,
        WIDTH,
        HEIGHT,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .unwrap();
    let mut ppm = std::io::BufWriter::new(std::fs::File::create(format!("{prefix}.ppm")).unwrap());
    write!(ppm, "P6\n{WIDTH} {HEIGHT}\n255\n").unwrap();
    for pixel in rgba.as_chunks::<4>().0 {
        ppm.write_all(&pixel[..3]).unwrap();
    }
    ppm.flush().unwrap();
    let description = format!(
        "{scene_description}\nRGBA8 sRGB, tightly packed, top-to-bottom rows.\nwidth={WIDTH}\nheight={HEIGHT}\nrow_bytes={row_bytes}\nscale_factor=1\nexternal_images={}\nexternal_bytes={}\ndistinct_rgb_colors={}\nadapter={adapter_info:?}\nGPU validation: passed\n",
        external.images,
        external.bytes,
        colors.len()
    );
    std::fs::write(format!("{prefix}.size.txt"), &description).unwrap();
    eprintln!("{description}\nArtifacts: {prefix}.rgba and {prefix}.ppm");
}

fn scene_fixture() -> (tempfile::TempDir, CellEditor) {
    let temporary = tempfile::tempdir().unwrap();
    let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
        eui_winit::PlatformKind::Windows,
    ));
    app.project_controller
        .set_user_state_root_for_test(temporary.path().join("user-state"));
    let result = app
        .project_controller
        .create_project(ProjectSelection::NativePath(
            temporary
                .path()
                .join("scene-viewport.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut app, Some(result));
    let result = app
        .project_controller
        .create_asset(None, ProjectAssetTemplate::Scene);
    settle(&mut app, Some(result));
    let asset = app
        .project_controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(_, _, kind)| *kind == crate::editor_registry::EditorKind::Scene)
        .unwrap()
        .0;
    app.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::Select {
            key: asset.to_string(),
        },
    });
    settle(&mut app, None);
    app.inspector_owner = InspectorOwner::Editor;
    (temporary, app)
}

#[test]
#[ignore = "requires a real GPU; writes isolated parametric Mesh/Curve review artifacts under /tmp"]
fn capture_scene_parametric_inspectors_gpu() {
    use scene_editor_frontend::scene_create_menu::{SceneCreateKind, SceneCreateMenu};
    let evidence = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/development/evidence/scene-parametric-modeling-2026-10-03");
    std::fs::create_dir_all(&evidence).unwrap();
    for (kind, name) in [
        (SceneCreateKind::Cube, "cube"),
        (SceneCreateKind::Grid, "grid"),
        (SceneCreateKind::Torus, "torus"),
        (SceneCreateKind::BezierCurve, "bezier"),
        (SceneCreateKind::NurbsCircle, "nurbs-circle"),
    ] {
        let (_temporary, mut app) = scene_fixture();
        let (request, label) = scene_create::create_request(kind, None, Default::default());
        let outcome = app
            .project_controller
            .scene_submit_edit(request, label, true);
        settle(&mut app, Some(outcome));
        app.handle_scene_command("scene-fit");
        app.refresh_scene_ui();
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
        if kind == SceneCreateKind::BezierCurve {
            let snapshot = app.project_controller.scene_snapshot().unwrap();
            let entity = app.project_controller.scene_selected_entity().unwrap();
            let component = snapshot.scene.entities[&entity]
                .components
                .iter()
                .copied()
                .find(|id| {
                    matches!(
                        snapshot.scene.components[id].kind,
                        cell_3d::document::SceneComponentKind::Curve(_)
                    )
                })
                .unwrap();
            app.editor_documents
                .prepare_gizmo_for_test(&app.declarative);
            app.editor_documents
                .set_scene_curve_control_mode(component, true);
            app.refresh_scene_ui();
        }
        capture_workbench_page_gpu(
            &mut app,
            evidence
                .join(format!("cell-parametric-{name}-inspector"))
                .to_str()
                .unwrap(),
            "Real Cell Workbench, Project Command-created generated object, component Inspector and Scene geometry.",
        );
        if kind == SceneCreateKind::Grid {
            let ids = app.editor_documents.active_scene_ids().unwrap();
            let bounds = app
                .declarative
                .runtime()
                .scene()
                .with_widget(ids.viewport, |w| w.bounds())
                .unwrap();
            let point = bounds.size() * 0.3;
            let request = eui::UiAction::new(ids.viewport, eui::UiActionKind::ContextRequested)
                .with_value(eui::UiActionValue::Property {
                    key: "image-viewport.context".into(),
                    value: eui::widgets::UiPropertyValue::Vector2([
                        f64::from(point.x),
                        f64::from(point.y),
                    ]),
                });
            assert!(app.scene_create_action(&request));
            for mesh in [true, false] {
                let row = app
                    .declarative
                    .runtime()
                    .scene()
                    .with_widget(ids.create_menu, |widget| {
                        let menu = widget.as_any().downcast_ref::<SceneCreateMenu>().unwrap();
                        if mesh {
                            menu.mesh_row_bounds()
                        } else {
                            menu.curve_row_bounds()
                        }
                    })
                    .flatten()
                    .unwrap();
                let mut input = input::UiInputCollector::default();
                input.pointer_moved((row.min + row.max) * 0.5);
                let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
                app.process_frame(frame, SIZE);
                capture_workbench_page_gpu(
                    &mut app,
                    evidence
                        .join(if mesh {
                            "cell-parametric-mesh-menu"
                        } else {
                            "cell-parametric-curve-menu"
                        })
                        .to_str()
                        .unwrap(),
                    "Scene cascading creation menu, shared typed choices and registered Cell icons.",
                );
            }
        }
    }
}

#[test]
#[ignore = "requires a real GPU; writes isolated Scene light/camera review artifacts under /tmp"]
fn capture_scene_lights_camera_inspector_gpu() {
    let (_temporary, mut app) = scene_fixture();
    let result = app.project_controller.scene_submit_edit(
        scene_editor::SceneEditRequest::CreateLightAt {
            parent: None,
            name: "点光源".into(),
            light: cell_3d::light::PunctualLight::Point {
                color_linear: [1., 0.5, 0.25],
                intensity_candela: 100.,
                range_meters: Some(10.),
            },
            transform: cell_3d::document::SceneTransform::default(),
        },
        "创建点光源",
        true,
    );
    settle(&mut app, Some(result));
    app.refresh_scene_ui();
    capture_workbench_page_gpu(
        &mut app,
        "/tmp/cell-scene-point-light-inspector",
        "Point Light with typed Inspector and Scene helper.",
    );

    let ids = app.editor_documents.active_scene_ids().unwrap();
    let bounds = app
        .declarative
        .runtime()
        .scene()
        .with_widget(ids.viewport, |widget| widget.bounds())
        .unwrap();
    let point = bounds.size() * 0.5;
    let request = eui::UiAction::new(ids.viewport, eui::UiActionKind::ContextRequested).with_value(
        eui::UiActionValue::Property {
            key: "image-viewport.context".into(),
            value: eui::widgets::UiPropertyValue::Vector2([f64::from(point.x), f64::from(point.y)]),
        },
    );
    assert!(app.scene_create_action(&request));
    capture_workbench_page_gpu(
        &mut app,
        "/tmp/cell-scene-light-create-menu",
        "Scene viewport right-click Light and Camera creation menu.",
    );
    let light_row = app
        .declarative
        .runtime()
        .scene()
        .with_widget(ids.create_menu, |widget| {
            widget
                .as_any()
                .downcast_ref::<scene_editor_frontend::scene_create_menu::SceneCreateMenu>()
                .unwrap()
                .light_row_bounds()
        })
        .flatten()
        .unwrap();
    let mut input = input::UiInputCollector::default();
    input.pointer_moved((light_row.min + light_row.max) * 0.5);
    let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(frame, SIZE);
    capture_workbench_page_gpu(
        &mut app,
        "/tmp/cell-scene-light-submenu",
        "Four typed lights in the cascading Scene creation menu.",
    );
    app.cancel_scene_create();

    let result = app.project_controller.scene_submit_edit(
        scene_editor::SceneEditRequest::CreateCamera {
            parent: None,
            name: "相机".into(),
            camera: cell_3d::document::SceneCamera::perspective_default(),
            transform: cell_3d::document::SceneTransform::default(),
        },
        "创建相机",
        true,
    );
    settle(&mut app, Some(result));
    app.refresh_scene_ui();
    capture_workbench_page_gpu(
        &mut app,
        "/tmp/cell-scene-camera-inspector",
        "Camera with typed Inspector and Scene helper.",
    );
    let result = app.project_controller.scene_submit_edit(
        scene_editor::SceneEditRequest::CreateLightAt {
            parent: None,
            name: "太阳光".into(),
            light: cell_3d::light::PunctualLight::Directional {
                color_linear: [1.; 3],
                illuminance_lux: 3.,
            },
            transform: cell_3d::document::SceneTransform::default(),
        },
        "创建太阳光",
        true,
    );
    settle(&mut app, Some(result));
    app.refresh_scene_ui();
    capture_workbench_page_gpu(
        &mut app,
        "/tmp/cell-scene-sun-inspector",
        "Sun with lux and direction helper.",
    );
    let result = app.project_controller.scene_submit_edit(
        scene_editor::SceneEditRequest::CreateLightAt {
            parent: None,
            name: "聚光灯".into(),
            light: cell_3d::light::PunctualLight::Spot {
                color_linear: [1.; 3],
                intensity_candela: 1000.,
                range_meters: Some(20.),
                inner_cone_angle_rad: 15_f64.to_radians(),
                outer_cone_angle_rad: 22.5_f64.to_radians(),
            },
            transform: cell_3d::document::SceneTransform::default(),
        },
        "创建聚光灯",
        true,
    );
    settle(&mut app, Some(result));
    app.refresh_scene_ui();
    capture_workbench_page_gpu(
        &mut app,
        "/tmp/cell-scene-spot-inspector",
        "Spot with range and full inner/outer cone angle fields.",
    );
    let result = app.project_controller.scene_submit_edit(
        scene_editor::SceneEditRequest::CreateAreaLight {
            parent: None,
            name: "面光源".into(),
            light: cell_3d::light::AreaLight {
                color_linear: [1.; 3],
                luminous_flux_lm: 500.,
                width_meters: 2.,
                height_meters: 1.,
            },
            transform: cell_3d::document::SceneTransform::default(),
        },
        "创建面光源",
        true,
    );
    settle(&mut app, Some(result));
    app.refresh_scene_ui();
    capture_workbench_page_gpu(
        &mut app,
        "/tmp/cell-scene-area-inspector",
        "Area with flux and rectangular dimensions.",
    );
}

#[test]
#[ignore = "requires a real GPU; writes Scene viewport review artifacts under /tmp"]
fn capture_scene_viewport_environment_gpu() {
    pollster::block_on(async {
        let (_temporary, mut app) = scene_fixture();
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
        capture(&mut app, &ctx, &info, "/tmp/cell-scene-viewport-empty", "Empty Scene, real application: editor sky and adaptive ground grid without floating panels.", true).await;
        let result = app.project_controller.scene_import_glb(
            include_bytes!("../../fixtures/two-material-cube.glb").to_vec(),
            "ViewportCube.glb".into(),
        );
        settle(&mut app, Some(result));
        let result = app.project_controller.scene_instantiate_selected_prefab();
        settle(&mut app, Some(result));
        let result = app.project_controller.scene_set_translation([0., 0.75, 0.]);
        settle(&mut app, Some(result));
        app.editor_documents.fit();
        app.refresh_scene_ui();
        settle(&mut app, None);
        capture(&mut app, &ctx, &info, "/tmp/cell-scene-viewport-model", "Imported cube above editor grid, real ProjectSession, ScenePreview and full Workbench.", true).await;
        if std::env::var_os("CELL_TRANSFORM_INSPECTOR_ONLY").is_some()
            || std::env::var_os("CELL_SCENE_INSPECTOR_ONLY").is_some()
        {
            let result =
                app.project_controller
                    .scene_set_transform(cell_3d::document::SceneTransform {
                        translation: [0., 0.97, 0.],
                        rotation: math::core::quaternion_from_euler_xyz_f64([
                            0.,
                            25_f64.to_radians(),
                            0.,
                        ])
                        .unwrap(),
                        ..Default::default()
                    });
            settle(&mut app, Some(result));
            capture(&mut app, &ctx, &info, "/tmp/cell-scene-transform-inspector", "Compact Transform Inspector with in-field axis labels, degree units and header controls.", false).await;
            if std::env::var_os("CELL_SCENE_INSPECTOR_ONLY").is_some() {
                let component = app
                    .project_controller
                    .scene_snapshot()
                    .unwrap()
                    .scene
                    .components
                    .values()
                    .find(|component| {
                        matches!(
                            component.kind,
                            cell_3d::document::SceneComponentKind::PrefabInstance { .. }
                        )
                    })
                    .unwrap()
                    .id;
                let group = app
                    .scene_ui
                    .component_control_id(component, "scene-component-group")
                    .unwrap();
                app.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(group, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Collapse>()
                            .unwrap()
                            .set_active_keys(std::iter::empty::<&str>());
                    });
                capture(
                    &mut app,
                    &ctx,
                    &info,
                    "/tmp/cell-scene-component-collapsed",
                    "Only PrefabInstance collapsed; Transform and component identity retained.",
                    false,
                )
                .await;
            }
            let save = app.project_controller.scene_save();
            settle(&mut app, Some(save));
            eprintln!("Native Transform fixture: {}", _temporary.keep().display());
            return;
        }
        app.handle_scene_command("scene-display-toggle");
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
        let display = app.editor_documents.scene_display_ids_for_test().unwrap()["panel"];
        let scene = app.declarative.runtime_mut().scene_mut();
        let prev_motion = scene.motion_theme();
        scene.set_motion_theme(eui::MotionTheme {
            reduced_motion: true,
            ..Default::default()
        });
        scene.with_widget_mut_preserving_structure(display, |widget| {
            let collapse = widget.as_any_mut().downcast_mut::<eui::Collapse>().unwrap();
            collapse.set_expanded("display", true);
        });
        let viewport = scene.root().bounds().size();
        scene.update(
            viewport,
            eui::UiInput {
                delta_seconds: 1.,
                ..Default::default()
            },
        );
        scene.set_motion_theme(prev_motion);
        capture(
            &mut app,
            &ctx,
            &info,
            "/tmp/cell-scene-display-expanded",
            "Current Scene display controls expanded in the real Workbench.",
            true,
        )
        .await;
        let scene = app.declarative.runtime_mut().scene_mut();
        let prev_motion = scene.motion_theme();
        scene.set_motion_theme(eui::MotionTheme {
            reduced_motion: true,
            ..Default::default()
        });
        scene.with_widget_mut_preserving_structure(display, |widget| {
            let collapse = widget.as_any_mut().downcast_mut::<eui::Collapse>().unwrap();
            assert!(collapse.set_expanded("display", false));
        });
        let viewport = scene.root().bounds().size();
        scene.update(
            viewport,
            eui::UiInput {
                delta_seconds: 1.,
                ..Default::default()
            },
        );
        scene.set_motion_theme(prev_motion);
        use eui_components::ImageViewportGestureAction as G;
        let point = app
            .editor_documents
            .presented_gizmo_point_for_test()
            .expect("selected placement has X handle");
        let before = app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .author_revision;
        let viewport = app.scene_ui.viewport;
        for gesture in [
            G::Begin {
                button: eui::PointerButton::Primary,
                position: point,
            },
            G::Update {
                button: eui::PointerButton::Primary,
                position: point + Vec2::new(45., 0.),
            },
        ] {
            let action = gesture.to_ui(viewport);
            let outcome = app
                .editor_documents
                .scene_gesture_action(
                    &app.declarative,
                    &mut app.project_controller,
                    &action,
                    false,
                )
                .unwrap();
            app.apply_project_outcome(outcome);
        }
        assert!(app.editor_documents.scene_draft().is_some());
        assert_eq!(
            app.project_controller
                .scene_snapshot()
                .unwrap()
                .author_revision,
            before
        );
        capture(&mut app, &ctx, &info, "/tmp/cell-scene-viewport-drag", "Unpublished local X drag: selected placement, its Gizmo and Inspector follow the draft; author revision unchanged.", true).await;
        assert!(app.editor_documents.scene_draft().is_some());
        app.editor_documents.cancel_scene_gestures();
        app.refresh_scene_ui();
        capture(&mut app, &ctx, &info, "/tmp/cell-scene-viewport-cancel", "Cancel restores the accepted placement transform without replacing geometry or textures.", true).await;
        for (command, name) in [
            ("scene-tool-rotate", "rotate"),
            ("scene-tool-scale", "scale"),
            ("scene-tool-universal", "universal"),
        ] {
            app.handle_scene_command(command);
            settle(&mut app, None);
            capture(
                &mut app,
                &ctx,
                &info,
                &format!("/tmp/cell-scene-viewport-{name}"),
                "Selected local transform tool rendered by the actual ScenePreview.",
                true,
            )
            .await;
            let point = app
                .editor_documents
                .presented_gizmo_point_for_test()
                .expect("visible tool handle");
            for gesture in [
                G::Begin {
                    button: eui::PointerButton::Primary,
                    position: point,
                },
                G::Update {
                    button: eui::PointerButton::Primary,
                    position: point + Vec2::new(22., -18.),
                },
            ] {
                let outcome = app
                    .editor_documents
                    .scene_gesture_action(
                        &app.declarative,
                        &mut app.project_controller,
                        &gesture.to_ui(viewport),
                        false,
                    )
                    .unwrap();
                app.apply_project_outcome(outcome);
            }
            assert!(app.editor_documents.scene_draft().is_some(), "{name}");
            capture(
                &mut app,
                &ctx,
                &info,
                &format!("/tmp/cell-scene-viewport-{name}-drag"),
                "Unpublished transform: Gizmo, model and Inspector show the same local TRS draft.",
                true,
            )
            .await;
            app.editor_documents.cancel_scene_gestures();
            app.refresh_scene_ui();
        }

        assert_eq!(
            app.project_controller
                .scene_snapshot()
                .unwrap()
                .author_revision,
            before
        );
    });
}

#[test]
#[ignore = "requires a real GPU; writes explicit visual-review artifacts under /tmp"]
fn capture_full_cell_editor_blueprint_gpu() {
    pollster::block_on(async {
        let (_temporary, mut app) = fixture();
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .expect("visual capture requires an actual GPU adapter");
        let adapter_info = adapter.get_info();
        eprintln!("CellEditor visual capture GPU: {adapter_info:?}");
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .expect("visual capture requires a GPU device");
        // No native surface is created. The format configuration supplies the same attachment
        // contract used by UiGridRenderer while all passes target offscreen textures.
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
        capture(&mut app, &ctx, &adapter_info, "/tmp/cell-editor-visual-adjust", "Full CellEditor, real ProjectSession Blueprint: 6 nodes, 5 connections, selected Branch.", true).await;
        let outcome = app
            .project_controller
            .create_asset(None, ProjectAssetTemplate::Ui);
        settle(&mut app, Some(outcome));
        let asset = app
            .project_controller
            .document_catalog()
            .unwrap()
            .into_iter()
            .find(|(_, _, kind)| *kind == crate::editor_registry::EditorKind::Ui)
            .unwrap()
            .0;
        app.handle_browser_action(ProjectBrowserAction::Explorer {
            source_id: "project".into(),
            action: ProjectExplorerAction::Select {
                key: asset.to_string(),
            },
        });
        settle(&mut app, None);
        assert!(
            app.project_controller.ui_snapshot().is_some(),
            "UI editor must display its authorized document"
        );
        capture(&mut app, &ctx, &adapter_info, "/tmp/cell-editor-visual-adjust-ui", "Full CellEditor, real ProjectSession UI document: basic widgets above layouts in Collapse card palette; floating UI toolbar and full-size canvas.", false).await;
        let root = app
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .root;
        let created = app
            .project_controller
            .ui_create_widget("Button", Some(root));
        settle(&mut app, Some(created));
        let button = app
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes
            .values()
            .find(|node| node.tag == "Button")
            .unwrap()
            .id;
        let selected = app.project_controller.ui_select_node(button);
        settle(&mut app, Some(selected));
        app.inspector_owner = InspectorOwner::Editor;
        app.refresh_scene_ui();
        capture(&mut app, &ctx, &adapter_info, "/tmp/cell-editor-ui-inspector-m6", "M6 UI editor with one selected Button and its real Slot Inspector, using the current running Workbench as visual baseline.", false).await;
        let summary = app
            .inspector_host
            .ui
            .outputs_mut()
            .into_iter()
            .find_map(|row| {
                row.id("ui-margin-summary-row")?;
                row.id("ui-row-text")
            })
            .unwrap();
        let mut frame = eui::UiFrame::default();
        frame.actions.push(
            eui::UiAction::new(summary, eui::UiActionKind::Submitted)
                .with_value(eui::UiActionValue::Text("8,12,8,12".into())),
        );
        app.process_frame(frame, SIZE);
        settle(&mut app, None);
        let padding = app.declarative.output().id("ui-padding-group").unwrap();
        app.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(padding, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Collapse>()
                    .unwrap()
                    .set_expanded("padding", true);
            });
        let mut motion = input::UiInputCollector::default();
        let frame = app.update(&motion.next_frame_with_delta(None, 0.3), SIZE);
        app.process_frame(frame, SIZE);
        capture(
            &mut app,
            &ctx,
            &adapter_info,
            "/tmp/cell-ui-slot-padding",
            "Declarative Slot group with expanded nested Padding rows.",
            false,
        )
        .await;
        let outcome = app
            .project_controller
            .ui_create_widget("AnchorPanel", Some(root));
        settle(&mut app, Some(outcome));
        let anchor = app
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes
            .values()
            .find(|node| node.tag == "AnchorPanel")
            .unwrap()
            .id;
        let outcome = app
            .project_controller
            .ui_create_widget("Button", Some(anchor));
        settle(&mut app, Some(outcome));
        let child = {
            let doc = app
                .project_controller
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap();
            doc.nodes
                .values()
                .find(|node| node.tag == "Button" && doc.parent_of(node.id) == Some(anchor))
                .unwrap()
                .id
        };
        let outcome = app.project_controller.ui_select_node(child);
        settle(&mut app, Some(outcome));
        capture(
            &mut app,
            &ctx,
            &adapter_info,
            "/tmp/cell-ui-slot-anchor",
            "Anchor preset trigger displays the selected preset icon.",
            false,
        )
        .await;
        let picker = app
            .inspector_host
            .ui
            .outputs_mut()
            .into_iter()
            .find_map(|row| row.id("ui-row-anchor"))
            .unwrap();
        let bounds = app
            .declarative
            .runtime()
            .scene()
            .with_widget(picker, |widget| widget.bounds())
            .unwrap();
        let mut input = input::UiInputCollector::default();
        input.pointer_moved((bounds.min + bounds.max) * 0.5);
        input.primary_pressed();
        let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        app.process_frame(frame, SIZE);
        input.primary_released();
        capture_with_input(
            &mut app,
            &ctx,
            &adapter_info,
            "/tmp/cell-ui-anchor-presets",
            "Routed pointer opens a detached three-column, four-row anchor preset icon grid.",
            false,
            &input.next_frame_with_delta(None, 0.),
        )
        .await;
        if std::env::var_os("CELL_KEEP_UI_INSPECTOR_FIXTURE").is_some() {
            let outcome = app.project_controller.ui_save();
            settle(&mut app, Some(outcome));
            eprintln!(
                "Retained UI Inspector fixture: {}",
                _temporary.keep().display()
            );
        }
    });
}

#[test]
#[ignore = "renders actual Blueprint drag frames through Metal to /tmp"]
fn capture_blueprint_fusion_drag_gpu() {
    pollster::block_on(async {
        let (_temporary, mut app) = fixture();
        let print = app
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .iter()
            .find(|n| n.template == NodeTemplate::PrintString)
            .unwrap()
            .id;
        let pin = app
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(print)
            .unwrap()
            .pin_id(1)
            .unwrap();
        edit(&mut app, BlueprintEditKind::Disconnect { node: print, pin });
        let source = create_node(&mut app, NodeTemplate::String, Vec2::new(400., 550.));
        app.blueprint_views
            .fit_canvas(app.declarative.runtime_mut().scene_mut());
        settle(&mut app, None);
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .expect("visual capture requires an actual GPU adapter");
        let adapter_info = adapter.get_info();
        eprintln!("CellEditor visual capture GPU: {adapter_info:?}");
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .expect("visual capture requires a GPU device");
        // No native surface is created. The format configuration supplies the same attachment
        // contract used by UiGridRenderer while all passes target offscreen textures.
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

        let g = app.blueprint_views.canvas_geometry().unwrap();
        let graph = app
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .clone();
        let source_node = graph.node(source).unwrap();
        let print_node = graph.node(print).unwrap();
        let start = crate::blueprint_paint::BlueprintPaint::pin_screen_position(
            source_node,
            source_node.position,
            0,
            g.origin,
            g.scale,
        )
        .unwrap();
        let end = crate::blueprint_paint::BlueprintPaint::pin_screen_position(
            print_node,
            print_node.position,
            1,
            g.origin,
            g.scale,
        )
        .unwrap();
        let mut collector = input::UiInputCollector::default();
        collector.pointer_moved(start);
        collector.primary_pressed();
        let frame = app.update(&collector.next_frame_with_delta(None, 0.), SIZE);
        app.process_frame(frame, SIZE);
        for distance in [40., 22., 12.] {
            collector.pointer_moved(end - Vec2::new(distance, 0.));
            let frame = app.update(&collector.next_frame_with_delta(None, 0.), SIZE);
            app.process_frame(frame, SIZE);
            assert_eq!(
                app.project_controller
                    .blueprint_snapshot()
                    .unwrap()
                    .document
                    .connections
                    .len(),
                graph.connections.len()
            );
            let prefix = format!("/tmp/cell-fusion-drag-{distance:.0}");
            capture_with_input(
                &mut app,
                &ctx,
                &adapter_info,
                &prefix,
                "Held wire follows cursor; distance driven target growth and SDF neck",
                true,
                &collector.next_frame_with_delta(None, 0.),
            )
            .await;
        }
        collector.primary_released();
        let frame = app.update(&collector.next_frame_with_delta(None, 0.), SIZE);
        app.process_frame(frame, SIZE);
        settle(&mut app, None);
        assert_eq!(
            app.project_controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .connections
                .len(),
            graph.connections.len() + 1
        );
        capture(
            &mut app,
            &ctx,
            &adapter_info,
            "/tmp/cell-fusion-released",
            "Connection published only after release",
            true,
        )
        .await;
        for (delta, name) in [(0.11, "merging"), (0.11, "merged"), (0.15, "settled")] {
            let frame = app.update(&collector.next_frame_with_delta(None, delta), SIZE);
            app.process_frame(frame, SIZE);
            assert_eq!(
                app.project_controller
                    .blueprint_snapshot()
                    .unwrap()
                    .document
                    .connections
                    .len(),
                graph.connections.len() + 1
            );
            capture(&mut app, &ctx, &adapter_info, &format!("/tmp/cell-fusion-{name}"),
                "Release feedback merges to original Pin size then fades, without another transaction", true).await;
        }
        let mut manager = input::InputManager::new();
        manager.apply_config(CellEditor::input_config()).unwrap();
        manager.handle_input_event(input::InputEvent::keyboard(
            winit::keyboard::KeyCode::AltLeft,
            winit::event::ElementState::Pressed,
        ));
        app.process_input(&manager.next_frame(), SIZE);
        let points = crate::blueprint_paint::BlueprintPaint::wire_points(start, end);
        collector.pointer_moved(points[points.len() / 2]);
        capture_with_input(
            &mut app,
            &ctx,
            &adapter_info,
            "/tmp/cell-fusion-disconnect-cursor",
            "Option held: retained disconnect cursor over the existing curve",
            true,
            &collector.next_frame_with_delta(None, 0.),
        )
        .await;
    });
}

#[test]
#[ignore = "real Metal full-Workbench silhouette/hover review capture"]
fn capture_scene_selection_and_hover_gpu() {
    pollster::block_on(async {
        let (_temporary, mut app) = scene_fixture();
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

        let result = app.project_controller.scene_import_glb(
            include_bytes!("../../fixtures/two-material-cube.glb").to_vec(),
            "OutlineCubes.glb".into(),
        );
        settle(&mut app, Some(result));
        let result = app.project_controller.scene_instantiate_selected_prefab();
        settle(&mut app, Some(result));
        let first = app.project_controller.scene_selected_entity().unwrap();
        let result = app
            .project_controller
            .scene_set_translation([-1.3, 0.75, 0.]);
        settle(&mut app, Some(result));
        let result = app.project_controller.scene_instantiate_selected_prefab();
        settle(&mut app, Some(result));
        let second = app.project_controller.scene_selected_entity().unwrap();
        let result = app
            .project_controller
            .scene_set_translation([1.3, 0.75, 0.]);
        settle(&mut app, Some(result));
        let result = app.project_controller.select_scene_entity(first);
        settle(&mut app, Some(result));
        app.editor_documents.fit();
        app.refresh_scene_ui();
        capture(&mut app,&ctx,&info,"/tmp/cell-scene-outline-selection","Selected first Prefab instance; true silhouette glow, second shared-model instance unchanged.",true).await;
        let ids = app.editor_documents.active_scene_ids().unwrap();
        let bounds = app
            .declarative
            .runtime()
            .scene()
            .with_widget(ids.viewport, |w| w.bounds())
            .unwrap();
        let snapshot = app.project_controller.scene_snapshot().unwrap();
        let mut picker = crate::scene_preview::ScenePreview::default();
        picker.orbit = app.editor_documents.scene_camera_for_test();
        let mut hover = None;
        'rows: for y in (160..bounds.height() as usize - 30).step_by(12) {
            for x in (80..bounds.width() as usize - 100).step_by(12) {
                let p = Vec2::new(x as f32, y as f32);
                let hit = picker.pick(snapshot, bounds.size(), p).unwrap();
                if let Some(hit) = hit.nearest() {
                    let mut entity = hit.entity;
                    for _ in 0..snapshot.projection.entities.len() + 1 {
                        if entity == cell_3d::projection::ProjectedEntityId::Author(second) {
                            hover = Some(bounds.min + p);
                            break 'rows;
                        }
                        let Some(parent) = snapshot
                            .projection
                            .entities
                            .iter()
                            .find(|e| e.id == entity)
                            .and_then(|e| e.parent)
                        else {
                            break;
                        };
                        entity = parent;
                    }
                }
            }
        }
        let mut input = input::UiInputCollector::default();
        input.pointer_moved(hover.expect("second rendered instance is pickable"));
        capture_with_input(&mut app,&ctx,&info,"/tmp/cell-scene-outline-hover","First instance selected/glowing; second instance hovered with a thin silhouette; same shared geometry, independent identities.",true,&input.next_frame_with_delta(None,0.)).await;
        assert!(
            app.editor_documents
                .scene_highlight_for_test()
                .unwrap()
                .1
                .is_some()
        );
        assert_eq!(app.editor_documents.scene_hovered_for_test(), Some(second));
        input.pointer_left();
        capture_with_input(
            &mut app,
            &ctx,
            &info,
            "/tmp/cell-scene-outline-leave",
            "Pointer leaves viewport; hover removed while selection remains.",
            true,
            &input.next_frame_with_delta(None, 0.),
        )
        .await;
        assert!(
            app.editor_documents
                .scene_highlight_for_test()
                .unwrap()
                .1
                .is_none()
        );
        assert_eq!(app.editor_documents.scene_hovered_for_test(), None);
    });
}
