use std::sync::Arc;

use wgpu::{Device, Instance, Queue, Surface, SurfaceConfiguration};

use super::{device_caps::DeviceCaps, device_resources::DeviceResources};

/// Centralized access to wgpu objects used by the renderer.
#[derive(Debug)]
pub struct RenderContext<'a> {
    resources: Arc<DeviceResources>,
    surface: Option<Surface<'a>>,
    config: Option<SurfaceConfiguration>,
    caps: DeviceCaps,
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
        }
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
