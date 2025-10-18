use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

use animation::{AnimTarget, Animation, AnimationDatabase, AnimationEvent, Animator, Easing};
use bytemuck::{Pod, Zeroable};
use eui::{
    Button, ButtonEvent, Label, Panel, ProgressBar, ProgressBarStyle, SharedFontAtlas, UiFrame,
    UiRuntime, WidgetId,
};
use input::{InputFrame, InputManager, UiInputFrame};
use math::{Color32, Hsva, UiMesh, Vec2, Vertex};
use wgpu::{SurfaceTargetUnsafe, TexelCopyBufferLayout, TexelCopyTextureInfo, util::DeviceExt};
use winit::{
    dpi::PhysicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoop},
    window::{CursorIcon as WinitCursorIcon, Window, WindowAttributes},
};

const EASING_PRESETS: &[(&str, &str)] = &[
    ("线性 Linear", "linear"),
    ("Ease", "ease"),
    ("Ease In Quad", "ease_in_quad"),
    ("Ease Out Cubic", "ease_out_cubic"),
    ("Ease InOut Quint", "ease_in_out_quint"),
    ("Ease Out Back", "ease_out_back"),
    ("Ease Out Bounce", "ease_out_bounce"),
    ("Ease InOut Elastic", "ease_in_out_elastic"),
];
const ANIMATION_DURATION: f32 = 1.2;

fn main() {
    env_logger::init();

    let event_loop = EventLoop::new().expect("failed to create event loop");
    let window_attributes = WindowAttributes::default()
        .with_title("UI Animation Showcase")
        .with_inner_size(PhysicalSize::new(960, 600));
    #[allow(deprecated)]
    let window = Arc::new(
        event_loop
            .create_window(window_attributes)
            .expect("failed to create window"),
    );

    let mut app = pollster::block_on(AnimationApp::new(window.clone()));

    #[allow(deprecated)]
    event_loop
        .run(move |event, target| {
            target.set_control_flow(ControlFlow::Poll);
            match event {
                Event::WindowEvent { event, window_id } if window_id == window.id() => {
                    if !app.handle_window_event(&event) {
                        match event {
                            WindowEvent::CloseRequested => target.exit(),
                            WindowEvent::Resized(size) => app.resize(size),
                            WindowEvent::ScaleFactorChanged { .. } => {
                                app.resize(window.inner_size());
                            }
                            WindowEvent::RedrawRequested => {
                                if let Err(err) = app.render() {
                                    match err {
                                        wgpu::SurfaceError::Lost => app.resize(app.current_size()),
                                        wgpu::SurfaceError::OutOfMemory => target.exit(),
                                        other => log::error!("render error: {other:?}"),
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Event::AboutToWait => {
                    app.advance();
                    window.request_redraw();
                }
                _ => {}
            }
        })
        .expect("event loop exited with error");
}

#[derive(Default)]
struct AnimatedShared {
    progress: f32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PlayState {
    Idle,
    Playing,
    Finished,
}

impl Default for PlayState {
    fn default() -> Self {
        PlayState::Idle
    }
}

struct AnimationApp {
    window: Arc<Window>,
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
    ui: AnimationUi,
    input: InputManager,
    last_input: InputFrame,
    current_cursor_icon: Option<eui::CursorIcon>,
    animator: Animator,
    shared: Arc<Mutex<AnimatedShared>>,
    easing_index: usize,
    database: AnimationDatabase,
    play_state: PlayState,
    last_frame: Instant,
}

impl AnimationApp {
    async fn new(window: Arc<Window>) -> Self {
        let size = window.inner_size();

        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            ..Default::default()
        });
        let surface_target = unsafe {
            SurfaceTargetUnsafe::from_window(window.as_ref())
                .expect("failed to create surface target")
        };
        let surface = unsafe { instance.create_surface_unsafe(surface_target) }
            .expect("failed to create surface");
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            })
            .await
            .expect("failed to request adapter");
        let device_descriptor = wgpu::DeviceDescriptor {
            label: Some("animation ui device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            ..Default::default()
        };
        let (device, queue) = adapter
            .request_device(&device_descriptor)
            .await
            .expect("failed to request device");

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
            label: Some("animation ui shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("ui_shader.wgsl").into()),
        });

        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("screen uniform layout"),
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

        let font_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("glyph bind group layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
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
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("animation ui pipeline layout"),
            bind_group_layouts: &[&uniform_layout, &font_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("animation ui pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[GpuVertex::desc()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("screen uniform buffer"),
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
            label: Some("screen uniform bind group"),
        });

        let empty_vertex = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ui vertices"),
            size: 4,
            usage: wgpu::BufferUsages::VERTEX,
            mapped_at_creation: false,
        });
        let empty_index = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ui indices"),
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

        let ui = AnimationUi::new(EASING_PRESETS[0].0);
        let font_atlas = ui.font_atlas();
        let (atlas_width, atlas_height) = {
            let atlas = font_atlas.borrow();
            atlas.texture_dimensions()
        };
        let glyph_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("glyph atlas"),
            size: wgpu::Extent3d {
                width: atlas_width.max(1),
                height: atlas_height.max(1),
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
            label: Some("glyph bind group"),
        });

        let mut database = AnimationDatabase::with_builtin_curves();
        // Ensure presets exist even if the internal set changes.
        for &(_, key) in EASING_PRESETS {
            let key_string = key.to_string();
            database.register_curve_if_absent(key_string, || {
                let easing = match key {
                    "linear" => Easing::Linear,
                    "ease" => Easing::Ease,
                    "ease_in_quad" => Easing::QuadIn,
                    "ease_out_cubic" => Easing::CubicOut,
                    "ease_in_out_quint" => Easing::QuintInOut,
                    "ease_out_back" => Easing::BackOut,
                    "ease_out_bounce" => Easing::BounceOut,
                    "ease_in_out_elastic" => Easing::ElasticInOut,
                    _ => Easing::Ease,
                };
                easing.curve()
            });
        }

        let app = Self {
            window,
            surface,
            device,
            queue,
            config,
            size,
            pipeline,
            vertex_buffer: empty_vertex,
            index_buffer: empty_index,
            num_indices: 0,
            uniform_buffer,
            uniform_bind_group,
            font_bind_group_layout: font_layout,
            font_bind_group,
            glyph_texture,
            glyph_texture_view,
            glyph_sampler,
            glyph_texture_size: (atlas_width, atlas_height),
            ui,
            input: InputManager::new(),
            last_input: InputFrame::default(),
            current_cursor_icon: None,
            animator: Animator::new(),
            shared: Arc::new(Mutex::new(AnimatedShared::default())),
            easing_index: 0,
            database,
            play_state: PlayState::Idle,
            last_frame: Instant::now(),
        };

        app.update_uniforms();
        app
    }

    fn handle_window_event(&mut self, event: &WindowEvent) -> bool {
        self.input.handle_window_event(event);
        false
    }

    fn current_size(&self) -> PhysicalSize<u32> {
        self.size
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

    fn advance(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32();
        self.last_frame = now;

        let frame = self.input.next_frame();
        self.last_input = frame;
        self.update_ui(dt);
    }

    fn update_ui(&mut self, dt: f32) {
        self.ui.apply_input(self.last_input.ui());
        let screen = Vec2::new(self.size.width as f32, self.size.height as f32);
        let frame = self.ui.run_frame(screen);
        let actions = self.ui.process_events(&frame);
        self.handle_ui_actions(actions);

        self.update_animation(dt);
        let progress_color = self.sync_animation_to_ui();

        if matches!(self.play_state, PlayState::Playing) {
            self.ui.set_status_background(Some(progress_color));
        } else if matches!(self.play_state, PlayState::Finished) {
            self.ui
                .set_status_background(Some(Color32::from_rgb(54, 88, 122)));
        } else {
            self.ui.set_status_background(None);
        }

        let mesh = self.ui.render(screen);
        self.ensure_font_texture();
        self.upload_mesh(mesh);
        self.apply_cursor_icon(frame.cursor_icon);
    }

    fn handle_ui_actions(&mut self, actions: UiActions) {
        if actions.cycle_easing {
            self.cycle_easing();
        }
        if actions.start_animation {
            self.start_animation();
        }
    }

    fn current_easing(&self) -> (&'static str, &'static str) {
        EASING_PRESETS[self.easing_index]
    }

    fn cycle_easing(&mut self) {
        self.easing_index = (self.easing_index + 1) % EASING_PRESETS.len();
        let (label, _) = self.current_easing();
        self.ui.set_easing(label);
        self.reset_animation_state();
    }

    fn reset_animation_state(&mut self) {
        if let Ok(mut shared) = self.shared.lock() {
            shared.progress = 0.0;
        }
        self.play_state = PlayState::Idle;
        self.animator = Animator::new();
        let _ = self.ui.set_progress(0.0);
        self.ui.set_status("点击“播放动画”启动缓动演示");
        self.ui.set_status_background(None);
        self.ui.set_play_button_label("播放动画");
    }

    fn start_animation(&mut self) {
        self.animator = Animator::new();
        if let Ok(mut shared) = self.shared.lock() {
            shared.progress = 0.0;
        }

        let (_, key) = self.current_easing();
        let curve = self
            .database
            .curve(key)
            .unwrap_or_else(|| panic!("missing curve for {key}"));

        let getter_state = Arc::clone(&self.shared);
        let setter_state = Arc::clone(&self.shared);
        let target = AnimTarget::new(
            move || getter_state.lock().map(|s| s.progress).unwrap_or(0.0),
            move |value: f32| {
                if let Ok(mut s) = setter_state.lock() {
                    s.progress = value.clamp(0.0, 1.0);
                }
            },
        );

        let mut animation = Animation::new(0.0f32, 1.0f32, ANIMATION_DURATION, curve, target);
        animation.on_start = Some(AnimationEvent {
            name: "animation_start".into(),
            payload: None,
        });
        animation.on_end = Some(AnimationEvent {
            name: "animation_end".into(),
            payload: None,
        });
        self.animator.add_anim(animation);

        self.play_state = PlayState::Playing;
        self.ui.set_play_button_label("重新播放");
    }

    fn update_animation(&mut self, dt: f32) {
        self.animator.update(dt);
        if !self.animator.events.is_empty() {
            for event in self.animator.events.drain(..) {
                match event.name.as_str() {
                    "animation_start" => {
                        self.play_state = PlayState::Playing;
                    }
                    "animation_end" => {
                        if let Ok(mut shared) = self.shared.lock() {
                            shared.progress = 1.0;
                        }
                        self.play_state = PlayState::Finished;
                    }
                    _ => {}
                }
            }
        }
    }

    fn sync_animation_to_ui(&mut self) -> Color32 {
        let progress = self
            .shared
            .lock()
            .map(|s| s.progress)
            .unwrap_or_default()
            .clamp(0.0, 1.0);
        let color = self.ui.set_progress(progress);

        match self.play_state {
            PlayState::Idle => {
                self.ui.set_status("点击“播放动画”启动缓动演示");
                self.ui.set_status_background(None);
            }
            PlayState::Playing => {
                let (label, _) = self.current_easing();
                self.ui.set_status(&format!(
                    "播放中：{label} · {:>3}%",
                    (progress * 100.0).round()
                ))
            }
            PlayState::Finished => {
                self.ui.set_status("播放完成，点击“重新播放”可再次观看");
            }
        }

        color
    }

    fn ensure_font_texture(&mut self) {
        let font_atlas = self.ui.font_atlas();
        let mut atlas = font_atlas.borrow_mut();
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
                label: Some("glyph bind group"),
            });
            self.glyph_texture_size = (width, height);
        }

        if needs_resize || atlas.take_dirty() {
            let data = atlas.texture_data();
            if !data.is_empty() {
                self.queue.write_texture(
                    TexelCopyTextureInfo {
                        texture: &self.glyph_texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    data,
                    TexelCopyBufferLayout {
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

    fn upload_mesh(&mut self, mesh: UiMesh) {
        let mut vertices = Vec::with_capacity(mesh.vertices.len() + mesh.glyphs.len() * 4);
        for vertex in mesh.vertices {
            vertices.push(GpuVertex::from_geometry(vertex));
        }

        let mut indices = mesh.indices;
        let mut base_index = vertices.len() as u32;
        for glyph in mesh.glyphs {
            let min = glyph.min;
            let max = glyph.max;
            let color = glyph.color;
            let clip_min = glyph.clip_min;
            let clip_max = glyph.clip_max;
            let quad_vertices = [
                GpuVertex::textured(min, color, glyph.uv_min, clip_min, clip_max),
                GpuVertex::textured(
                    Vec2::new(max.x, min.y),
                    color,
                    Vec2::new(glyph.uv_max.x, glyph.uv_min.y),
                    clip_min,
                    clip_max,
                ),
                GpuVertex::textured(max, color, glyph.uv_max, clip_min, clip_max),
                GpuVertex::textured(
                    Vec2::new(min.x, max.y),
                    color,
                    Vec2::new(glyph.uv_min.x, glyph.uv_max.y),
                    clip_min,
                    clip_max,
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

    fn apply_cursor_icon(&mut self, icon: Option<eui::CursorIcon>) {
        if self.current_cursor_icon == icon {
            return;
        }
        self.current_cursor_icon = icon;
        let mapped = icon
            .map(map_cursor_icon)
            .unwrap_or(WinitCursorIcon::Default);
        self.window.set_cursor(mapped);
    }

    fn render(&mut self) -> Result<(), wgpu::SurfaceError> {
        let output = self.surface.get_current_texture()?;
        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("animation ui encoder"),
            });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("animation ui pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.08,
                            g: 0.08,
                            b: 0.1,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.uniform_bind_group, &[]);
            pass.set_bind_group(1, &self.font_bind_group, &[]);
            pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
            pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            if self.num_indices > 0 {
                pass.draw_indexed(0..self.num_indices, 0, 0..1);
            }
        }

        self.queue.submit(Some(encoder.finish()));
        output.present();
        Ok(())
    }
}

struct AnimationUi {
    runtime: UiRuntime,
    easing_label: WidgetId,
    progress_bar: WidgetId,
    progress_label: WidgetId,
    status_label: WidgetId,
    play_button: WidgetId,
    easing_button: WidgetId,
    preview_label: WidgetId,
}

impl AnimationUi {
    fn new(initial_easing: &str) -> Self {
        let mut panel = Panel::new();
        panel.set_padding(24.0);
        panel.set_spacing(16.0);

        let title_label = panel.push(Label::new("UI 动画演示"));
        let easing_label = panel.push(Label::new(""));
        let progress_bar = panel.push(ProgressBar::with_style(
            0.0,
            1.0,
            ProgressBarStyle {
                preferred_size: Vec2::new(420.0, 28.0),
                show_value: false,
                background: Color32::from_rgb(30, 32, 38),
                fill_color: Color32::from_rgb(90, 160, 250),
                border_color: Some(Color32::from_rgb(70, 72, 86)),
                border_width: 1.0,
                text_color: Color32::white(),
                font_size: 16.0,
            },
        ));
        let progress_label = panel.push(Label::new("进度：0%"));
        let play_button = panel.push(Button::new("播放动画"));
        let easing_button = panel.push(Button::new("切换缓动"));
        let status_label = panel.push(Label::new("点击“播放动画”启动缓动演示"));
        let preview_label = panel.push(Label::new("动画预览"));

        let runtime = UiRuntime::new(eui::UiScene::new(panel));
        let mut ui = Self {
            runtime,
            easing_label,
            progress_bar,
            progress_label,
            status_label,
            play_button,
            easing_button,
            preview_label,
        };

        ui.configure_initial_styles(title_label, preview_label);
        ui.set_easing(initial_easing);
        let _ = ui.set_progress(0.0);
        ui
    }

    fn configure_initial_styles(&mut self, title_label: WidgetId, preview_label: WidgetId) {
        let scene = self.runtime.scene_mut();
        let panel = scene.root_mut();

        if let Some(widget) = panel.child_mut(title_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let style = label.style_mut();
                style.font_size = 28.0;
                style.text_color = Color32::from_rgb(224, 228, 255);
                style.background = None;
            }
        }

        if let Some(widget) = panel.child_mut(self.easing_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let style = label.style_mut();
                style.font_size = 18.0;
                style.text_color = Color32::from_rgb(180, 188, 220);
            }
        }

        if let Some(widget) = panel.child_mut(self.progress_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let style = label.style_mut();
                style.font_size = 18.0;
                style.text_color = Color32::from_rgb(208, 214, 236);
            }
        }

        if let Some(widget) = panel.child_mut(self.status_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let style = label.style_mut();
                style.font_size = 17.0;
                style.text_color = Color32::from_rgb(215, 220, 245);
                style.background = Some(Color32::from_rgb(36, 38, 46));
                style.padding = Vec2::new(10.0, 8.0);
            }
        }

        if let Some(widget) = panel.child_mut(preview_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let style = label.style_mut();
                style.min_size = Some(Vec2::new(420.0, 90.0));
                style.background = Some(Color32::from_rgb(34, 36, 45));
                style.text_color = Color32::from_rgb(222, 226, 246);
                style.font_size = 18.0;
                style.padding = Vec2::new(12.0, 12.0);
            }
        }
    }

    fn font_atlas(&self) -> SharedFontAtlas {
        self.runtime.font_atlas()
    }

    fn apply_input(&mut self, input: &UiInputFrame) {
        input.apply(&mut self.runtime);
    }

    fn run_frame(&mut self, size: Vec2) -> UiFrame {
        self.runtime.update(size)
    }

    fn render(&mut self, size: Vec2) -> UiMesh {
        self.runtime.render(size)
    }

    fn process_events(&mut self, frame: &UiFrame) -> UiActions {
        let mut actions = UiActions::default();
        for (id, event) in &frame.button_events {
            if !matches!(event, ButtonEvent::Clicked) {
                continue;
            }
            if *id == self.play_button {
                actions.start_animation = true;
            } else if *id == self.easing_button {
                actions.cycle_easing = true;
            }
        }
        actions
    }

    fn set_easing(&mut self, label: &str) {
        if let Some(widget) = self
            .runtime
            .scene_mut()
            .root_mut()
            .child_mut(self.easing_label)
        {
            if let Some(label_widget) = widget.as_any_mut().downcast_mut::<Label>() {
                label_widget.set_text(format!("当前缓动：{label}"));
            }
        }
    }

    fn set_play_button_label(&mut self, text: &str) {
        if let Some(widget) = self
            .runtime
            .scene_mut()
            .root_mut()
            .child_mut(self.play_button)
        {
            if let Some(button) = widget.as_any_mut().downcast_mut::<Button>() {
                button.set_label(text);
            }
        }
    }

    fn set_status(&mut self, text: &str) {
        if let Some(widget) = self
            .runtime
            .scene_mut()
            .root_mut()
            .child_mut(self.status_label)
        {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                label.set_text(text);
            }
        }
    }

    fn set_status_background(&mut self, color: Option<Color32>) {
        if let Some(widget) = self
            .runtime
            .scene_mut()
            .root_mut()
            .child_mut(self.status_label)
        {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let style = label.style_mut();
                style.background = color.or(Some(Color32::from_rgb(36, 38, 46)));
            }
        }
    }

    fn set_progress(&mut self, value: f32) -> Color32 {
        let value = value.clamp(0.0, 1.0);
        let hue = (0.58 - value * 0.38).clamp(0.0, 1.0);
        let color = Color32::from(Hsva::new(hue, 0.75, 0.95, 1.0));

        let scene = self.runtime.scene_mut();
        let panel = scene.root_mut();

        if let Some(widget) = panel.child_mut(self.progress_bar) {
            if let Some(bar) = widget.as_any_mut().downcast_mut::<ProgressBar>() {
                bar.set_value(value);
                let style = bar.style_mut();
                style.fill_color = color;
            }
        }

        if let Some(widget) = panel.child_mut(self.progress_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                label.set_text(format!("进度：{:>3}%", (value * 100.0).round()));
            }
        }

        if let Some(widget) = panel.child_mut(self.preview_label) {
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                let rgba = color.to_rgba();
                let brightness =
                    (rgba[0] as f32 * 0.2126 + rgba[1] as f32 * 0.7152 + rgba[2] as f32 * 0.0722)
                        / 255.0;
                let text_color = if brightness > 0.6 {
                    Color32::from_rgb(24, 24, 28)
                } else {
                    Color32::from_rgb(240, 242, 248)
                };
                let style = label.style_mut();
                style.background = Some(color);
                style.text_color = text_color;
                label.set_text(format!("动画预览 · 位置偏移 {:.0}px", value * 320.0));
            }
        }

        color
    }
}

#[derive(Default)]
struct UiActions {
    start_animation: bool,
    cycle_easing: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuVertex {
    position: [f32; 2],
    color: [f32; 4],
    uv: [f32; 2],
    mode: f32,
    clip_min: [f32; 2],
    clip_max: [f32; 2],
    data: [f32; 4],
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
                wgpu::VertexAttribute {
                    offset: 36,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 44,
                    shader_location: 5,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 52,
                    shader_location: 6,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        }
    }

    fn from_geometry(vertex: Vertex) -> Self {
        let [r, g, b, a] = vertex.color.to_rgba();
        Self {
            position: [vertex.pos.x, vertex.pos.y],
            color: [
                r as f32 / 255.0,
                g as f32 / 255.0,
                b as f32 / 255.0,
                a as f32 / 255.0,
            ],
            uv: [vertex.uv.x, vertex.uv.y],
            mode: vertex.mode,
            clip_min: [vertex.clip_min.x, vertex.clip_min.y],
            clip_max: [vertex.clip_max.x, vertex.clip_max.y],
            data: vertex.data,
        }
    }

    fn textured(pos: Vec2, color: Color32, uv: Vec2, clip_min: Vec2, clip_max: Vec2) -> Self {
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
            clip_min: [clip_min.x, clip_min.y],
            clip_max: [clip_max.x, clip_max.y],
            data: [0.0; 4],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ScreenUniform {
    size: [f32; 2],
}

fn map_cursor_icon(icon: eui::CursorIcon) -> WinitCursorIcon {
    match icon {
        eui::CursorIcon::Default => WinitCursorIcon::Default,
        eui::CursorIcon::EwResize => WinitCursorIcon::EwResize,
        eui::CursorIcon::NsResize => WinitCursorIcon::NsResize,
        eui::CursorIcon::NeswResize => WinitCursorIcon::NeswResize,
        eui::CursorIcon::NwseResize => WinitCursorIcon::NwseResize,
    }
}
