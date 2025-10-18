use std::sync::Arc;

use eui::SharedFontAtlas;
use math::UiMesh;
use wgpu::{
    CreateSurfaceError, RequestAdapterError, RequestDeviceError, SurfaceConfiguration,
    SurfaceError, SurfaceTargetUnsafe,
};
use winit::dpi::PhysicalSize;
use winit::raw_window_handle::HandleError;
use winit::window::Window;

use crate::core::context::RenderContext;

use super::renderer::UiRenderer;

/// Manages the wgpu surface and UI renderer lifecycle for simple UI-only demos.
pub struct UiRenderHost {
    context: RenderContext<'static>,
    config: SurfaceConfiguration,
    renderer: UiRenderer,
    size: PhysicalSize<u32>,
}

impl UiRenderHost {
    pub async fn new(
        window: Arc<Window>,
        font_atlas: SharedFontAtlas,
    ) -> Result<Self, UiRenderHostError> {
        let size = window.inner_size();
        let instance = Arc::new(wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            ..Default::default()
        }));

        let surface_target = unsafe {
            SurfaceTargetUnsafe::from_window(window.as_ref())
                .map_err(UiRenderHostError::CreateSurfaceTarget)?
        };
        let surface = unsafe { instance.create_surface_unsafe(surface_target) }
            .map_err(UiRenderHostError::CreateSurface)?;

        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            })
            .await
            .map_err(UiRenderHostError::RequestAdapter)?;

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("render.ui.device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
            })
            .await
            .map_err(UiRenderHostError::RequestDevice)?;

        let surface_caps = surface.get_capabilities(&adapter);
        let format = surface_caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or_else(|| surface_caps.formats[0]);
        let present_mode = surface_caps
            .present_modes
            .iter()
            .copied()
            .find(|mode| *mode == wgpu::PresentMode::Fifo)
            .unwrap_or_else(|| surface_caps.present_modes[0]);
        let alpha_mode = surface_caps.alpha_modes.first().copied().ok_or(
            UiRenderHostError::SurfaceCapabilities("缺少可用的透明度模式"),
        )?;

        let config = SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode,
            alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };

        let device: Arc<wgpu::Device> = Arc::new(device);
        let queue: Arc<wgpu::Queue> = Arc::new(queue);

        let mut context = RenderContext::new(
            instance,
            device.clone(),
            queue.clone(),
            Some(surface),
            Some(config.clone()),
        );
        context.configure_surface(config.clone());

        let renderer = UiRenderer::new(device.as_ref(), config.format, font_atlas);
        renderer.update_screen_uniform(queue.as_ref(), config.width as f32, config.height as f32);

        let initial_size = PhysicalSize::new(config.width, config.height);

        Ok(Self {
            context,
            config,
            renderer,
            size: initial_size,
        })
    }

    pub fn resize(&mut self, new_size: PhysicalSize<u32>) {
        if new_size.width == 0 || new_size.height == 0 {
            return;
        }
        self.config.width = new_size.width;
        self.config.height = new_size.height;
        self.context.configure_surface(self.config.clone());
        self.renderer.update_screen_uniform(
            self.context.queue(),
            new_size.width as f32,
            new_size.height as f32,
        );
        self.size = new_size;
    }

    pub fn size(&self) -> PhysicalSize<u32> {
        self.size
    }

    pub fn upload(&mut self, mesh: &UiMesh) {
        self.renderer
            .ensure_font_texture(self.context.device(), self.context.queue());
        self.renderer.upload_mesh(self.context.device(), mesh);
    }

    pub fn render(&mut self, clear_color: wgpu::Color) -> Result<(), SurfaceError> {
        let surface = self
            .context
            .surface()
            .expect("render surface should exist for UI host");
        let output = surface.get_current_texture()?;
        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder =
            self.context
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("render.ui.encoder"),
                });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("render.ui.pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            self.renderer.render(&mut pass);
        }

        self.context.queue().submit(Some(encoder.finish()));
        output.present();
        Ok(())
    }
}

#[derive(Debug)]
pub enum UiRenderHostError {
    CreateSurfaceTarget(HandleError),
    CreateSurface(CreateSurfaceError),
    RequestAdapter(RequestAdapterError),
    RequestDevice(RequestDeviceError),
    SurfaceCapabilities(&'static str),
}

impl std::fmt::Display for UiRenderHostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UiRenderHostError::CreateSurfaceTarget(err) => {
                write!(f, "无法获取窗口句柄: {err}")
            }
            UiRenderHostError::CreateSurface(err) => {
                write!(f, "无法创建渲染表面: {err}")
            }
            UiRenderHostError::RequestAdapter(err) => {
                write!(f, "未找到兼容的图形适配器: {err}")
            }
            UiRenderHostError::RequestDevice(err) => write!(f, "创建图形设备失败: {err}"),
            UiRenderHostError::SurfaceCapabilities(reason) => {
                write!(f, "图形表面能力不足: {reason}")
            }
        }
    }
}

impl std::error::Error for UiRenderHostError {}
