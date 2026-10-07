//! Device-local sharing through the formal pool. Pipeline driver sizes are unknown.
use super::TraceAbi;
use crate::core::{
    resource_budget::{
        ConsumerLease, DeviceBudget, PhysicalKey, ResourceBudgetError, ResourceClass, ResourceInfo,
    },
    shared_gpu_pool::{SharedGpuAcquire, SharedGpuPool, SharedGpuPoolStats},
};
use sha2::{Digest, Sha256};

pub(super) struct TracePipeline {
    pub layout: wgpu::BindGroupLayout,
    pub pipeline: wgpu::ComputePipeline,
}
pub(super) struct DisplayPipeline {
    pub shader: wgpu::ShaderModule,
    pub layout: wgpu::BindGroupLayout,
    pub pipeline_layout: wgpu::PipelineLayout,
}
pub(super) struct PipelineCache {
    trace: SharedGpuPool<TracePipeline>,
    display: SharedGpuPool<DisplayPipeline>,
    trace_keys: [PhysicalKey; 2],
    display_key: PhysicalKey,
}
/// Committed pool creations/hits, not driver compilation time or GPU byte sizes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TracePipelinePoolStats {
    pub trace: SharedGpuPoolStats,
    pub display: SharedGpuPoolStats,
}
fn key(family: u8, source: &str) -> PhysicalKey {
    let mut representation = [0; 32];
    let tag = b"cell.pathtrace.pipeline.v1";
    representation[..tag.len()].copy_from_slice(tag);
    representation[31] = family;
    PhysicalKey {
        digest: Sha256::digest(source.as_bytes()).into(),
        representation,
    }
}
fn info() -> ResourceInfo {
    // Unknown opaque backend storage, exactly as the static-renderer auxiliary pool.
    ResourceInfo {
        class: ResourceClass::PipelineAuxiliary,
        bytes: 0,
    }
}
impl PipelineCache {
    // Retain the budget only, never DeviceResources or another service owner.
    // These three compile-time keys bound cached resources without a second LRU.
    pub fn new(budget: DeviceBudget) -> Self {
        Self {
            trace: SharedGpuPool::new(budget.clone()),
            display: SharedGpuPool::new(budget),
            trace_keys: [
                key(0, super::INTEGRATOR_SOURCE),
                key(1, super::EXTENDED_INTEGRATOR_SOURCE),
            ],
            display_key: key(2, super::RESOLVE_SOURCE),
        }
    }
    pub fn stats(&self) -> TracePipelinePoolStats {
        TracePipelinePoolStats {
            trace: self.trace.stats(),
            display: self.display.stats(),
        }
    }
    pub fn trace(
        &self,
        device: &wgpu::Device,
        consumer: &ConsumerLease,
        abi: TraceAbi,
    ) -> Result<SharedGpuAcquire<TracePipeline>, ResourceBudgetError> {
        let index = match abi {
            TraceAbi::Compact4 => 0,
            TraceAbi::Extended8 => 1,
        };
        self.trace
            .acquire(consumer, self.trace_keys[index], info(), || {
                let pixel_binding = match abi {
                    TraceAbi::Compact4 => 4,
                    TraceAbi::Extended8 => 8,
                };
                let mut bindings = vec![buffer_layout(
                    0,
                    wgpu::ShaderStages::COMPUTE,
                    wgpu::BufferBindingType::Uniform,
                )];
                for i in 1..=pixel_binding {
                    bindings.push(buffer_layout(
                        i,
                        wgpu::ShaderStages::COMPUTE,
                        wgpu::BufferBindingType::Storage {
                            read_only: i != pixel_binding,
                        },
                    ));
                }
                let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("raytrace trace layout"),
                    entries: &bindings,
                });
                let pipeline_layout =
                    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("raytrace trace pipeline layout"),
                        bind_group_layouts: &[Some(&layout)],
                        immediate_size: 0,
                    });
                let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("raytrace integrator"),
                    source: wgpu::ShaderSource::Wgsl(
                        super::shader_sources_for_abi(abi)[0].1.into(),
                    ),
                });
                let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("raytrace trace"),
                    layout: Some(&pipeline_layout),
                    module: &shader,
                    entry_point: Some("trace_main"),
                    compilation_options: Default::default(),
                    cache: None,
                });
                Ok(TracePipeline { layout, pipeline })
            })
    }
    pub fn display(
        &self,
        device: &wgpu::Device,
        consumer: &ConsumerLease,
    ) -> Result<SharedGpuAcquire<DisplayPipeline>, ResourceBudgetError> {
        self.display
            .acquire(consumer, self.display_key, info(), || {
                let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("raytrace display"),
                    source: wgpu::ShaderSource::Wgsl(super::RESOLVE_SOURCE.into()),
                });
                let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("raytrace display layout"),
                    entries: &[
                        buffer_layout(
                            0,
                            wgpu::ShaderStages::FRAGMENT,
                            wgpu::BufferBindingType::Uniform,
                        ),
                        buffer_layout(
                            1,
                            wgpu::ShaderStages::FRAGMENT,
                            wgpu::BufferBindingType::Storage { read_only: true },
                        ),
                    ],
                });
                let pipeline_layout =
                    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("raytrace resolve pipeline layout"),
                        bind_group_layouts: &[Some(&layout)],
                        immediate_size: 0,
                    });
                Ok(DisplayPipeline {
                    shader,
                    layout,
                    pipeline_layout,
                })
            })
    }
}
fn buffer_layout(
    binding: u32,
    visibility: wgpu::ShaderStages,
    ty: wgpu::BufferBindingType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn immutable_pipeline_keys_cover_source_family_and_layout_version() {
        let compact = key(0, super::super::INTEGRATOR_SOURCE);
        let extended = key(1, super::super::EXTENDED_INTEGRATOR_SOURCE);
        let display = key(2, super::super::RESOLVE_SOURCE);
        assert_ne!(compact, extended);
        assert_ne!(compact, display);
        assert_ne!(key(0, "a"), key(0, "b"));
        assert_ne!(key(0, "a"), key(1, "a"));
        assert_eq!(compact, key(0, super::super::INTEGRATOR_SOURCE));
    }
}
