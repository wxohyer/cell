use bytemuck::{Pod, Zeroable};
use eui::{
    Button, ButtonEvent, Panel, PanelStyle, PointerState, Text, TextStyle, UiScene, Widget,
    WidgetInteraction,
};
use log::info;
use math::{Color32, UiMesh, Vec2};
use std::{num::NonZeroU64, sync::Arc};
use wgpu::{SurfaceTargetUnsafe, util::DeviceExt};
use winit::{
    dpi::PhysicalSize,
    event::{ElementState, Event, MouseButton, WindowEvent},
    event_loop::{ControlFlow, EventLoop},
    keyboard::{Key, NamedKey},
    window::WindowBuilder,
};

fn main() {
    env_logger::init();

    let event_loop = EventLoop::new().expect("failed to create event loop");
    let window = WindowBuilder::new()
        .with_title("EUI Button Test")
        .with_inner_size(PhysicalSize::new(800, 480))
        .build(&event_loop)
        .expect("failed to build window");
    let window = Arc::new(window);

    let mut state = pollster::block_on(State::new(window.clone()));

    let event_loop = event_loop;
    event_loop
        .run(move |event, target| {
            target.set_control_flow(ControlFlow::Poll);
            match event {
                Event::WindowEvent { event, window_id } if window_id == window.id() => {
                    if !state.input(&event) {
                        match event {
                            WindowEvent::CloseRequested => target.exit(),
                            WindowEvent::Resized(size) => state.resize(size),
                            WindowEvent::ScaleFactorChanged { .. } => {
                                state.resize(window.inner_size());
                            }
                            WindowEvent::RedrawRequested => {
                                if let Err(err) = state.render() {
                                    match err {
                                        wgpu::SurfaceError::Lost => state.resize(state.size),
                                        wgpu::SurfaceError::OutOfMemory => target.exit(),
                                        other => eprintln!("render error: {other:?}"),
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Event::AboutToWait => {
                    state.update_ui();
                    window.request_redraw();
                }
                _ => {}
            }
        })
        .expect("event loop exited with error");
}

struct State {
    _window: Arc<winit::window::Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    size: PhysicalSize<u32>,
    pipeline: wgpu::RenderPipeline,
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    num_indices: u32,
    uniform_buffer: wgpu::Buffer,
    uniform_bind_group: wgpu::BindGroup,
    font_bind_group_layout: wgpu::BindGroupLayout,
    font_bind_group: wgpu::BindGroup,
    glyph_texture: wgpu::Texture,
    glyph_texture_view: wgpu::TextureView,
    glyph_sampler: wgpu::Sampler,
    glyph_texture_size: (u32, u32),
    font_atlas: eui::SharedFontAtlas,
    scene: UiScene,
    button_id: eui::WidgetId,
    pointer_position: Option<Vec2>,
    pointer_down: bool,
    pointer_pressed: bool,
    pointer_released: bool,
    button_focused: bool,
    activate_requested: bool,
}

impl State {
    async fn new(window: Arc<winit::window::Window>) -> Self {
        let size = window.inner_size();

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            ..Default::default()
        });
        let surface_target = unsafe {
            SurfaceTargetUnsafe::from_window(window.as_ref())
                .expect("failed to create surface target")
        };
        let surface = unsafe { instance.create_surface_unsafe(surface_target) }
            .expect("Failed to create surface");
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            })
            .await
            .expect("Failed to request adapter");
        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("Device"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::default(),
                },
                None,
            )
            .await
            .expect("Failed to request device");

        let surface_caps = surface.get_capabilities(&adapter);
        let format = surface_caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(surface_caps.formats[0]);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: surface_caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("UI Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });

        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: NonZeroU64::new(std::mem::size_of::<ScreenUniform>() as u64),
                },
                count: None,
            }],
            label: Some("uniform layout"),
        });

        let font_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
            label: Some("font layout"),
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pipeline layout"),
            bind_group_layouts: &[&uniform_layout, &font_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ui pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs_main",
                buffers: &[GpuVertex::desc()],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: "fs_main",
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
        });

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("screen uniform"),
            size: std::mem::size_of::<ScreenUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            layout: &uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
            label: Some("uniform bind group"),
        });

        let empty_vertices = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("vertex buffer"),
            size: 4,
            usage: wgpu::BufferUsages::VERTEX,
            mapped_at_creation: false,
        });
        let empty_indices = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("index buffer"),
            size: 4,
            usage: wgpu::BufferUsages::INDEX,
            mapped_at_creation: false,
        });

        let glyph_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("glyph sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let font = eui::FontAtlas::from_bytes(include_bytes!("../../../eui/assets/simsun.ttf"));
        let mut panel = Panel::new(PanelStyle::default());
        panel.set_padding(24.0);
        panel.set_spacing(16.0);
        panel.push(Text::new("EUI Button Test", TextStyle::default()));
        let button_id = panel.push(Button::new("Launch Sequence"));
        let scene = UiScene::with_font(panel, font);
        let font_atlas = scene.font_atlas();
        let (atlas_width, atlas_height) = {
            let atlas = font_atlas.borrow();
            atlas.texture_dimensions()
        };
        let atlas_width = atlas_width.max(1);
        let atlas_height = atlas_height.max(1);

        let glyph_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("glyph atlas"),
            size: wgpu::Extent3d {
                width: atlas_width,
                height: atlas_height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let glyph_texture_view = glyph_texture.create_view(&wgpu::TextureViewDescriptor::default());

        let font_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            layout: &font_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&glyph_texture_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&glyph_sampler),
                },
            ],
            label: Some("font bind group"),
        });

        let mut state = Self {
            _window: window.clone(),
            surface,
            device,
            queue,
            config,
            size,
            pipeline,
            vertex_buffer: empty_vertices,
            index_buffer: empty_indices,
            num_indices: 0,
            uniform_buffer,
            uniform_bind_group,
            font_bind_group_layout: font_layout,
            font_bind_group,
            glyph_texture,
            glyph_texture_view,
            glyph_sampler,
            glyph_texture_size: (atlas_width, atlas_height),
            font_atlas,
            scene,
            button_id,
            pointer_position: None,
            pointer_down: false,
            pointer_pressed: false,
            pointer_released: false,
            button_focused: false,
            activate_requested: false,
        };

        state.update_uniforms();
        state.ensure_font_texture();
        state.update_ui();
        state
    }

    fn input(&mut self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer_position = Some(Vec2::new(position.x as f32, position.y as f32));
                true
            }
            WindowEvent::MouseInput { state, button, .. } if *button == MouseButton::Left => {
                match state {
                    ElementState::Pressed => {
                        self.pointer_down = true;
                        self.pointer_pressed = true;
                    }
                    ElementState::Released => {
                        self.pointer_down = false;
                        self.pointer_released = true;
                    }
                }
                true
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed {
                    if let Key::Named(named) = &event.logical_key {
                        if *named == NamedKey::Space || *named == NamedKey::Enter {
                            self.activate_requested = true;
                            return true;
                        }
                    }
                }
                false
            }
            _ => false,
        }
    }

    fn resize(&mut self, new_size: PhysicalSize<u32>) {
        if new_size.width == 0 || new_size.height == 0 {
            return;
        }
        self.size = new_size;
        self.config.width = new_size.width;
        self.config.height = new_size.height;
        self.surface.configure(&self.device, &self.config);
        self.update_uniforms();
    }

    fn update_uniforms(&self) {
        let uniform = ScreenUniform {
            size: [self.size.width as f32, self.size.height as f32],
        };
        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniform));
    }

    fn ensure_font_texture(&mut self) {
        let mut atlas = self.font_atlas.borrow_mut();
        let (width, height) = atlas.texture_dimensions();
        if width == 0 || height == 0 {
            return;
        }

        let needs_resize = self.glyph_texture_size != (width, height);
        if needs_resize {
            self.glyph_texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("glyph atlas"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            self.glyph_texture_view = self
                .glyph_texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            self.font_bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                layout: &self.font_bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&self.glyph_texture_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.glyph_sampler),
                    },
                ],
                label: Some("font bind group"),
            });
            self.glyph_texture_size = (width, height);
        }

        if needs_resize || atlas.take_dirty() {
            let data = atlas.texture_data();
            if !data.is_empty() {
                self.queue.write_texture(
                    wgpu::ImageCopyTexture {
                        texture: &self.glyph_texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    data,
                    wgpu::ImageDataLayout {
                        offset: 0,
                        bytes_per_row: Some(width),
                        rows_per_image: Some(height),
                    },
                    wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
    }

    fn update_ui(&mut self) {
        let pointer_state = self.pointer_position.map(|position| PointerState {
            position,
            pressed: self.pointer_down,
            released: self.pointer_released,
        });

        if let Some(button) = self.scene.root_mut().child_button_mut(self.button_id) {
            if self.pointer_pressed {
                if let Some(pointer) = pointer_state {
                    let inside = point_in_rect(button.bounds(), pointer.position);
                    self.button_focused = inside;
                }
            }

            let interaction = WidgetInteraction {
                pointer: pointer_state,
                focus: self.button_focused,
                activate: self.activate_requested,
                text_edit: None,
            };

            let event = button.update_interaction(interaction);
            self.button_focused = button.is_focused();
            match event {
                ButtonEvent::Pressed => info!("Button pressed"),
                ButtonEvent::Clicked => info!("Button clicked"),
                ButtonEvent::Released => info!("Button released"),
                ButtonEvent::None => {}
            }
        }

        let mesh = self
            .scene
            .render(Vec2::new(self.size.width as f32, self.size.height as f32));
        self.ensure_font_texture();
        self.upload_mesh(mesh);

        self.pointer_pressed = false;
        self.pointer_released = false;
        self.activate_requested = false;
    }

    fn upload_mesh(&mut self, mesh: UiMesh) {
        let mut vertices = Vec::with_capacity(mesh.vertices.len() + mesh.glyphs.len() * 4);
        for vertex in mesh.vertices {
            vertices.push(GpuVertex::colored(vertex.pos, vertex.color));
        }

        let mut indices = mesh.indices;
        let mut base_index = vertices.len() as u32;
        for glyph in mesh.glyphs {
            let min = glyph.min;
            let max = glyph.max;
            let color = glyph.color;
            let quad_vertices = [
                GpuVertex::textured(min, color, glyph.uv_min),
                GpuVertex::textured(
                    Vec2::new(max.x, min.y),
                    color,
                    Vec2::new(glyph.uv_max.x, glyph.uv_min.y),
                ),
                GpuVertex::textured(max, color, glyph.uv_max),
                GpuVertex::textured(
                    Vec2::new(min.x, max.y),
                    color,
                    Vec2::new(glyph.uv_min.x, glyph.uv_max.y),
                ),
            ];
            vertices.extend_from_slice(&quad_vertices);
            indices.extend_from_slice(&[
                base_index,
                base_index + 1,
                base_index + 2,
                base_index,
                base_index + 2,
                base_index + 3,
            ]);
            base_index += 4;
        }

        if vertices.is_empty() {
            self.num_indices = 0;
            return;
        }

        self.vertex_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("ui vertices"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });

        self.index_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("ui indices"),
                contents: bytemuck::cast_slice(&indices),
                usage: wgpu::BufferUsages::INDEX,
            });

        self.num_indices = indices.len() as u32;
    }

    fn render(&mut self) -> Result<(), wgpu::SurfaceError> {
        let output = self.surface.get_current_texture()?;
        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("render encoder"),
            });

        {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ui pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            render_pass.set_pipeline(&self.pipeline);
            render_pass.set_bind_group(0, &self.uniform_bind_group, &[]);
            render_pass.set_bind_group(1, &self.font_bind_group, &[]);
            render_pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
            render_pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            if self.num_indices > 0 {
                render_pass.draw_indexed(0..self.num_indices, 0, 0..1);
            }
        }

        self.queue.submit(Some(encoder.finish()));
        output.present();
        Ok(())
    }
}

fn point_in_rect(rect: math::Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuVertex {
    position: [f32; 2],
    color: [f32; 4],
    uv: [f32; 2],
    mode: f32,
}

impl GpuVertex {
    fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GpuVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 8,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 24,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32,
                },
            ],
        }
    }

    fn colored(pos: Vec2, color: Color32) -> Self {
        let [r, g, b, a] = color.to_rgba();
        Self {
            position: [pos.x, pos.y],
            color: [
                r as f32 / 255.0,
                g as f32 / 255.0,
                b as f32 / 255.0,
                a as f32 / 255.0,
            ],
            uv: [0.0, 0.0],
            mode: 0.0,
        }
    }

    fn textured(pos: Vec2, color: Color32, uv: Vec2) -> Self {
        let [r, g, b, a] = color.to_rgba();
        Self {
            position: [pos.x, pos.y],
            color: [
                r as f32 / 255.0,
                g as f32 / 255.0,
                b as f32 / 255.0,
                a as f32 / 255.0,
            ],
            uv: [uv.x, uv.y],
            mode: 1.0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ScreenUniform {
    size: [f32; 2],
}
