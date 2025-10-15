use std::sync::Arc;

use wgpu::{BindGroupLayout, BindGroupLayoutDescriptor, Device};

/// Collection of commonly used bind group layouts.
///
/// This keeps layout creation centralized so individual passes can access
/// strongly-typed handles instead of duplicating descriptor definitions.
#[derive(Debug, Clone)]
pub struct CommonBindLayouts {
    pub camera: Arc<BindGroupLayout>,
    pub globals: Arc<BindGroupLayout>,
    pub material: Arc<BindGroupLayout>,
    pub texture: Arc<BindGroupLayout>,
}

impl CommonBindLayouts {
    pub fn new(device: &Device) -> Self {
        let camera = Arc::new(device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("render.bind_layout.camera"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        }));

        let globals = Arc::new(device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("render.bind_layout.globals"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE | wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: None,
                },
                count: None,
            }],
        }));

        let material = Arc::new(device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("render.bind_layout.material"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        }));

        let texture = Arc::new(device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("render.bind_layout.texture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        }));

        Self {
            camera,
            globals,
            material,
            texture,
        }
    }
}
