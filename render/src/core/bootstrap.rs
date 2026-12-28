use std::sync::Arc;

use wgpu::{
    DeviceDescriptor, Instance, InstanceDescriptor, PresentMode, RequestAdapterOptions,
    SurfaceConfiguration, TextureFormat, TextureUsages,
};
use winit::{dpi::PhysicalSize, window::Window};

use super::context::RenderContext;

/// Describes the initialized rendering context and surface configuration.
pub struct RenderBootstrap<'a> {
    pub context: RenderContext<'a>,
    pub config: SurfaceConfiguration,
    pub adapter_info: wgpu::AdapterInfo,
}

#[derive(Debug, thiserror::Error)]
pub enum BootstrapError {
    #[error("无法为当前窗口创建渲染表面: {0}")]
    CreateSurface(wgpu::CreateSurfaceError),
    #[error("GPU capability requirements are unavailable: {0}")]
    Requirements(String),
    #[error("未找到兼容的图形适配器")]
    RequestAdapter,
    #[error("创建图形设备失败: {0}")]
    RequestDevice(wgpu::RequestDeviceError),
    #[error("渲染表面不支持任何可用的格式")]
    SurfaceFormat,
    #[error("渲染表面不支持任何可用的呈现模式")]
    SurfacePresentMode,
    #[error("渲染表面不支持任何可用的透明度模式")]
    SurfaceAlphaMode,
}

/// Initialize the render context and configure the surface for the given window.
pub async fn initialize<'a>(window: Arc<Window>) -> Result<RenderBootstrap<'a>, BootstrapError> {
    initialize_with_requirements(window, Default::default()).await
}

/// Request the negotiated profile once; existing initialize callers retain the raster baseline.
pub async fn initialize_with_requirements<'a>(
    window: Arc<Window>,
    requirements: super::device_profile::GpuRequirements,
) -> Result<RenderBootstrap<'a>, BootstrapError> {
    initialize_with_optional_features(window, requirements, wgpu::Features::empty()).await
}

/// 可选功能只在当前适配器支持时启用。
pub async fn initialize_with_optional_features<'a>(
    window: Arc<Window>,
    requirements: super::device_profile::GpuRequirements,
    optional_features: wgpu::Features,
) -> Result<RenderBootstrap<'a>, BootstrapError> {
    #[cfg(not(target_arch = "wasm32"))]
    let instance_descriptor = InstanceDescriptor::new_without_display_handle();
    #[cfg(target_arch = "wasm32")]
    let instance_descriptor = InstanceDescriptor {
        // Some embedded Chromium views expose a non-presenting WebGPU shim.
        // Only attempt BrowserWebGpu when Navigator really owns a `gpu`
        // object; otherwise select WebGL2 directly.
        backends: browser_backends(),
        ..InstanceDescriptor::new_without_display_handle()
    };
    let instance = Arc::new(Instance::new(instance_descriptor));
    let size = window.inner_size();

    let surface = instance
        .create_surface(window)
        .map_err(BootstrapError::CreateSurface)?;

    let adapter_options = RequestAdapterOptions {
        apply_limit_buckets: false,
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: Some(&surface),
        force_fallback_adapter: false,
    };
    let adapter = match instance.request_adapter(&adapter_options).await {
        Ok(adapter) => adapter,
        Err(_) => instance
            .request_adapter(&RequestAdapterOptions {
                apply_limit_buckets: false,
                force_fallback_adapter: true,
                ..adapter_options
            })
            .await
            .map_err(|_| BootstrapError::RequestAdapter)?,
    };

    let adapter_info = adapter.get_info();
    let adapter_features = adapter.features();
    let mut required_features = optional_features & adapter_features;
    if adapter_features.contains(wgpu::Features::POLYGON_MODE_LINE) {
        required_features |= wgpu::Features::POLYGON_MODE_LINE;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if adapter_features.contains(wgpu::Features::PIPELINE_CACHE) {
        required_features |= wgpu::Features::PIPELINE_CACHE;
    }

    let profile = super::device_profile::for_adapter(&adapter, requirements)
        .map_err(BootstrapError::Requirements)?;
    if let Some(reason) = &profile.fallback_reason {
        log::info!("{reason}");
    }
    let required_limits = profile.limits;

    let device_descriptor = DeviceDescriptor {
        label: Some("render.bootstrap.device"),
        required_features,
        required_limits,
        ..DeviceDescriptor::default()
    };

    let (device, queue) = adapter
        .request_device(&device_descriptor)
        .await
        .map_err(BootstrapError::RequestDevice)?;

    let surface_caps = surface.get_capabilities(&adapter);
    let format = surface_caps
        .formats
        .iter()
        .copied()
        .find(TextureFormat::is_srgb)
        .or_else(|| surface_caps.formats.first().copied())
        .ok_or(BootstrapError::SurfaceFormat)?;

    let present_mode = surface_caps
        .present_modes
        .iter()
        .copied()
        .find(|mode| *mode == PresentMode::Fifo)
        .or_else(|| surface_caps.present_modes.first().copied())
        .ok_or(BootstrapError::SurfacePresentMode)?;

    let alpha_mode = surface_caps
        .alpha_modes
        .first()
        .copied()
        .ok_or(BootstrapError::SurfaceAlphaMode)?;

    let config = SurfaceConfiguration {
        color_space: wgpu::SurfaceColorSpace::Auto,
        usage: TextureUsages::RENDER_ATTACHMENT,
        format,
        width: size.width.max(1),
        height: size.height.max(1),
        present_mode,
        alpha_mode,
        view_formats: vec![],
        desired_maximum_frame_latency: 2,
    };

    surface.configure(&device, &config);

    let mut context = RenderContext::new(instance, device, queue, Some(surface), Some(config.clone()));
    context.init_pipeline_cache(&adapter_info);

    Ok(RenderBootstrap {
        context,
        config,
        adapter_info,
    })
}

#[cfg(target_arch = "wasm32")]
fn browser_backends() -> wgpu::Backends {
    let Some(window) = web_sys::window() else {
        return wgpu::Backends::GL;
    };
    let query = window.location().search().unwrap_or_default();
    if query.contains("backend=webgl") {
        return wgpu::Backends::GL;
    }
    if query.contains("backend=webgpu") {
        return wgpu::Backends::BROWSER_WEBGPU;
    }
    let navigator = window.navigator();
    if js_sys::Reflect::get(navigator.as_ref(), &"gpu".into())
        .is_ok_and(|gpu| !gpu.is_null() && !gpu.is_undefined())
    {
        wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL
    } else {
        wgpu::Backends::GL
    }
}

/// Helper to update the surface configuration for a resized window.
pub fn resize_surface(
    bootstrap: &mut RenderBootstrap<'_>,
    new_size: PhysicalSize<u32>,
) -> Option<SurfaceConfiguration> {
    if new_size.width == 0 || new_size.height == 0 {
        return None;
    }

    let mut config = bootstrap.config.clone();
    config.width = new_size.width.max(1);
    config.height = new_size.height.max(1);
    bootstrap.context.configure_surface(config.clone());
    bootstrap.config = config.clone();
    Some(config)
}
