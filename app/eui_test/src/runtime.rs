use eui::CursorIcon;
use image::{ImageBuffer, Rgba};
use input::{InputFrame, InputManager, UiInputFrame};
use log::{error, info};
use math::{Rect, UiMesh, Vec2};
use render::core::bootstrap::{BootstrapError, RenderBootstrap, initialize, resize_surface};
use render::{UiDebugMode, UiMeshRenderer};
use std::{
    fs,
    path::PathBuf,
    sync::{Arc, mpsc},
};
use wgpu::{Color, SurfaceError};
use winit::{
    dpi::PhysicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoop},
    window::{CursorIcon as WinitCursorIcon, WindowAttributes},
};

/// 驱动演示 UI 的通用接口。
pub trait DemoUi {
    /// 创建一个新的 UI 实例。
    fn init() -> Self
    where
        Self: Sized;

    /// 访问 UI 使用的共享字体图集。
    fn font_atlas(&self) -> eui::SharedFontAtlas;

    /// 将输入帧应用到 UI。
    fn apply_input(&mut self, input: &UiInputFrame);

    /// 更新 UI 状态并返回当帧的响应数据。
    fn update(&mut self, size: Vec2) -> eui::UiFrame;

    /// 根据响应数据生成绘制网格。
    fn process_frame(&mut self, frame: eui::UiFrame, size: Vec2) -> UiMesh;

    /// 当前 UI 选择的调试渲染模式。
    fn ui_debug_mode(&self) -> UiDebugMode {
        UiDebugMode::Normal
    }

    /// Retrieve any pending runtime actions that should be executed by the renderer.
    fn take_actions(&mut self) -> Vec<DemoAction> {
        Vec::new()
    }
}

/// Runtime actions requested by demo UIs.
pub enum DemoAction {
    /// Save a cached retainer mesh to disk for inspection.
    SaveRetainerCapture {
        mesh: UiMesh,
        bounds: Rect,
        path: PathBuf,
    },
}

/// 运行一个基于 [`DemoUi`] 的窗口化示例。
pub fn run_app<U: DemoUi + 'static>(title: &str, window_size: (u32, u32)) {
    env_logger::init();

    let event_loop = EventLoop::new().expect("failed to create event loop");
    let window_attributes = WindowAttributes::default()
        .with_title(title)
        .with_inner_size(PhysicalSize::new(window_size.0, window_size.1));
    #[allow(deprecated)]
    let window = event_loop
        .create_window(window_attributes)
        .expect("failed to build window");
    let window = Arc::new(window);

    let mut state = pollster::block_on(State::<U>::new(window.clone()))
        .expect("failed to initialize eui_test renderer");

    #[allow(deprecated)]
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
                                        SurfaceError::Lost => state.reconfigure_surface(),
                                        SurfaceError::OutOfMemory => target.exit(),
                                        other => eprintln!("render error: {other:?}"),
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Event::AboutToWait => {
                    state.advance_input();
                    window.request_redraw();
                }
                _ => {}
            }
        })
        .expect("event loop exited with error");
}

struct State<'a, U: DemoUi> {
    window: Arc<winit::window::Window>,
    bootstrap: RenderBootstrap<'a>,
    ui_renderer: UiMeshRenderer,
    capture_renderer: UiMeshRenderer,
    ui: U,
    size: PhysicalSize<u32>,
    current_cursor_icon: Option<CursorIcon>,
    input: InputManager,
    last_input: InputFrame,
    clear_color: Color,
}

impl<'a, U: DemoUi> State<'a, U> {
    async fn new(window: Arc<winit::window::Window>) -> Result<Self, BootstrapError> {
        let bootstrap = initialize(window.clone()).await?;
        let mut ui_renderer = UiMeshRenderer::new(&bootstrap.context);
        ui_renderer.update_viewport(
            &bootstrap.context,
            bootstrap.config.width,
            bootstrap.config.height,
        );
        let mut capture_renderer = UiMeshRenderer::new(&bootstrap.context);
        capture_renderer.update_viewport(
            &bootstrap.context,
            bootstrap.config.width,
            bootstrap.config.height,
        );

        let ui = U::init();
        let atlas = ui.font_atlas();
        ui_renderer.update_font_atlas(&bootstrap.context, &atlas);
        capture_renderer.update_font_atlas(&bootstrap.context, &atlas);

        let size = PhysicalSize::new(bootstrap.config.width, bootstrap.config.height);
        let mut state = Self {
            window,
            bootstrap,
            ui_renderer,
            capture_renderer,
            ui,
            size,
            current_cursor_icon: None,
            input: InputManager::new(),
            last_input: InputFrame::default(),
            clear_color: Color {
                r: 0.05,
                g: 0.05,
                b: 0.06,
                a: 1.0,
            },
        };

        // Prime the renderer with the initial UI mesh.
        state.update_ui();
        Ok(state)
    }

    fn input(&mut self, event: &WindowEvent) -> bool {
        self.input.handle_window_event(event);
        false
    }

    fn advance_input(&mut self) {
        let frame = self.input.next_frame();
        self.last_input = frame;
        self.update_ui();
    }

    fn update_ui(&mut self) {
        self.ui.apply_input(self.last_input.ui());
        let screen = Vec2::new(self.size.width as f32, self.size.height as f32);
        let frame = self.ui.update(screen);
        let cursor_icon = frame.cursor_icon;
        let mesh = self.ui.process_frame(frame, screen);

        let atlas = self.ui.font_atlas();
        self.ui_renderer
            .update_font_atlas(&self.bootstrap.context, &atlas);
        self.capture_renderer
            .update_font_atlas(&self.bootstrap.context, &atlas);
        self.ui_renderer.upload_mesh(&self.bootstrap.context, &mesh);
        self.ui_renderer.set_debug_mode(self.ui.ui_debug_mode());
        self.capture_renderer.set_debug_mode(UiDebugMode::Normal);
        self.apply_cursor_icon(cursor_icon);

        for action in self.ui.take_actions() {
            if let Err(err) = self.handle_action(action) {
                error!("处理运行时操作失败: {err}");
            }
        }
    }

    fn apply_cursor_icon(&mut self, icon: Option<CursorIcon>) {
        if self.current_cursor_icon == icon {
            return;
        }

        self.current_cursor_icon = icon;
        let mapped = icon
            .map(map_cursor_icon)
            .unwrap_or(WinitCursorIcon::Default);
        self.window.set_cursor(mapped);
    }

    fn resize(&mut self, new_size: PhysicalSize<u32>) {
        if let Some(config) = resize_surface(&mut self.bootstrap, new_size) {
            self.size = new_size;
            self.ui_renderer
                .update_viewport(&self.bootstrap.context, config.width, config.height);
            self.capture_renderer.update_viewport(
                &self.bootstrap.context,
                config.width,
                config.height,
            );
        }
    }

    fn reconfigure_surface(&mut self) {
        if let Some(config) = resize_surface(&mut self.bootstrap, self.size) {
            self.ui_renderer
                .update_viewport(&self.bootstrap.context, config.width, config.height);
            self.capture_renderer.update_viewport(
                &self.bootstrap.context,
                config.width,
                config.height,
            );
        }
    }

    fn render(&mut self) -> Result<(), SurfaceError> {
        self.ui_renderer
            .render_to_surface(&self.bootstrap.context, self.clear_color)
    }

    fn handle_action(&mut self, action: DemoAction) -> Result<(), String> {
        match action {
            DemoAction::SaveRetainerCapture { mesh, bounds, path } => {
                self.save_retainer_capture(mesh, bounds, &path)?;
                info!("RetainerPanel 缓存已保存到: {}", path.display());
            }
        }
        Ok(())
    }

    fn save_retainer_capture(
        &mut self,
        mut mesh: UiMesh,
        bounds: Rect,
        path: &PathBuf,
    ) -> Result<(), String> {
        let size = bounds.size();
        let width = size.x.ceil().max(1.0) as u32;
        let height = size.y.ceil().max(1.0) as u32;
        let offset = bounds.min;

        for vertex in &mut mesh.vertices {
            vertex.pos -= offset;
            vertex.clip_min -= offset;
            vertex.clip_max -= offset;
        }
        for glyph in &mut mesh.glyphs {
            glyph.min -= offset;
            glyph.max -= offset;
            glyph.clip_min -= offset;
            glyph.clip_max -= offset;
        }

        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|err| err.to_string())?;
            }
        }

        self.capture_renderer
            .update_viewport(&self.bootstrap.context, width, height);
        self.capture_renderer
            .upload_mesh(&self.bootstrap.context, &mesh);

        let format = self.bootstrap.config.format;
        let device = self.bootstrap.context.device();
        let queue = self.bootstrap.context.queue();

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("retainer.capture.texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.capture_renderer
            .render_to_view(&self.bootstrap.context, &view, Color::TRANSPARENT);

        let bytes_per_pixel = 4u32;
        let unpadded_bytes_per_row = width * bytes_per_pixel;
        let padded_bytes_per_row = ((unpadded_bytes_per_row + 255) / 256) * 256;
        let buffer_size = padded_bytes_per_row as u64 * height as u64;

        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("retainer.capture.buffer"),
            size: buffer_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("retainer.capture.encoder"),
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(encoder.finish()));

        let buffer_slice = buffer.slice(..);
        let (sender, receiver) = mpsc::channel();
        buffer_slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|err| err.to_string())?;
        receiver
            .recv()
            .map_err(|err| err.to_string())?
            .map_err(|err| err.to_string())?;
        let data = buffer_slice.get_mapped_range();

        let mut pixels = vec![0u8; (unpadded_bytes_per_row * height) as usize];
        for y in 0..height as usize {
            let src_offset = y * padded_bytes_per_row as usize;
            let dst_offset = y * unpadded_bytes_per_row as usize;
            pixels[dst_offset..dst_offset + unpadded_bytes_per_row as usize]
                .copy_from_slice(&data[src_offset..src_offset + unpadded_bytes_per_row as usize]);
        }
        drop(data);
        buffer.unmap();

        if matches!(
            format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        ) {
            for chunk in pixels.chunks_exact_mut(4) {
                chunk.swap(0, 2);
            }
        }

        let image = ImageBuffer::<Rgba<u8>, _>::from_raw(width, height, pixels)
            .ok_or_else(|| "无法创建截图图像".to_string())?;
        image
            .save(path)
            .map_err(|err| format!("保存 PNG 失败: {err}"))?;

        Ok(())
    }
}

fn map_cursor_icon(icon: CursorIcon) -> WinitCursorIcon {
    match icon {
        CursorIcon::Default => WinitCursorIcon::Default,
        CursorIcon::EwResize => WinitCursorIcon::EwResize,
        CursorIcon::NsResize => WinitCursorIcon::NsResize,
        CursorIcon::NeswResize => WinitCursorIcon::NeswResize,
        CursorIcon::NwseResize => WinitCursorIcon::NwseResize,
    }
}
