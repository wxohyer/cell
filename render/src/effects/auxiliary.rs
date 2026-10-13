//! Fixed FX GPU ABI, shared by device. Pools own only the budget, never their DeviceResources.
//! wgpu does not report hidden pipeline/layout/sampler allocations; bytes=0 means unknown.
use super::{EffectRenderError, pipeline};
use crate::core::{
    resource_budget::{DeviceBudget, PhysicalKey, ResourceClass, ResourceInfo},
    shared_gpu_pool::{SharedGpuPool, SharedGpuResource},
};
use cell_3d::effects::BlendMode;
use sha2::{Digest, Sha256};
use std::sync::{Arc, OnceLock};

pub(super) struct Support {
    pub layout: wgpu::PipelineLayout,
    pub shader: wgpu::ShaderModule,
    pub sampler: wgpu::Sampler,
    pub camera_layout: wgpu::BindGroupLayout,
    pub texture_layout: wgpu::BindGroupLayout,
}
impl Support {
    pub fn new(device: &wgpu::Device) -> Self {
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("effects.camera.layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("effects.texture.layout"),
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
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("effects.linear.base-level"),
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("effects.billboard-and-proxy"),
            source: wgpu::ShaderSource::Wgsl(include_str!("effects.wgsl").into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("effects.pipeline.layout"),
            bind_group_layouts: &[Some(&camera_layout), Some(&texture_layout)],
            immediate_size: 0,
        });
        Self {
            layout,
            shader,
            sampler,
            camera_layout,
            texture_layout,
        }
    }
}
pub(super) struct Pipeline {
    pub pipeline: wgpu::RenderPipeline,
    // Keep layout/sampler ownership charged even while only this pool retains the pipeline.
    _support: Arc<SharedGpuResource<Support>>,
}
impl Pipeline {
    pub fn new(
        device: &wgpu::Device,
        support: Arc<SharedGpuResource<Support>>,
        blend: BlendMode,
    ) -> Result<Self, EffectRenderError> {
        Ok(Self {
            pipeline: pipeline(device, &support.layout, &support.shader, blend),
            _support: support,
        })
    }
}
pub(super) struct Auxiliary {
    pub support: SharedGpuPool<Support>,
    pub pipelines: SharedGpuPool<Pipeline>,
    pub volumes: SharedGpuPool<super::volume::Support>,
}
impl Auxiliary {
    pub fn new(budget: DeviceBudget) -> Self {
        Self {
            support: SharedGpuPool::new(budget.clone()),
            pipelines: SharedGpuPool::new(budget.clone()),
            volumes: SharedGpuPool::new(budget),
        }
    }
    pub fn clear_unused(&self) {
        self.volumes.clear_unused();
        self.pipelines.clear_unused();
        self.support.clear_unused();
    }
    pub fn reclaimable_entries(&self) -> usize {
        self.pipelines
            .reclaimable_entries()
            .saturating_add(self.support.reclaimable_entries())
            .saturating_add(self.volumes.reclaimable_entries())
    }
}
// Includes actual WGSL plus the complete fixed vertex/binding/target/sampler ABI. If these
// descriptors change, this ABI revision must change too. No camera/time/author ID enters it.
pub(super) fn key(variant: Option<BlendMode>) -> PhysicalKey {
    static KEYS: OnceLock<[PhysicalKey; 3]> = OnceLock::new();
    let index = match variant {
        None => 0,
        Some(BlendMode::Alpha) => 1,
        Some(BlendMode::Additive) => 2,
    };
    KEYS.get_or_init(|| std::array::from_fn(|index| signature(index as u8)))[index]
}
fn signature(variant: u8) -> PhysicalKey {
    let mut hash = Sha256::new();
    hash.update(include_bytes!("effects.wgsl"));
    hash.update(b"fx-v1:vertex20-instance128:rgba16f-depth32f:1x:rgb-only:linear-lod0:clamp");
    hash.update([variant]);
    super::physical_key(b"cell.fx.aux.abi.v1", hash.finalize().into())
}
pub(super) fn info() -> ResourceInfo {
    ResourceInfo {
        class: ResourceClass::PipelineAuxiliary,
        bytes: 0,
    }
}
pub(super) fn variant(blend: BlendMode) -> u8 {
    match blend {
        BlendMode::Alpha => 0,
        BlendMode::Additive => 1,
    }
}
pub(super) fn blend(variant: u8) -> BlendMode {
    match variant {
        0 => BlendMode::Alpha,
        1 => BlendMode::Additive,
        _ => unreachable!("private FX pipeline variant"),
    }
}
/// Cumulative device-wide creations. Object counts are not GPU byte estimates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EffectAuxiliaryStats {
    pub pipeline_creations: u64,
    pub layout_creations: u64,
    pub sampler_creations: u64,
    pub shader_creations: u64,
}
