//! Device-local sharing through the formal pool. Pipeline driver sizes are unknown.
use super::{TraceAbi, tracer::TraceTransportSpecialization};
use crate::core::{
    resource_budget::{
        ConsumerLease, DeviceBudget, PhysicalKey, ResourceBudgetError, ResourceClass, ResourceInfo,
    },
    shared_gpu_pool::{PoolValue, SharedGpuAcquire, SharedGpuPool, SharedGpuPoolStats},
};
use sha2::{Digest, Sha256};

mod cpu_metadata;

const TRACE_PIPELINE_KEY_COUNT: usize = 20;
const DISPLAY_PIPELINE_KEY_COUNT: usize = 1;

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
    trace_keys: [PhysicalKey; TRACE_PIPELINE_KEY_COUNT],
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
    let tag = b"cell.pathtrace.pipeline.v2";
    representation[..tag.len()].copy_from_slice(tag);
    representation[31] = family;
    PhysicalKey {
        digest: Sha256::digest(source.as_bytes()).into(),
        representation,
    }
}
fn trace_key(family: u8, source: &str, advanced_surface: bool) -> PhysicalKey {
    let mut value = key(family, source);
    // The family retains the existing ABI/transport/entry identity. Capability
    // has its own byte so the same source never aliases distinct static constants.
    value.representation[30] = u8::from(advanced_surface);
    value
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
    // Twenty trace capabilities and one display key bound the cache without a second LRU.
    pub fn new(budget: DeviceBudget) -> Self {
        Self {
            trace: SharedGpuPool::new(budget.clone()),
            display: SharedGpuPool::new(budget),
            trace_keys: std::array::from_fn(|index| {
                let advanced_surface = index >= 10;
                let (family, source) = match index % 10 {
                    0 => (0, super::INTEGRATOR_SOURCE),
                    1 => (1, super::INTEGRATOR_SOURCE),
                    2 => (2, super::INTEGRATOR_SOURCE),
                    3 => (3, super::EXTENDED_INTEGRATOR_SOURCE),
                    4 => (4, super::EXTENDED_INTEGRATOR_SOURCE),
                    5 => (5, super::EXTENDED_INTEGRATOR_SOURCE),
                    6 => (7, super::CONTROLLED_R1_COMPACT_SOURCE),
                    7 => (8, super::CONTROLLED_R1_EXTENDED_SOURCE),
                    8 => (9, super::INTEGRATOR_SOURCE),
                    9 => (10, super::EXTENDED_INTEGRATOR_SOURCE),
                    _ => unreachable!("fixed ten transport families"),
                };
                trace_key(family, source, advanced_surface)
            }),
            display_key: key(6, super::RESOLVE_SOURCE),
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
        specialization: TraceTransportSpecialization,
    ) -> Result<SharedGpuAcquire<TracePipeline>, ResourceBudgetError> {
        let index = specialization.key_index(abi);
        log::debug!(
            "Trace pipeline requested: abi={abi:?}, key={index}, transport={specialization:?}, entry={}, constants={:?}, source_bytes={}",
            specialization.entry(),
            specialization.constants(),
            specialization.source(abi).len()
        );
        self.trace
            .acquire_with_cpu_metadata(consumer, self.trace_keys[index], info(), || {
                let bindings = TraceLayoutBindings::new(abi);
                let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("raytrace trace layout"),
                    entries: bindings.as_slice(),
                });
                let pipeline_layout =
                    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("raytrace trace pipeline layout"),
                        bind_group_layouts: &[Some(&layout)],
                        immediate_size: 0,
                    });
                let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("raytrace integrator"),
                    source: wgpu::ShaderSource::Wgsl(specialization.source(abi).into()),
                });
                let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("raytrace trace"),
                    layout: Some(&pipeline_layout),
                    module: &shader,
                    entry_point: Some(specialization.entry()),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: specialization.constants(),
                        ..Default::default()
                    },
                    cache: None,
                });
                Ok(PoolValue::with_owned_metadata_upper(
                    TracePipeline { layout, pipeline },
                    0,
                ))
            })
    }
    pub fn display(
        &self,
        device: &wgpu::Device,
        consumer: &ConsumerLease,
    ) -> Result<SharedGpuAcquire<DisplayPipeline>, ResourceBudgetError> {
        self.display
            .acquire_with_cpu_metadata(consumer, self.display_key, info(), || {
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
                Ok(PoolValue::with_owned_metadata_upper(
                    DisplayPipeline {
                        shader,
                        layout,
                        pipeline_layout,
                    },
                    0,
                ))
            })
    }
}
struct TraceLayoutBindings {
    entries: [wgpu::BindGroupLayoutEntry; 9],
    len: usize,
}
impl TraceLayoutBindings {
    fn new(abi: TraceAbi) -> Self {
        let pixel_binding = match abi {
            TraceAbi::Compact4 => 4,
            TraceAbi::Extended8 => 8,
        };
        Self {
            entries: std::array::from_fn(|i| {
                buffer_layout(
                    i as u32,
                    wgpu::ShaderStages::COMPUTE,
                    if i == 0 {
                        wgpu::BufferBindingType::Uniform
                    } else {
                        wgpu::BufferBindingType::Storage {
                            read_only: i != pixel_binding,
                        }
                    },
                )
            }),
            len: pixel_binding + 1,
        }
    }
    fn as_slice(&self) -> &[wgpu::BindGroupLayoutEntry] {
        &self.entries[..self.len]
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
