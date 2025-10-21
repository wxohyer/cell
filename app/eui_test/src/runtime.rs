use eui::CursorIcon;
use input::{InputFrame, InputManager, UiInputFrame};
use math::{UiMesh, Vec2};
use render::core::bootstrap::{BootstrapError, RenderBootstrap, initialize, resize_surface};
use render::{UiDebugMode, UiMeshRenderer};
use std::{path::PathBuf, sync::Arc};
use wgpu::{self, Color, SurfaceError};
use winit::{
    dpi::PhysicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoop},
    window::{CursorIcon as WinitCursorIcon, WindowAttributes},
};

/// 演示运行时可请求执行的外部任务。
pub enum DemoCommand {
    SaveRetainerCache {
        path: PathBuf,
        mesh: UiMesh,
        size: (u32, u32),
        font_atlas: eui::SharedFontAtlas,
    },
}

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

    /// 提取当前待执行的后台任务，默认为空。
    fn take_commands(&mut self) -> Vec<DemoCommand> {
        Vec::new()
    }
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

        let ui = U::init();
        let atlas = ui.font_atlas();
        ui_renderer.update_font_atlas(&bootstrap.context, &atlas);

        let size = PhysicalSize::new(bootstrap.config.width, bootstrap.config.height);
        let mut state = Self {
            window,
            bootstrap,
            ui_renderer,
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
        self.ui_renderer.upload_mesh(&self.bootstrap.context, &mesh);
        self.ui_renderer.set_debug_mode(self.ui.ui_debug_mode());
        self.apply_cursor_icon(cursor_icon);

        let commands = self.ui.take_commands();
        if !commands.is_empty() {
            self.process_commands(commands);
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
        }
    }

    fn reconfigure_surface(&mut self) {
        if let Some(config) = resize_surface(&mut self.bootstrap, self.size) {
            self.ui_renderer
                .update_viewport(&self.bootstrap.context, config.width, config.height);
        }
    }

    fn render(&mut self) -> Result<(), SurfaceError> {
        self.ui_renderer
            .render_to_surface(&self.bootstrap.context, self.clear_color)
    }

    fn process_commands(&mut self, commands: Vec<DemoCommand>) {
        for command in commands {
            match command {
                DemoCommand::SaveRetainerCache {
                    path,
                    mesh,
                    size,
                    font_atlas,
                } => {
                    match save_mesh_to_png(
                        &self.bootstrap.context,
                        &mesh,
                        &font_atlas,
                        size,
                        &path,
                        self.clear_color,
                    ) {
                        Ok(()) => {
                            log::info!("RetainerPanel 缓存保存至 {}", path.display());
                        }
                        Err(err) => {
                            log::error!(
                                "保存 RetainerPanel 缓存失败 ({}): {}",
                                path.display(),
                                err
                            );
                        }
                    }
                }
            }
        }
    }
}

fn save_mesh_to_png(
    ctx: &render::core::context::RenderContext<'_>,
    mesh: &UiMesh,
    atlas: &eui::SharedFontAtlas,
    size: (u32, u32),
    path: &std::path::Path,
    clear_color: Color,
) -> Result<(), String> {
    let format = ctx
        .surface_config()
        .map(|config| config.format)
        .ok_or_else(|| "渲染表面尚未配置".to_string())?;

    let mut renderer = UiMeshRenderer::new(ctx);
    renderer.update_viewport(ctx, size.0, size.1);
    renderer.update_font_atlas(ctx, atlas);
    renderer.upload_mesh(ctx, mesh);
    renderer.set_debug_mode(UiDebugMode::Normal);

    let texture = ctx.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("retainer.capture.texture"),
        size: wgpu::Extent3d {
            width: size.0.max(1),
            height: size.1.max(1),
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
    renderer.render_to_view(ctx, &view, clear_color);

    let bytes_per_pixel = 4u32;
    let unpadded_bytes_per_row = size.0 * bytes_per_pixel;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded_bytes_per_row = ((unpadded_bytes_per_row + align - 1) / align) * align;
    let buffer_size = padded_bytes_per_row as u64 * size.1 as u64;

    let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("retainer.capture.readback"),
        size: buffer_size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let mut encoder = ctx
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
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
                rows_per_image: Some(size.1),
            },
        },
        wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
    );
    ctx.queue().submit(Some(encoder.finish()));

    let slice = buffer.slice(..);
    let (sender, receiver) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        })
        .map_err(|err| format!("设备轮询失败: {err}"))?;
    match receiver.recv() {
        Ok(Ok(())) => {}
        Ok(Err(err)) => {
            return Err(format!("映射缓冲区失败: {err}"));
        }
        Err(err) => {
            return Err(format!("等待映射完成失败: {err}"));
        }
    }

    let data = slice.get_mapped_range();
    let row_stride = padded_bytes_per_row as usize;
    let valid_row_bytes = unpadded_bytes_per_row as usize;
    let mut pixels = Vec::with_capacity(valid_row_bytes * size.1 as usize);
    for row in data.chunks(row_stride).take(size.1 as usize) {
        pixels.extend_from_slice(&row[..valid_row_bytes]);
    }
    drop(data);
    buffer.unmap();

    let image = image::RgbaImage::from_raw(size.0, size.1, pixels)
        .ok_or_else(|| "无法创建图像缓冲区".to_string())?;
    image
        .save(path)
        .map_err(|err| format!("保存 PNG 失败: {err}"))?;

    Ok(())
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
