use bytemuck::{Pod, Zeroable};
use eui::{
    Button, ButtonEvent, ContextMenu, Label, MenuItem, MenuItemId, Panel, PanelStyle, PointerState,
    ProgressBar, Slider, Text, TextEditState, TextInput, TextStyle, UiInput, UiScene,
};
use log::info;
use math::{Color32, UiMesh, Vec2};
use std::{collections::HashMap, num::NonZeroU64, sync::Arc};
use wgpu::{SurfaceTargetUnsafe, util::DeviceExt};
use winit::{
    dpi::PhysicalSize,
    event::{ElementState, Event, Ime, MouseButton, WindowEvent},
    event_loop::{ControlFlow, EventLoop},
    keyboard::{Key, NamedKey},
    window::WindowBuilder,
};

fn main() {
    env_logger::init();

    let event_loop = EventLoop::new().expect("failed to create event loop");
    let window = WindowBuilder::new()
        .with_title("EUI Controls Test")
        .with_inner_size(PhysicalSize::new(800, 480))
        .build(&event_loop)
        .expect("failed to build window");
    window.set_ime_allowed(true);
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
    ui_ids: UiIds,
    menu_labels: HashMap<MenuItemId, String>,
    menu_visible: bool,
    pending_text_edit: Option<TextEditState>,
    pointer_position: Option<Vec2>,
    pointer_down: bool,
    pointer_pressed: bool,
    pointer_released: bool,
    activate_requested: bool,
}

struct UiIds {
    launch_button: eui::WidgetId,
    menu_button: eui::WidgetId,
    slider: eui::WidgetId,
    progress_bar: eui::WidgetId,
    text_input: eui::WidgetId,
    status_label: eui::WidgetId,
    context_menu: eui::WidgetId,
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
        let UiBuildResult {
            panel,
            ids,
            menu_labels,
        } = build_test_panel();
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
            ui_ids: ids,
            menu_labels,
            menu_visible: false,
            pending_text_edit: None,
            pointer_position: None,
            pointer_down: false,
            pointer_pressed: false,
            pointer_released: false,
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
                    match &event.logical_key {
                        Key::Named(named) => match named {
                            NamedKey::Space => {
                                if let Some(text) = event.text.as_deref() {
                                    self.push_text_edit(text);
                                } else {
                                    self.push_text_edit(" ");
                                }
                                self.activate_requested = true;
                                return true;
                            }
                            NamedKey::Enter => {
                                self.activate_requested = true;
                                let edit = self
                                    .pending_text_edit
                                    .get_or_insert_with(TextEditState::default);
                                edit.submit = true;
                                return true;
                            }
                            NamedKey::Backspace => {
                                let edit = self
                                    .pending_text_edit
                                    .get_or_insert_with(TextEditState::default);
                                edit.backspace += 1;
                                return true;
                            }
                            NamedKey::Delete => {
                                let edit = self
                                    .pending_text_edit
                                    .get_or_insert_with(TextEditState::default);
                                edit.delete += 1;
                                return true;
                            }
                            NamedKey::ArrowLeft => {
                                let edit = self
                                    .pending_text_edit
                                    .get_or_insert_with(TextEditState::default);
                                edit.move_left += 1;
                                return true;
                            }
                            NamedKey::ArrowRight => {
                                let edit = self
                                    .pending_text_edit
                                    .get_or_insert_with(TextEditState::default);
                                edit.move_right += 1;
                                return true;
                            }
                            NamedKey::Home => {
                                let edit = self
                                    .pending_text_edit
                                    .get_or_insert_with(TextEditState::default);
                                edit.move_to_start = true;
                                return true;
                            }
                            NamedKey::End => {
                                let edit = self
                                    .pending_text_edit
                                    .get_or_insert_with(TextEditState::default);
                                edit.move_to_end = true;
                                return true;
                            }
                            _ => {}
                        },
                        _ => {}
                    }

                    if let Some(text) = event.text.as_deref() {
                        self.push_text_edit(text);
                        return true;
                    }
                }
                false
            }
            WindowEvent::Ime(ime_event) => {
                if let Ime::Commit(text) = ime_event {
                    if !text.is_empty() {
                        self.push_text_edit(&text);
                    }
                    return true;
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

        let input = UiInput {
            pointer: pointer_state,
            pointer_pressed: self.pointer_pressed,
            activate: self.activate_requested,
            text_edit: self.pending_text_edit.take(),
        };

        let frame = self.scene.update(
            Vec2::new(self.size.width as f32, self.size.height as f32),
            input,
        );

        for (id, event) in &frame.button_events {
            if *id == self.ui_ids.launch_button {
                match event {
                    ButtonEvent::Pressed => self.set_status("Launch button pressed"),
                    ButtonEvent::Clicked => self.set_status("Launch button clicked"),
                    ButtonEvent::Released => self.set_status("Launch button released"),
                    ButtonEvent::None => {}
                }
            } else if *id == self.ui_ids.menu_button {
                if let ButtonEvent::Clicked = event {
                    let new_visible = !self.menu_visible;
                    self.set_menu_visible(new_visible);
                    if new_visible {
                        self.set_status("Context menu opened");
                    } else {
                        self.set_status("Context menu hidden");
                    }
                }
            }
        }

        for (id, response) in &frame.slider_events {
            if *id == self.ui_ids.slider {
                if response.changed {
                    self.set_progress(response.value);
                    self.set_status(&format!("Slider value: {:.0}", response.value));
                } else if response.drag_started {
                    self.set_status("Slider drag started");
                } else if response.drag_ended {
                    self.set_status("Slider drag ended");
                }
            }
        }

        for (id, event) in &frame.text_input_events {
            if *id == self.ui_ids.text_input {
                if event.changed {
                    if let Some(text) = self
                        .with_widget_mut(self.ui_ids.text_input, |input: &mut TextInput| {
                            input.text().to_string()
                        })
                    {
                        self.set_status(&format!("Text input changed: {}", text));
                    }
                }
                if event.submitted {
                    if let Some(text) = self
                        .with_widget_mut(self.ui_ids.text_input, |input: &mut TextInput| {
                            input.text().to_string()
                        })
                    {
                        self.set_status(&format!("Text submitted: {}", text));
                    } else {
                        self.set_status("Text submitted");
                    }
                }
                if event.focus_requested {
                    self.set_status("Text input focused");
                }
            }
        }

        for (id, event) in &frame.context_menu_events {
            if *id == self.ui_ids.context_menu {
                if let Some(selected) = event.selected {
                    if let Some(label) = self.menu_labels.get(&selected) {
                        self.set_status(&format!("Menu selected: {}", label));
                    } else {
                        self.set_status("Menu item selected");
                    }
                    self.set_menu_visible(false);
                } else if event.dismissed {
                    self.set_status("Context menu dismissed");
                    self.set_menu_visible(false);
                }
            }
        }

        let mesh = frame.mesh;
        self.ensure_font_texture();
        self.upload_mesh(mesh);

        self.pointer_pressed = false;
        self.pointer_released = false;
        self.activate_requested = false;
    }

    fn set_status(&mut self, message: &str) {
        info!("{message}");
        let _ = self.with_widget_mut(self.ui_ids.status_label, |label: &mut Label| {
            label.set_text(format!("状态: {message}"));
        });
    }

    fn set_progress(&mut self, value: f32) {
        let _ = self.with_widget_mut(self.ui_ids.progress_bar, |bar: &mut ProgressBar| {
            bar.set_value(value);
        });
    }

    fn set_menu_visible(&mut self, visible: bool) {
        self.menu_visible = visible;
        let _ = self.with_widget_mut(self.ui_ids.context_menu, |menu: &mut ContextMenu| {
            menu.set_visible(visible);
        });
    }

    fn push_text_edit(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let edit = self
            .pending_text_edit
            .get_or_insert_with(TextEditState::default);
        let insert = edit.insert.get_or_insert_with(String::new);
        insert.push_str(text);
    }

    fn with_widget_mut<T: 'static, F, R>(&mut self, id: eui::WidgetId, f: F) -> Option<R>
    where
        F: FnOnce(&mut T) -> R,
    {
        let panel = self.scene.root_mut();
        let widget = panel.child_mut(id)?;
        widget.as_any_mut().downcast_mut::<T>().map(f)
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

struct UiBuildResult {
    panel: Panel,
    ids: UiIds,
    menu_labels: HashMap<MenuItemId, String>,
}

fn build_test_panel() -> UiBuildResult {
    let mut panel = Panel::new(PanelStyle::default());
    panel.set_padding(24.0);
    panel.set_spacing(16.0);

    panel.push(Text::new("EUI 控件测试", TextStyle::default()));

    let mut showcase_label = Label::new("标签控件示例：可以设置背景与边框");
    {
        let style = showcase_label.style_mut();
        style.background = Some(Color32::from_rgb(50, 50, 60));
        style.border_color = Some(Color32::from_rgb(90, 90, 100));
        style.border_width = 1.0;
    }
    panel.push(showcase_label);

    let launch_button = panel.push(Button::new("Launch Sequence"));
    let menu_button = panel.push(Button::new("Toggle Context Menu"));

    let mut slider = Slider::new(0.0, 100.0);
    slider.set_value(40.0);
    let slider_id = panel.push(slider);

    let mut progress = ProgressBar::new(0.0, 100.0);
    progress.set_value(40.0);
    let progress_bar = panel.push(progress);

    let mut text_input = TextInput::new();
    text_input.set_placeholder("在此输入文本，按 Enter 提交");
    let text_input_id = panel.push(text_input);

    let mut status_label = Label::new("状态: 等待交互");
    {
        let style = status_label.style_mut();
        style.background = Some(Color32::from_rgb(45, 45, 52));
        style.border_color = Some(Color32::from_rgb(80, 80, 90));
        style.border_width = 1.0;
    }
    let status_label_id = panel.push(status_label);

    let mut context_menu = ContextMenu::new(Default::default());
    let mut menu_labels = HashMap::new();
    for label in ["打开", "保存", "另存为", "关闭"] {
        let item = MenuItem::new(label);
        menu_labels.insert(item.id, label.to_string());
        context_menu.add_item(item);
    }
    context_menu.set_visible(false);
    let context_menu_id = panel.push(context_menu);

    UiBuildResult {
        panel,
        ids: UiIds {
            launch_button,
            menu_button,
            slider: slider_id,
            progress_bar,
            text_input: text_input_id,
            status_label: status_label_id,
            context_menu: context_menu_id,
        },
        menu_labels,
    }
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
