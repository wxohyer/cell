use std::sync::Arc;

use wgpu::{Device, Instance, Queue, Surface, SurfaceConfiguration};

use super::device_caps::DeviceCaps;

/// Centralized access to wgpu objects used by the renderer.
#[derive(Debug)]
pub struct RenderContext<'a> {
    instance: Arc<Instance>,
    device: Arc<Device>,
    queue: Arc<Queue>,
    surface: Option<Surface<'a>>,
    config: Option<SurfaceConfiguration>,
    caps: DeviceCaps,
}

impl<'a> RenderContext<'a> {
    pub fn new(
        instance: Arc<Instance>,
        device: Arc<Device>,
        queue: Arc<Queue>,
        surface: Option<Surface<'a>>,
        config: Option<SurfaceConfiguration>,
    ) -> Self {
        let caps = DeviceCaps::from_device(&device);
        Self {
            instance,
            device,
            queue,
            surface,
            config,
            caps,
        }
    }

    pub fn instance(&self) -> &Instance {
        &self.instance
    }

    pub fn device(&self) -> &Device {
        &self.device
    }

    /// Shared ownership identity for device-bound resources. Clone this Arc rather than
    /// wrapping a cloned wgpu handle: backend handle IDs need not be unique across instances.
    pub fn shared_device(&self) -> Arc<Device> {
        Arc::clone(&self.device)
    }

    pub fn queue(&self) -> &Queue {
        &self.queue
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
            surface.configure(&self.device, &new_config);
        }
        self.config = Some(new_config);
    }
}
