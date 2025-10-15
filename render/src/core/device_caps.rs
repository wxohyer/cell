use wgpu::Device;

/// Cached device capabilities used across the renderer.
#[derive(Debug, Clone)]
pub struct DeviceCaps {
    pub max_texture_dimension_2d: u32,
    pub max_bind_groups: u32,
    pub max_uniform_buffer_binding_size: u64,
    pub features: wgpu::Features,
    pub limits: wgpu::Limits,
}

impl DeviceCaps {
    pub fn from_device(device: &Device) -> Self {
        let limits = device.limits();
        Self {
            max_texture_dimension_2d: limits.max_texture_dimension_2d,
            max_bind_groups: limits.max_bind_groups,
            max_uniform_buffer_binding_size: limits.max_uniform_buffer_binding_size as u64,
            features: device.features(),
            limits,
        }
    }
}
