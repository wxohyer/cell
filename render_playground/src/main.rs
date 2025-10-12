use std::sync::Arc;
use std::time::Instant;

use bytemuck::{Pod, Zeroable};
use log::info;
use render::core::context::RenderContext;
use render::graph::{RenderGraph, pass::forward::ForwardPass, pass::ui::UiPass};
use render::input::InputState;
use render::scene::Scene;
use render::scene::camera::CameraUniform as SceneCameraUniform;
use render::{CameraController, OrbitController, UiSurface};
use wgpu::SurfaceConfiguration;
use wgpu::util::DeviceExt;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowAttributes};

struct PlaygroundApp<'a> {
    window: Option<Arc<Window>>,
    context: Option<RenderContext<'a>>,
    surface_config: Option<SurfaceConfiguration>,
    scene: Scene,
    ui_surface: UiSurface,
    render_graph: RenderGraph,
    input_state: InputState,
    camera_controller: OrbitController,
    last_frame: Instant,
    resources: Option<GfxResources>,
}

impl<'a> PlaygroundApp<'a> {
    fn new() -> Self {
        Self {
            window: None,
            context: None,
            surface_config: None,
            scene: Scene::default(),
            ui_surface: UiSurface::new(1280.0, 720.0),
            render_graph: RenderGraph::new(),
            input_state: InputState::default(),
            camera_controller: OrbitController::new(1.2, 4.0, 6.0),
            last_frame: Instant::now(),
            resources: None,
        }
    }

    fn init_rendering(&mut self, window: Arc<Window>) {
        let instance = Arc::new(wgpu::Instance::default());
        let surface = instance.create_surface(window.clone()).expect("surface");

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .expect("adapter");

        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .expect("device");

        let device = Arc::new(device);
        let queue = Arc::new(queue);

        let size = window.inner_size();
        let surface_caps = surface.get_capabilities(&adapter);
        let format = surface_caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(surface_caps.formats[0]);

        let config = SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: surface_caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };

        let mut context =
            RenderContext::new(instance, device, queue, Some(surface), Some(config.clone()));
        context.configure_surface(config.clone());

        self.ui_surface
            .resize(size.width as f32, size.height as f32);
        let surface_format = config.format;
        self.resources = Some(create_resources(context.device(), surface_format));
        self.context = Some(context);
        self.surface_config = Some(config);
        self.render_graph.add_node(ForwardPass::new());
        self.render_graph.add_node(UiPass::new());
        self.window = Some(window);
    }
}

impl<'a> ApplicationHandler for PlaygroundApp<'a> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        let window = event_loop
            .create_window(
                WindowAttributes::default().with_inner_size(PhysicalSize::new(1280, 720)),
            )
            .expect("window");
        let window = Arc::new(window);

        self.init_rendering(window);
        self.last_frame = Instant::now();
    }

    fn window_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        window_id: winit::window::WindowId,
        event: WindowEvent,
    ) {
        if let Some(window) = self.window.as_ref() {
            if window.id() != window_id {
                return;
            }
        }

        self.input_state.update(&event);

        match event {
            WindowEvent::CloseRequested => {
                _event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                if size.width > 0 && size.height > 0 {
                    if let (Some(ctx), Some(config)) =
                        (self.context.as_mut(), self.surface_config.as_mut())
                    {
                        config.width = size.width;
                        config.height = size.height;
                        ctx.configure_surface(config.clone());
                        self.ui_surface
                            .resize(size.width as f32, size.height as f32);
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let dt = now.duration_since(self.last_frame).as_secs_f32();
                self.last_frame = now;

                self.camera_controller
                    .update(&mut self.scene.camera, &self.input_state, dt);
                if self.context.is_some() {
                    {
                        let ctx = self.context.as_mut().unwrap();
                        self.ui_surface.prepare(ctx);
                        self.render_graph
                            .execute(ctx, &self.scene, &self.ui_surface);
                    }
                    if let Some(ctx) = self.context.as_mut() {
                        let camera_uniform = SceneCameraUniform::from_camera(&self.scene.camera);
                        render_frame(
                            ctx,
                            &mut self.surface_config,
                            self.resources.as_mut(),
                            CameraUniformRaw {
                                view_proj: camera_uniform.view_proj,
                            },
                        );
                    }
                }
                self.input_state.drag_delta = (0.0, 0.0);
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(window) = self.window.as_ref() {
            window.request_redraw();
        }
        event_loop.set_control_flow(winit::event_loop::ControlFlow::Wait);
    }
}

fn main() {
    env_logger::init();
    let event_loop = EventLoop::new().expect("event loop");
    let mut app = PlaygroundApp::new();
    info!("starting render playground");
    event_loop.run_app(&mut app).expect("run app");
}

struct GfxResources {
    pipeline: wgpu::RenderPipeline,
    vertex_buffer: wgpu::Buffer,
    camera_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CameraUniformRaw {
    view_proj: [[f32; 4]; 4],
}

impl CameraUniformRaw {
    fn identity() -> Self {
        Self {
            view_proj: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 3],
    color: [f32; 3],
}

impl Vertex {
    fn layout<'a>() -> wgpu::VertexBufferLayout<'a> {
        const ATTRS: [wgpu::VertexAttribute; 2] =
            wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &ATTRS,
        }
    }
}

const TRIANGLE_VERTICES: &[Vertex] = &[
    Vertex {
        position: [0.0, 0.6, 0.0],
        color: [1.0, 0.2, 0.2],
    },
    Vertex {
        position: [-0.5, -0.4, 0.0],
        color: [0.2, 1.0, 0.2],
    },
    Vertex {
        position: [0.5, -0.4, 0.0],
        color: [0.2, 0.2, 1.0],
    },
];

fn create_resources(device: &wgpu::Device, surface_format: wgpu::TextureFormat) -> GfxResources {
    let camera_bind_group_layout =
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render_playground.camera_bind_group_layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("render_playground.shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("triangle.wgsl").into()),
    });

    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("render_playground.pipeline_layout"),
        bind_group_layouts: &[&camera_bind_group_layout],
        push_constant_ranges: &[],
    });

    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("render_playground.pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[Vertex::layout()],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: surface_format,
                blend: Some(wgpu::BlendState::REPLACE),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    });

    let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render_playground.vertex_buffer"),
        contents: bytemuck::cast_slice(TRIANGLE_VERTICES),
        usage: wgpu::BufferUsages::VERTEX,
    });

    let camera_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render_playground.camera_buffer"),
        contents: bytemuck::bytes_of(&CameraUniformRaw::identity()),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });

    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("render_playground.camera_bind_group"),
        layout: &camera_bind_group_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: camera_buffer.as_entire_binding(),
        }],
    });

    GfxResources {
        pipeline,
        vertex_buffer,
        camera_buffer,
        bind_group,
    }
}

fn render_frame<'a>(
    ctx: &mut RenderContext<'a>,
    surface_config: &mut Option<SurfaceConfiguration>,
    resources: Option<&mut GfxResources>,
    camera_uniform: CameraUniformRaw,
) {
    let surface = match ctx.surface() {
        Some(surface) => surface,
        None => return,
    };
    let device = ctx.device();
    let queue = ctx.queue();

    let frame = match surface.get_current_texture() {
        Ok(frame) => frame,
        Err(err) => {
            if matches!(err, wgpu::SurfaceError::Outdated | wgpu::SurfaceError::Lost) {
                if let Some(config) = surface_config.clone() {
                    ctx.configure_surface(config);
                }
            }
            return;
        }
    };

    let view = frame
        .texture
        .create_view(&wgpu::TextureViewDescriptor::default());

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("render_playground.encoder"),
    });

    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("render_playground.pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.05,
                        g: 0.08,
                        b: 0.12,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });

        if let Some(res) = resources {
            queue.write_buffer(&res.camera_buffer, 0, bytemuck::bytes_of(&camera_uniform));
            pass.set_pipeline(&res.pipeline);
            pass.set_bind_group(0, &res.bind_group, &[]);
            pass.set_vertex_buffer(0, res.vertex_buffer.slice(..));
            pass.draw(0..3, 0..1);
        }
    }

    queue.submit(std::iter::once(encoder.finish()));
    frame.present();
}
