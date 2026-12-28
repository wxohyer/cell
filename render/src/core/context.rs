use std::sync::Arc;

use wgpu::{Device, Instance, Queue, Surface, SurfaceConfiguration};

use super::{
    device_caps::DeviceCaps, device_resources::DeviceResources,
    pipeline_cache::PersistentPipelineCache,
};

/// Centralized access to wgpu objects used by the renderer.
#[derive(Debug)]
pub struct RenderContext<'a> {
    resources: Arc<DeviceResources>,
    surface: Option<Surface<'a>>,
    config: Option<SurfaceConfiguration>,
    caps: DeviceCaps,
    pipeline_cache: Option<Arc<PersistentPipelineCache>>,
}

impl<'a> RenderContext<'a> {
    pub fn new(
        instance: Arc<Instance>,
        device: Device,
        queue: Queue,
        surface: Option<Surface<'a>>,
        config: Option<SurfaceConfiguration>,
    ) -> Self {
        Self::from_device_resources(
            DeviceResources::new(instance, device, queue, Default::default()),
            surface,
            config,
        )
    }

    /// Additional contexts on the same logical device must share this explicit domain.
    pub fn from_device_resources(
        resources: Arc<DeviceResources>,
        surface: Option<Surface<'a>>,
        config: Option<SurfaceConfiguration>,
    ) -> Self {
        let caps = DeviceCaps::from_device(resources.device());
        Self {
            resources,
            surface,
            config,
            caps,
            pipeline_cache: None,
        }
    }

    /// 初始化桌面端磁盘持久化 `wgpu::PipelineCache`；
    /// 在 `wasm32`、WebGPU/GL 或不支持 `Features::PIPELINE_CACHE` 时静默保持为 `None`。
    pub fn init_pipeline_cache(&mut self, adapter_info: &wgpu::AdapterInfo) {
        self.pipeline_cache =
            PersistentPipelineCache::try_new(self.resources.device(), adapter_info, None)
                .map(Arc::new);
    }

    /// 返回当前设备可用的 `wgpu::PipelineCache` 引用（不支持时返回 `None`）。
    pub fn pipeline_cache(&self) -> Option<&wgpu::PipelineCache> {
        self.pipeline_cache.as_deref().map(PersistentPipelineCache::wgpu_cache)
    }

    /// 返回完整的持久化管线缓存管理器句柄（用于状态诊断）。
    pub fn persistent_pipeline_cache(&self) -> Option<&PersistentPipelineCache> {
        self.pipeline_cache.as_deref()
    }

    /// 若管线缓存数据有变化，将其原子写回磁盘；不支持或未变化时返回 `false`。
    pub fn persist_pipeline_cache(&self) -> bool {
        self.pipeline_cache
            .as_deref()
            .is_some_and(PersistentPipelineCache::persist)
    }

    pub fn device_resources(&self) -> &Arc<DeviceResources> {
        &self.resources
    }

    pub fn instance(&self) -> &Instance {
        self.resources.instance()
    }

    pub fn device(&self) -> &Device {
        self.resources.device()
    }

    /// Shared ownership identity for device-bound resources. Clone this Arc rather than
    /// wrapping a cloned wgpu handle: backend handle IDs need not be unique across instances.
    pub fn shared_device(&self) -> Arc<Device> {
        self.resources.shared_device()
    }

    pub fn queue(&self) -> &Queue {
        self.resources.queue()
    }

    pub fn caps(&self) -> &DeviceCaps {
        &self.caps
    }

    pub fn surface_config(&self) -> Option<&SurfaceConfiguration> {
        self.config.as_ref()
    }

    pub fn surface(&self) -> Option<&Surface<'a>> {
        self.surface.as_ref()
    }

    pub fn configure_surface(&mut self, new_config: SurfaceConfiguration) {
        if let Some(surface) = self.surface.as_ref() {
            surface.configure(self.resources.device(), &new_config);
        }
        self.config = Some(new_config);
    }
}
