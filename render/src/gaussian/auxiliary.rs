//! Exact Gaussian pipeline ABI and device-local auxiliary object pools.
//! Each backend API object has its own ledger entry. Driver byte sizes remain unknown.
use super::GaussianRenderError;
use crate::core::{resource_budget::*, shared_gpu_pool::*};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::Arc};

pub(super) struct Shader(pub wgpu::ShaderModule);
pub(super) struct BindLayout(pub wgpu::BindGroupLayout);
pub(super) struct PipelineLayout(pub wgpu::PipelineLayout);
pub(super) struct Pipeline(pub wgpu::RenderPipeline);
pub(super) struct GaussianAuxiliary {
    pub shaders: SharedGpuPool<Shader>,
    pub bindings: SharedGpuPool<BindLayout>,
    pub layouts: SharedGpuPool<PipelineLayout>,
    pub pipelines: SharedGpuPool<Pipeline>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GaussianAuxiliaryStats {
    pub shader_creations: u64,
    pub bind_layout_creations: u64,
    pub pipeline_layout_creations: u64,
    pub pipeline_creations: u64,
    pub resident_objects: usize,
}
#[derive(Clone, Copy)]
pub(super) struct Signature {
    pub storage: bool,
    pub color: wgpu::TextureFormat,
    pub depth: Option<wgpu::TextureFormat>,
}
impl Signature {
    pub fn key(self, kind: u8) -> PhysicalKey {
        let mut digest = Sha256::new();
        // Version covers entrypoints, explicit bindings, uniform96, instance16/64, triangle list,
        // premultiplied alpha, read-only LessEqual depth, one color target and 1x sampling.
        digest.update(b"cell.gaussian.aux.abi.v1");
        digest.update([kind, u8::from(self.storage)]);
        if kind == 3 {
            digest.update(format!("{:?}/{:?}", self.color, self.depth).as_bytes());
        }
        if kind == 0 || kind == 3 {
            digest.update(if self.storage {
                include_bytes!("../gaussian_storage.wgsl").as_slice()
            } else {
                include_bytes!("../gaussian.wgsl").as_slice()
            });
        }
        let mut representation = [0; 32];
        representation[..20].copy_from_slice(b"cell.gaussian.aux.v1");
        PhysicalKey {
            digest: digest.finalize().into(),
            representation,
        }
    }
    pub fn requests(self) -> BTreeMap<PhysicalKey, ResourceInfo> {
        (0..4)
            .map(|kind| {
                (
                    self.key(kind),
                    ResourceInfo {
                        class: ResourceClass::PipelineAuxiliary,
                        bytes: 0,
                    },
                )
            })
            .collect()
    }
}
pub(super) struct Candidates {
    _shader: Option<Arc<SharedGpuResource<Shader>>>,
    _binding: Option<Arc<SharedGpuResource<BindLayout>>>,
    _layout: Option<Arc<SharedGpuResource<PipelineLayout>>>,
    _pipeline: Option<Arc<SharedGpuResource<Pipeline>>>,
}
pub(super) struct PreparedAuxiliary {
    pub binding: Arc<SharedGpuResource<BindLayout>>,
    _shader: Arc<SharedGpuResource<Shader>>,
    _layout: Arc<SharedGpuResource<PipelineLayout>>,
    pub pipeline: Arc<SharedGpuResource<Pipeline>>,
    // Release object ownership before its consumer accounting.
    leases: Vec<ResourceLease>,
}
impl PreparedAuxiliary {
    pub fn pin_frame(&self, pins: &mut FramePins) -> Result<(), GaussianRenderError> {
        for lease in &self.leases {
            pins.retain_resource(lease)?;
        }
        Ok(())
    }
}
impl GaussianAuxiliary {
    pub fn new(budget: DeviceBudget) -> Self {
        Self {
            shaders: SharedGpuPool::new(budget.clone()),
            bindings: SharedGpuPool::new(budget.clone()),
            layouts: SharedGpuPool::new(budget.clone()),
            pipelines: SharedGpuPool::new(budget),
        }
    }
    pub fn candidates(&self, s: Signature) -> Candidates {
        Candidates {
            _shader: self.shaders.peek(s.key(0)),
            _binding: self.bindings.peek(s.key(1)),
            _layout: self.layouts.peek(s.key(2)),
            _pipeline: self.pipelines.peek(s.key(3)),
        }
    }
    pub fn reclaimable_entries(&self) -> usize {
        self.shaders.reclaimable_entries()
            + self.bindings.reclaimable_entries()
            + self.layouts.reclaimable_entries()
            + self.pipelines.reclaimable_entries()
    }
    pub fn clear_unused(&self) -> usize {
        self.pipelines.clear_unused()
            + self.layouts.clear_unused()
            + self.bindings.clear_unused()
            + self.shaders.clear_unused()
    }
    pub fn stats(&self) -> GaussianAuxiliaryStats {
        GaussianAuxiliaryStats {
            shader_creations: self.shaders.stats().allocations,
            bind_layout_creations: self.bindings.stats().allocations,
            pipeline_layout_creations: self.layouts.stats().allocations,
            pipeline_creations: self.pipelines.stats().allocations,
            resident_objects: self.shaders.stats().resources
                + self.bindings.stats().resources
                + self.layouts.stats().resources
                + self.pipelines.stats().resources,
        }
    }
    pub fn acquire(
        &self,
        device: &wgpu::Device,
        s: Signature,
        mut reserved: BTreeMap<PhysicalKey, Reservation>,
    ) -> Result<PreparedAuxiliary, GaussianRenderError> {
        let shader = self
            .shaders
            .acquire_reserved(reserved.remove(&s.key(0)).expect("admitted shader"), || {
                Ok::<_, GaussianRenderError>(Shader(create_shader(device, s.storage)))
            })?;
        let binding = self.bindings.acquire_reserved(
            reserved.remove(&s.key(1)).expect("admitted binding layout"),
            || Ok::<_, GaussianRenderError>(BindLayout(create_binding(device, s.storage))),
        )?;
        let layout = self.layouts.acquire_reserved(
            reserved
                .remove(&s.key(2))
                .expect("admitted pipeline layout"),
            || {
                Ok::<_, GaussianRenderError>(PipelineLayout(create_layout(
                    device,
                    &binding.resource.0,
                )))
            },
        )?;
        let pipeline = self.pipelines.acquire_reserved(
            reserved
                .remove(&s.key(3))
                .expect("admitted render pipeline"),
            || {
                Ok::<_, GaussianRenderError>(Pipeline(create_pipeline(
                    device,
                    &shader.resource.0,
                    &layout.resource.0,
                    s,
                )))
            },
        )?;
        Ok(PreparedAuxiliary {
            binding: binding.resource,
            _shader: shader.resource,
            _layout: layout.resource,
            pipeline: pipeline.resource,
            leases: vec![shader.lease, binding.lease, layout.lease, pipeline.lease],
        })
    }
}
pub(super) struct LegacyProgram {
    pub pipeline: wgpu::RenderPipeline,
    pub layout: wgpu::BindGroupLayout,
}
pub(super) fn legacy(device: &wgpu::Device, s: Signature) -> LegacyProgram {
    let layout = create_binding(device, s.storage);
    let shader = create_shader(device, s.storage);
    let pipeline_layout = create_layout(device, &layout);
    LegacyProgram {
        pipeline: create_pipeline(device, &shader, &pipeline_layout, s),
        layout,
    }
}
fn create_binding(device: &wgpu::Device, storage: bool) -> wgpu::BindGroupLayout {
    let mut entries = vec![wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: wgpu::ShaderStages::VERTEX,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }];
    if storage {
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 1,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        });
    }
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("gaussian.camera.layout"),
        entries: &entries,
    })
}
fn create_shader(device: &wgpu::Device, storage: bool) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("gaussian.ellipse"),
        source: wgpu::ShaderSource::Wgsl(
            (if storage {
                include_str!("../gaussian_storage.wgsl")
            } else {
                include_str!("../gaussian.wgsl")
            })
            .into(),
        ),
    })
}
fn create_layout(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> wgpu::PipelineLayout {
    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("gaussian.pipeline.layout"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    })
}
fn create_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    pipeline_layout: &wgpu::PipelineLayout,
    s: Signature,
) -> wgpu::RenderPipeline {
    let Signature {
        storage,
        color: color_format,
        depth: depth_format,
    } = s;
    let attributes = wgpu::vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4,3=>Float32x4];
    let index_attributes = wgpu::vertex_attr_array![0=>Float32x3,1=>Uint32];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("gaussian.elliptical.radiance"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: if storage { 16 } else { 64 },
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: if storage {
                    &index_attributes
                } else {
                    &attributes
                },
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: color_format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: depth_format.map(|format| wgpu::DepthStencilState {
            format,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signatures_split_format_and_storage_without_duplicating_layouts() {
        let a = Signature {
            storage: true,
            color: wgpu::TextureFormat::Rgba8Unorm,
            depth: Some(wgpu::TextureFormat::Depth32Float),
        };
        let b = Signature {
            color: wgpu::TextureFormat::Rgba16Float,
            ..a
        };
        let c = Signature { depth: None, ..a };
        for kind in 0..3 {
            assert_eq!(a.key(kind), b.key(kind));
            assert_eq!(a.key(kind), c.key(kind));
        }
        assert_ne!(a.key(3), b.key(3));
        assert_ne!(a.key(3), c.key(3));
        for kind in 0..4 {
            assert_ne!(
                a.key(kind),
                Signature {
                    storage: false,
                    ..a
                }
                .key(kind)
            );
        }
        assert_eq!(a.requests().len(), 4);
    }
}
