use eui::CursorIcon;
use image::RgbaImage;
use input::{InputFrame, InputManager, UiInputFrame};
use math::{UiMesh, Vec2};
use render::core::bootstrap::{BootstrapError, RenderBootstrap, initialize, resize_surface};
use render::{UiDebugMode, UiMeshRenderer};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc;
use wgpu::{
    BufferDescriptor, BufferUsages, Color, CommandEncoderDescriptor, Extent3d, MapMode, PollType,
    SurfaceError, TexelCopyBufferInfo, TexelCopyBufferLayout, TexelCopyTextureInfo,
    TextureDescriptor, TextureDimension, TextureUsages, TextureViewDescriptor,
};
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

    /// 取出并返回当前帧产生的演示命令，默认无命令。
    fn drain_commands(&mut self) -> Vec<DemoCommand> {
        Vec::new()
    }
}

/// 运行时与示例 UI 之间的命令通道。
pub enum DemoCommand {
    /// 请求将指定 RetainerPanel 缓存保存为 PNG 图片。
    SaveRetainerCapture {
        mesh: UiMesh,
        size: (u32, u32),
        path: PathBuf,
        clear_color: Color,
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
        let commands = self.ui.drain_commands();

        let atlas = self.ui.font_atlas();
        self.ui_renderer
            .update_font_atlas(&self.bootstrap.context, &atlas);
        self.ui_renderer.upload_mesh(&self.bootstrap.context, &mesh);
        self.ui_renderer.set_debug_mode(self.ui.ui_debug_mode());
        self.capture_renderer
            .update_font_atlas(&self.bootstrap.context, &atlas);
        self.apply_cursor_icon(cursor_icon);
        self.process_commands(commands);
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
            if let Err(err) = self.execute_command(command) {
                eprintln!("command execution failed: {err:?}");
            }
        }
    }

    fn execute_command(&mut self, command: DemoCommand) -> anyhow::Result<()> {
        match command {
            DemoCommand::SaveRetainerCapture {
                mesh,
                size,
                path,
                clear_color,
            } => self.save_retainer_capture(mesh, size, path, clear_color),
        }
    }

    fn save_retainer_capture(
        &mut self,
        mesh: UiMesh,
        size: (u32, u32),
        path: PathBuf,
        clear_color: Color,
    ) -> anyhow::Result<()> {
        use anyhow::{Context, anyhow};

        let (width, height) = size;
        if width == 0 || height == 0 {
            return Err(anyhow!("retainer capture size is zero"));
        }

        std::fs::create_dir_all(
            path.parent()
                .context("capture path must have a parent directory")?,
        )
        .with_context(|| format!("failed to create capture directory for {}", path.display()))?;

        let ctx = &self.bootstrap.context;
        self.capture_renderer.update_viewport(ctx, width, height);
        self.capture_renderer.upload_mesh(ctx, &mesh);

        let texture = ctx.device().create_texture(&TextureDescriptor {
            label: Some("eui_test.retainer.capture.texture"),
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: self.bootstrap.config.format,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&TextureViewDescriptor::default());
        self.capture_renderer
            .render_to_view(ctx, &view, clear_color);

        let bytes_per_pixel = 4u32;
        let unpadded_bytes_per_row = width * bytes_per_pixel;
        let padded_bytes_per_row =
            align_to(unpadded_bytes_per_row, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let output_buffer_size = padded_bytes_per_row as u64 * height as u64;

        let output_buffer = ctx.device().create_buffer(&BufferDescriptor {
            label: Some("eui_test.retainer.capture.buffer"),
            size: output_buffer_size,
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let mut encoder = ctx
            .device()
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("eui_test.retainer.capture.encoder"),
            });

        encoder.copy_texture_to_buffer(
            TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            TexelCopyBufferInfo {
                buffer: &output_buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        ctx.queue().submit(Some(encoder.finish()));

        let buffer_slice = output_buffer.slice(..);
        let (sender, receiver) = mpsc::channel();
        buffer_slice.map_async(MapMode::Read, move |res| {
            sender.send(res).ok();
        });
        let _ = ctx.device().poll(PollType::Wait {
            submission_index: None,
            timeout: None,
        });

        let map_result = receiver
            .recv()
            .context("map_async callback dropped before completion")?;
        map_result.context("map_async returned error")?;

        let image = {
            let data = buffer_slice.get_mapped_range();
            let bytes_per_pixel_usize = bytes_per_pixel as usize;
            let row_stride = width as usize * bytes_per_pixel_usize;
            let mut pixels = vec![0u8; height as usize * row_stride];
            for row in 0..height as usize {
                let src_offset = row * padded_bytes_per_row as usize;
                let dst_offset = row * row_stride;
                let row_data = &data[src_offset..src_offset + row_stride];
                pixels[dst_offset..dst_offset + row_stride].copy_from_slice(row_data);
            }
            RgbaImage::from_vec(width, height, pixels)
                .context("failed to assemble capture image buffer")?
        };

        output_buffer.unmap();

        image
            .save(&path)
            .with_context(|| format!("failed to save capture to {}", path.display()))?;

        log::info!("Saved retainer capture to {}", path.display());

        Ok(())
    }
}

fn align_to(value: u32, alignment: u32) -> u32 {
    if alignment == 0 {
        return value;
    }
    ((value + alignment - 1) / alignment) * alignment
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
