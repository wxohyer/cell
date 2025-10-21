use eui::CursorIcon;
use image::RgbaImage;
use input::{InputFrame, InputManager, UiInputFrame};
use math::{UiMesh, Vec2};
use render::core::bootstrap::{BootstrapError, RenderBootstrap, initialize, resize_surface};
use render::{UiDebugMode, UiMeshRenderer};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use wgpu::{
    BufferAsyncError, BufferDescriptor, BufferUsages, Color, CommandEncoderDescriptor, Extent3d,
    MapMode, Origin3d, PollType, SurfaceError, TexelCopyBufferInfo, TexelCopyBufferLayout,
    TexelCopyTextureInfo, Texture, TextureAspect, TextureDescriptor, TextureDimension,
    TextureFormat, TextureUsages, TextureViewDescriptor,
};
use winit::{
    dpi::PhysicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoop},
    window::{CursorIcon as WinitCursorIcon, WindowAttributes},
};

/// 描述一次离屏捕获的请求。
#[derive(Clone, Debug)]
pub struct CaptureRequest {
    pub mesh: UiMesh,
    pub width: u32,
    pub height: u32,
    pub path: PathBuf,
    pub clear_color: Color,
    pub debug_mode: UiDebugMode,
}

impl CaptureRequest {
    pub fn new(
        mesh: UiMesh,
        width: u32,
        height: u32,
        path: PathBuf,
        clear_color: Color,
        debug_mode: UiDebugMode,
    ) -> Self {
        Self {
            mesh,
            width,
            height,
            path,
            clear_color,
            debug_mode,
        }
    }
}

/// 捕获完成后的结果反馈。
#[derive(Clone, Debug)]
pub enum CaptureResult {
    Success { path: PathBuf },
    Error { path: PathBuf, message: String },
}

#[derive(Debug)]
enum CaptureError {
    InvalidSize { width: u32, height: u32 },
    UnsupportedFormat(TextureFormat),
    Map(wgpu::BufferAsyncError),
    Io(std::io::Error),
    Image(image::ImageError),
    ImageBufferCreation { width: u32, height: u32 },
}

impl std::fmt::Display for CaptureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CaptureError::InvalidSize { width, height } => {
                write!(f, "invalid capture size: {}x{}", width, height)
            }
            CaptureError::UnsupportedFormat(format) => {
                write!(f, "unsupported texture format: {format:?}")
            }
            CaptureError::Map(err) => write!(f, "failed to map capture buffer: {err}"),
            CaptureError::Io(err) => write!(f, "io error: {err}"),
            CaptureError::Image(err) => write!(f, "image error: {err}"),
            CaptureError::ImageBufferCreation { width, height } => {
                write!(f, "unable to create image buffer {width}x{height}")
            }
        }
    }
}

impl std::error::Error for CaptureError {}

impl From<std::io::Error> for CaptureError {
    fn from(err: std::io::Error) -> Self {
        CaptureError::Io(err)
    }
}

impl From<image::ImageError> for CaptureError {
    fn from(err: image::ImageError) -> Self {
        CaptureError::Image(err)
    }
}

impl From<BufferAsyncError> for CaptureError {
    fn from(err: BufferAsyncError) -> Self {
        CaptureError::Map(err)
    }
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

    /// 返回需要离屏捕获的网格请求，默认无请求。
    fn take_capture_requests(&mut self) -> Vec<CaptureRequest> {
        Vec::new()
    }

    /// 捕获完成后的回调，默认忽略。
    fn handle_capture_results(&mut self, _results: &[CaptureResult]) {}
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
        self.process_capture_requests();
        self.apply_cursor_icon(cursor_icon);
    }

    fn process_capture_requests(&mut self) {
        let requests = self.ui.take_capture_requests();
        if requests.is_empty() {
            return;
        }

        let mut results = Vec::with_capacity(requests.len());
        for request in requests {
            let path = request.path.clone();
            match self.save_capture(&request) {
                Ok(()) => results.push(CaptureResult::Success { path }),
                Err(err) => results.push(CaptureResult::Error {
                    path,
                    message: err.to_string(),
                }),
            }
        }

        if !results.is_empty() {
            self.ui.handle_capture_results(&results);
        }
    }

    fn save_capture(&mut self, request: &CaptureRequest) -> Result<(), CaptureError> {
        if request.width == 0 || request.height == 0 {
            return Err(CaptureError::InvalidSize {
                width: request.width,
                height: request.height,
            });
        }

        self.capture_renderer.update_viewport(
            &self.bootstrap.context,
            request.width,
            request.height,
        );
        self.capture_renderer
            .upload_mesh(&self.bootstrap.context, &request.mesh);
        self.capture_renderer.set_debug_mode(request.debug_mode);

        let device = self.bootstrap.context.device();
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("eui_test.capture.texture"),
            size: Extent3d {
                width: request.width,
                height: request.height,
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
            .render_to_view(&self.bootstrap.context, &view, request.clear_color);

        self.read_texture_to_png(&texture, request.width, request.height, &request.path)
    }

    fn read_texture_to_png(
        &self,
        texture: &Texture,
        width: u32,
        height: u32,
        path: &PathBuf,
    ) -> Result<(), CaptureError> {
        if width == 0 || height == 0 {
            return Err(CaptureError::InvalidSize { width, height });
        }

        let device = self.bootstrap.context.device();
        let queue = self.bootstrap.context.queue();
        let bytes_per_pixel = 4u32;
        let unpadded_bytes_per_row = width * bytes_per_pixel;
        let padded_bytes_per_row =
            align_to(unpadded_bytes_per_row, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer_size = (padded_bytes_per_row as u64) * (height as u64);

        let output_buffer = device.create_buffer(&BufferDescriptor {
            label: Some("eui_test.capture.buffer"),
            size: buffer_size,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
            label: Some("eui_test.capture.encoder"),
        });

        let source: TexelCopyTextureInfo<'_> = TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: Origin3d::ZERO,
            aspect: TextureAspect::All,
        };
        let destination: TexelCopyBufferInfo<'_> = TexelCopyBufferInfo {
            buffer: &output_buffer,
            layout: TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_bytes_per_row),
                rows_per_image: Some(height),
            },
        };

        encoder.copy_texture_to_buffer(
            source,
            destination,
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        queue.submit(Some(encoder.finish()));

        let buffer_slice = output_buffer.slice(..);
        let (sender, receiver) = mpsc::channel();
        buffer_slice.map_async(MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        let _ = device.poll(PollType::wait_indefinitely());
        receiver
            .recv()
            .expect("capture buffer mapping callback dropped")?;
        let data = buffer_slice.get_mapped_range();
        let mut pixels = Vec::with_capacity((width * height * bytes_per_pixel) as usize);
        let row_stride = padded_bytes_per_row as usize;
        let valid_row = unpadded_bytes_per_row as usize;
        for row in data.chunks(row_stride).take(height as usize) {
            pixels.extend_from_slice(&row[..valid_row]);
        }
        drop(data);
        output_buffer.unmap();

        match self.bootstrap.config.format {
            TextureFormat::Bgra8Unorm | TextureFormat::Bgra8UnormSrgb => {
                for pixel in pixels.chunks_exact_mut(4) {
                    pixel.swap(0, 2);
                }
            }
            TextureFormat::Rgba8Unorm | TextureFormat::Rgba8UnormSrgb => {}
            other => return Err(CaptureError::UnsupportedFormat(other)),
        }

        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }

        let image = RgbaImage::from_vec(width, height, pixels)
            .ok_or(CaptureError::ImageBufferCreation { width, height })?;
        image.save_with_format(path, image::ImageFormat::Png)?;
        Ok(())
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
}

fn align_to(value: u32, alignment: u32) -> u32 {
    if alignment == 0 {
        return value;
    }
    let remainder = value % alignment;
    if remainder == 0 {
        value
    } else {
        value + (alignment - remainder)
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
