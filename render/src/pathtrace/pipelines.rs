//! Device-shared pipeline cache for the specialized megakernel, GPU utility passes,
//! and real-time HDR resolve render pipeline.
use super::{TraceAbi, prepare::TraceFeatureFlags};
use crate::core::{
    device_resources::DeviceResources,
    resource_budget::{
        ConsumerBudgetLimits, ConsumerKind, ConsumerLease, DeviceBudget, DeviceBudgetLimits,
        PhysicalKey, ResourceBudgetError, ResourceClass, ResourceInfo,
    },
    shared_gpu_pool::{
        PoolValue, SharedGpuAcquire, SharedGpuCreation, SharedGpuPool, SharedGpuPoolStats,
        SharedGpuResource, SharedGpuStage, SharedGpuWaiting,
    },
};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    fmt::Write,
    mem::{size_of, size_of_val},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
};

const FEATURE_COMBO_COUNT: usize = 128;
const TRACE_PIPELINE_KEY_COUNT: usize = FEATURE_COMBO_COUNT * 2;
const MAX_PIPELINE_OBSERVERS: usize = 64;
const MAX_COMPILE_QUEUE: usize = 64;
const PIPELINE_ERROR_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TraceTransportSpecialization {
    pub abi: TraceAbi,
    pub features: TraceFeatureFlags,
}

impl TraceTransportSpecialization {
    pub fn for_prepared(scene: &super::prepare::PreparedScene, abi: TraceAbi) -> Self {
        Self {
            abi,
            features: scene.features(),
        }
    }

    pub fn key_index(self) -> usize {
        let abi_offset = match self.abi {
            TraceAbi::Compact4 => 0,
            TraceAbi::Extended8 => FEATURE_COMBO_COUNT,
        };
        abi_offset + usize::from(self.features.bits() & 0x7f)
    }

    pub fn constants(self) -> [(&'static str, f64); 7] {
        let f = self.features;
        [
            ("FEAT_CLEARCOAT", f64::from(u8::from(f.has_clearcoat))),
            ("FEAT_SHEEN", f64::from(u8::from(f.has_sheen))),
            ("FEAT_TRANSMISSION", f64::from(u8::from(f.has_transmission))),
            ("FEAT_VOLUME", f64::from(u8::from(f.has_volume))),
            ("FEAT_SUBSURFACE", f64::from(u8::from(f.has_subsurface))),
            ("FEAT_ANISOTROPY", f64::from(u8::from(f.has_anisotropy))),
            ("FEAT_ALPHA", f64::from(u8::from(f.has_alpha))),
        ]
    }
}

pub(super) struct TracePipeline {
    pub trace_layout: wgpu::BindGroupLayout,
    pub trace_pipeline: wgpu::ComputePipeline,
    pub util_layout: wgpu::BindGroupLayout,
    pub clear_pipeline: wgpu::ComputePipeline,
    pub pack_pipeline: wgpu::ComputePipeline,
}

pub(super) struct DisplayPipeline {
    pub shader: wgpu::ShaderModule,
    pub layout: wgpu::BindGroupLayout,
    pub pipeline_layout: wgpu::PipelineLayout,
    pub dummy_denoised_view: wgpu::TextureView,
    pub denoise_layout: wgpu::BindGroupLayout,
    pub denoise_prepare_pipeline: wgpu::ComputePipeline,
    pub denoise_step_pipeline: wgpu::ComputePipeline,
    pub denoise_remodulate_pipeline: wgpu::ComputePipeline,
    render_pipelines: Mutex<Vec<(wgpu::TextureFormat, Arc<wgpu::RenderPipeline>)>>,
}

impl DisplayPipeline {
    pub fn render_pipeline_for(
        &self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
    ) -> Arc<wgpu::RenderPipeline> {
        let mut cache = self
            .render_pipelines
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some((_, existing)) = cache.iter().find(|(fmt, _)| *fmt == format) {
            return existing.clone();
        }
        let created = Arc::new(
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("render.pathtrace.resolve.pipeline"),
                layout: Some(&self.pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            }),
        );
        cache.push((format, created.clone()));
        created
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TracePipelinePoolStats {
    pub trace: SharedGpuPoolStats,
    pub display: SharedGpuPoolStats,
}

struct CompileQueue {
    active: bool,
    pending: VecDeque<PreparationTask>,
}

impl CompileQueue {
    fn new() -> Self {
        Self {
            active: false,
            pending: VecDeque::new(),
        }
    }

    fn push(&mut self, task: PreparationTask) -> Result<Option<PreparationTask>, PreparationTask> {
        if !self.active {
            self.active = true;
            return Ok(Some(task));
        }
        if self.pending.len() >= MAX_COMPILE_QUEUE {
            return Err(task);
        }
        self.pending.push_back(task);
        Ok(None)
    }

    fn finish(&mut self) -> Option<PreparationTask> {
        match self.pending.pop_front() {
            Some(next) => Some(next),
            None => {
                self.active = false;
                None
            }
        }
    }
}

pub(super) struct PipelineCache {
    trace: SharedGpuPool<TracePipeline>,
    display: SharedGpuPool<DisplayPipeline>,
    trace_keys: Box<[PhysicalKey; TRACE_PIPELINE_KEY_COUNT]>,
    display_key: PhysicalKey,
    preparations: Mutex<Box<[Weak<PipelinePreparationState>; TRACE_PIPELINE_KEY_COUNT]>>,
    compile_queue: Mutex<CompileQueue>,
}

fn pipeline_info() -> ResourceInfo {
    ResourceInfo {
        class: ResourceClass::PipelineAuxiliary,
        bytes: 0,
    }
}

fn make_trace_key(index: usize) -> PhysicalKey {
    let mut hasher = Sha256::new();
    hasher.update(b"cell.pathtrace.megakernel.v3");
    hasher.update((index as u32).to_le_bytes());
    hasher.update((super::INTEGRATOR_SOURCE.len() as u64).to_le_bytes());
    hasher.update(super::INTEGRATOR_SOURCE.as_bytes());
    hasher.update((super::UTILITY_SOURCE.len() as u64).to_le_bytes());
    hasher.update(super::UTILITY_SOURCE.as_bytes());
    let mut representation = [0u8; 32];
    let tag = b"cell.pathtrace.pipeline.v3";
    representation[..tag.len()].copy_from_slice(tag);
    representation[30] = (index >> 7) as u8;
    representation[31] = (index & 0x7f) as u8;
    PhysicalKey {
        digest: hasher.finalize().into(),
        representation,
    }
}

fn make_display_key() -> PhysicalKey {
    let mut hasher = Sha256::new();
    hasher.update(b"cell.pathtrace.resolve.denoise.v4");
    hasher.update((super::RESOLVE_SOURCE.len() as u64).to_le_bytes());
    hasher.update(super::RESOLVE_SOURCE.as_bytes());
    hasher.update((super::DENOISE_SOURCE.len() as u64).to_le_bytes());
    hasher.update(super::DENOISE_SOURCE.as_bytes());
    let mut representation = [0u8; 32];
    let tag = b"cell.pathtrace.resolve.v4";
    representation[..tag.len()].copy_from_slice(tag);
    PhysicalKey {
        digest: hasher.finalize().into(),
        representation,
    }
}

fn create_trace_bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    use wgpu::{
        BindGroupLayoutEntry as E, BindingType as B, BufferBindingType as Buf, SamplerBindingType,
        ShaderStages as S, StorageTextureAccess as Sta, TextureFormat as Tf,
        TextureSampleType as Tst, TextureViewDimension as Dim,
    };
    let ro_storage = B::Buffer {
        ty: Buf::Storage { read_only: true },
        has_dynamic_offset: false,
        min_binding_size: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("render.pathtrace.megakernel.bgl"),
        entries: &[
            E {
                binding: 0,
                visibility: S::COMPUTE,
                ty: B::Buffer {
                    ty: Buf::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            E {
                binding: 1,
                visibility: S::COMPUTE,
                ty: ro_storage,
                count: None,
            },
            E {
                binding: 2,
                visibility: S::COMPUTE,
                ty: ro_storage,
                count: None,
            },
            E {
                binding: 3,
                visibility: S::COMPUTE,
                ty: ro_storage,
                count: None,
            },
            E {
                binding: 4,
                visibility: S::COMPUTE,
                ty: B::Texture {
                    sample_type: Tst::Float { filterable: false },
                    view_dimension: Dim::D2Array,
                    multisampled: false,
                },
                count: None,
            },
            E {
                binding: 5,
                visibility: S::COMPUTE,
                ty: B::Texture {
                    sample_type: Tst::Float { filterable: false },
                    view_dimension: Dim::D2,
                    multisampled: false,
                },
                count: None,
            },
            E {
                binding: 6,
                visibility: S::COMPUTE,
                ty: B::Texture {
                    sample_type: Tst::Float { filterable: false },
                    view_dimension: Dim::D2,
                    multisampled: false,
                },
                count: None,
            },
            E {
                binding: 7,
                visibility: S::COMPUTE,
                ty: B::Texture {
                    sample_type: Tst::Float { filterable: true },
                    view_dimension: Dim::D3,
                    multisampled: false,
                },
                count: None,
            },
            E {
                binding: 8,
                visibility: S::COMPUTE,
                ty: B::Texture {
                    sample_type: Tst::Float { filterable: false },
                    view_dimension: Dim::D2,
                    multisampled: false,
                },
                count: None,
            },
            E {
                binding: 9,
                visibility: S::COMPUTE,
                ty: B::Sampler(SamplerBindingType::Filtering),
                count: None,
            },
            E {
                binding: 10,
                visibility: S::COMPUTE,
                ty: B::StorageTexture {
                    access: Sta::ReadWrite,
                    format: Tf::R32Float,
                    view_dimension: Dim::D2Array,
                },
                count: None,
            },
            E {
                binding: 11,
                visibility: S::COMPUTE,
                ty: B::StorageTexture {
                    access: Sta::ReadWrite,
                    format: Tf::R32Uint,
                    view_dimension: Dim::D2,
                },
                count: None,
            },
        ],
    })
}

fn create_utility_pipelines(
    device: &wgpu::Device,
) -> (
    wgpu::BindGroupLayout,
    wgpu::ComputePipeline,
    wgpu::ComputePipeline,
) {
    let util_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("render.pathtrace.utility.bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::ReadWrite,
                    format: wgpu::TextureFormat::R32Float,
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::ReadWrite,
                    format: wgpu::TextureFormat::R32Uint,
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("render.pathtrace.utility.pl"),
        bind_group_layouts: &[Some(&util_layout)],
        immediate_size: 0,
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("render.pathtrace.utility.shader"),
        source: wgpu::ShaderSource::Wgsl(super::UTILITY_SOURCE.into()),
    });
    let clear_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("render.pathtrace.clear_targets"),
        layout: Some(&pl),
        module: &module,
        entry_point: Some("clear_targets"),
        compilation_options: Default::default(),
        cache: None,
    });
    let pack_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("render.pathtrace.pack_snapshot_chunk"),
        layout: Some(&pl),
        module: &module,
        entry_point: Some("pack_snapshot_chunk"),
        compilation_options: Default::default(),
        cache: None,
    });
    (util_layout, clear_pipeline, pack_pipeline)
}

#[cfg(not(target_arch = "wasm32"))]
fn create_native_trace_pipeline(
    device: &wgpu::Device,
    spec: TraceTransportSpecialization,
) -> TracePipeline {
    let trace_layout = create_trace_bind_group_layout(device);
    let trace_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("render.pathtrace.megakernel.pl"),
        bind_group_layouts: &[Some(&trace_layout)],
        immediate_size: 0,
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("render.pathtrace.integrator"),
        source: wgpu::ShaderSource::Wgsl(super::INTEGRATOR_SOURCE.into()),
    });
    let constants = spec.constants();
    let trace_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("render.pathtrace.megakernel"),
        layout: Some(&trace_pl),
        module: &shader,
        entry_point: Some("main_trace"),
        compilation_options: wgpu::PipelineCompilationOptions {
            constants: &constants,
            ..Default::default()
        },
        cache: None,
    });
    let (util_layout, clear_pipeline, pack_pipeline) = create_utility_pipelines(device);
    TracePipeline {
        trace_layout,
        trace_pipeline,
        util_layout,
        clear_pipeline,
        pack_pipeline,
    }
}

impl PipelineCache {
    pub fn new(budget: DeviceBudget) -> Self {
        let keys_vec: Vec<PhysicalKey> =
            (0..TRACE_PIPELINE_KEY_COUNT).map(make_trace_key).collect();
        let trace_keys: Box<[PhysicalKey; TRACE_PIPELINE_KEY_COUNT]> = keys_vec
            .into_boxed_slice()
            .try_into()
            .expect("exact trace pipeline key count");
        let preps_vec: Vec<Weak<PipelinePreparationState>> =
            (0..TRACE_PIPELINE_KEY_COUNT).map(|_| Weak::new()).collect();
        let preparations: Box<[Weak<PipelinePreparationState>; TRACE_PIPELINE_KEY_COUNT]> =
            preps_vec
                .into_boxed_slice()
                .try_into()
                .expect("exact preparation slot count");
        Self {
            trace: SharedGpuPool::new(budget.clone()),
            display: SharedGpuPool::new(budget),
            trace_keys,
            display_key: make_display_key(),
            preparations: Mutex::new(preparations),
            compile_queue: Mutex::new(CompileQueue::new()),
        }
    }

    pub fn stats(&self) -> TracePipelinePoolStats {
        TracePipelinePoolStats {
            trace: self.trace.stats(),
            display: self.display.stats(),
        }
    }

    pub fn acquire_trace(
        &self,
        device: &wgpu::Device,
        consumer: &ConsumerLease,
        spec: TraceTransportSpecialization,
    ) -> Result<SharedGpuAcquire<TracePipeline>, ResourceBudgetError> {
        let index = spec.key_index();
        #[cfg(target_arch = "wasm32")]
        {
            let _ = device;
            return self.trace.acquire_with_cpu_metadata(
                consumer,
                self.trace_keys[index],
                pipeline_info(),
                || Err::<PoolValue<TracePipeline>, _>(ResourceBudgetError::Busy),
            );
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.trace.acquire_with_cpu_metadata(
            consumer,
            self.trace_keys[index],
            pipeline_info(),
            || {
                let p = create_native_trace_pipeline(device, spec);
                Ok(PoolValue::with_owned_metadata_upper(p, 0))
            },
        )
    }

    pub fn acquire_display(
        &self,
        device: &wgpu::Device,
        consumer: &ConsumerLease,
    ) -> Result<SharedGpuAcquire<DisplayPipeline>, ResourceBudgetError> {
        self.display
            .acquire_with_cpu_metadata(consumer, self.display_key, pipeline_info(), || {
                let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("render.pathtrace.resolve.shader"),
                    source: wgpu::ShaderSource::Wgsl(super::RESOLVE_SOURCE.into()),
                });
                let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("render.pathtrace.resolve.bgl"),
                    entries: &[
                        wgpu::BindGroupLayoutEntry {
                            binding: 0,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Uniform,
                                has_dynamic_offset: false,
                                min_binding_size: None,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 1,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                                view_dimension: wgpu::TextureViewDimension::D2Array,
                                multisampled: false,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 2,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: None,
                        },
                    ],
                });
                let pipeline_layout =
                    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("render.pathtrace.resolve.pl"),
                        bind_group_layouts: &[Some(&layout)],
                        immediate_size: 0,
                    });
                let dummy_tex = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("render.pathtrace.resolve.dummy_denoised"),
                    size: wgpu::Extent3d {
                        width: 1,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba16Float,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                let dummy_denoised_view =
                    dummy_tex.create_view(&wgpu::TextureViewDescriptor::default());

                let denoise_layout =
                    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                        label: Some("render.pathtrace.denoise.bgl"),
                        entries: &[
                            wgpu::BindGroupLayoutEntry {
                                binding: 0,
                                visibility: wgpu::ShaderStages::COMPUTE,
                                ty: wgpu::BindingType::Buffer {
                                    ty: wgpu::BufferBindingType::Uniform,
                                    has_dynamic_offset: false,
                                    min_binding_size: None,
                                },
                                count: None,
                            },
                            wgpu::BindGroupLayoutEntry {
                                binding: 1,
                                visibility: wgpu::ShaderStages::COMPUTE,
                                ty: wgpu::BindingType::Texture {
                                    sample_type: wgpu::TextureSampleType::Float {
                                        filterable: false,
                                    },
                                    view_dimension: wgpu::TextureViewDimension::D2Array,
                                    multisampled: false,
                                },
                                count: None,
                            },
                            wgpu::BindGroupLayoutEntry {
                                binding: 2,
                                visibility: wgpu::ShaderStages::COMPUTE,
                                ty: wgpu::BindingType::Texture {
                                    sample_type: wgpu::TextureSampleType::Uint,
                                    view_dimension: wgpu::TextureViewDimension::D2,
                                    multisampled: false,
                                },
                                count: None,
                            },
                            wgpu::BindGroupLayoutEntry {
                                binding: 3,
                                visibility: wgpu::ShaderStages::COMPUTE,
                                ty: wgpu::BindingType::Texture {
                                    sample_type: wgpu::TextureSampleType::Float {
                                        filterable: false,
                                    },
                                    view_dimension: wgpu::TextureViewDimension::D2,
                                    multisampled: false,
                                },
                                count: None,
                            },
                            wgpu::BindGroupLayoutEntry {
                                binding: 4,
                                visibility: wgpu::ShaderStages::COMPUTE,
                                ty: wgpu::BindingType::StorageTexture {
                                    access: wgpu::StorageTextureAccess::WriteOnly,
                                    format: wgpu::TextureFormat::Rgba16Float,
                                    view_dimension: wgpu::TextureViewDimension::D2,
                                },
                                count: None,
                            },
                        ],
                    });
                let denoise_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("render.pathtrace.denoise.pl"),
                    bind_group_layouts: &[Some(&denoise_layout)],
                    immediate_size: 0,
                });
                let denoise_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("render.pathtrace.denoise_atrous.shader"),
                    source: wgpu::ShaderSource::Wgsl(super::DENOISE_SOURCE.into()),
                });
                let denoise_prepare_pipeline =
                    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                        label: Some("render.pathtrace.denoise_prepare"),
                        layout: Some(&denoise_pl),
                        module: &denoise_shader,
                        entry_point: Some("denoise_prepare"),
                        compilation_options: Default::default(),
                        cache: None,
                    });
                let denoise_step_pipeline =
                    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                        label: Some("render.pathtrace.denoise_atrous_step"),
                        layout: Some(&denoise_pl),
                        module: &denoise_shader,
                        entry_point: Some("denoise_atrous_step"),
                        compilation_options: Default::default(),
                        cache: None,
                    });
                let denoise_remodulate_pipeline =
                    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                        label: Some("render.pathtrace.denoise_remodulate"),
                        layout: Some(&denoise_pl),
                        module: &denoise_shader,
                        entry_point: Some("denoise_remodulate"),
                        compilation_options: Default::default(),
                        cache: None,
                    });

                Ok(PoolValue::with_owned_metadata_upper(
                    DisplayPipeline {
                        shader,
                        layout,
                        pipeline_layout,
                        dummy_denoised_view,
                        denoise_layout,
                        denoise_prepare_pipeline,
                        denoise_step_pipeline,
                        denoise_remodulate_pipeline,
                        render_pipelines: Mutex::new(Vec::new()),
                    },
                    0,
                ))
            })
    }

    pub fn prepare(
        self: &Arc<Self>,
        domain: &Arc<DeviceResources>,
        spec: TraceTransportSpecialization,
    ) -> Result<TracePipelinePreparation, String> {
        let consumer = domain
            .budget()
            .register_consumer(
                ConsumerKind::Other,
                ConsumerBudgetLimits {
                    max_working_set_bytes: 0,
                    max_resources: 1,
                },
            )
            .map_err(|e| e.to_string())?;
        let interest = Arc::new(PreparationInterest {
            wanted: AtomicBool::new(true),
            wake: Mutex::new(None),
        });
        let index = spec.key_index();
        let mut pending = self.preparations.lock().unwrap_or_else(|e| e.into_inner());
        let stage = self
            .trace
            .reserve_staged(&consumer, self.trace_keys[index], pipeline_info())
            .map_err(|e| e.to_string())?;
        let (state, waiting, ready, task, stage_name) = match stage {
            SharedGpuStage::Resident(ready) => {
                let state = Arc::new(PipelinePreparationState::new());
                state.register(&interest)?;
                state.publish(PreparationStatus::Ready(ready.resource.clone()));
                (state, None, Some(ready), None, "Resident")
            }
            SharedGpuStage::Waiting(waiting) => {
                let state = pending[index]
                    .upgrade()
                    .ok_or("Trace pipeline producer is unavailable")?;
                state.register(&interest)?;
                (state, Some(waiting), None, None, "WaitingJoin")
            }
            SharedGpuStage::Creation(creation) => {
                let state = Arc::new(PipelinePreparationState::new());
                state.register(&interest)?;
                let waiting = match self
                    .trace
                    .reserve_staged(&consumer, self.trace_keys[index], pipeline_info())
                    .map_err(|e| e.to_string())?
                {
                    SharedGpuStage::Waiting(w) => w,
                    _ => return Err("Trace pipeline lost its unique producer ticket".into()),
                };
                pending[index] = Arc::downgrade(&state);
                let task = PreparationTask {
                    domain: Arc::downgrade(domain),
                    cache: Arc::downgrade(self),
                    state: state.clone(),
                    creation,
                    spec,
                };
                (state, Some(waiting), None, Some(task), "Creation")
            }
        };
        drop(pending);

        let owner = TracePipelinePreparation {
            cache: self.clone(),
            state,
            interest,
            waiting,
            ready,
            _consumer: consumer,
            cancelled: false,
            domain_generation: domain.budget().generation(),
            _domain: domain.clone(),
        };
        log::debug!(
            target: "cell_pathtrace_pipeline",
            "CELL_PATHTRACE_PIPELINE {{\"event\":\"Stage\",\"stage\":\"{stage_name}\",\"index\":{index},\"cache\":{},\"state\":{},\"interest\":{},\"domain\":{}}}",
            Arc::as_ptr(self) as usize,
            Arc::as_ptr(&owner.state) as usize,
            Arc::as_ptr(&owner.interest) as usize,
            owner.domain_generation,
        );
        if let Some(task) = task {
            let start = self
                .compile_queue
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(task);
            match start {
                Ok(Some(task)) => self.start_preparation_worker(task),
                Ok(None) => {}
                Err(task) => {
                    let st = task.state.clone();
                    drop(task);
                    st.publish(PreparationStatus::Failed(
                        "Trace pipeline compile queue is full".into(),
                    ));
                }
            }
        }
        Ok(owner)
    }

    fn start_preparation_worker(&self, task: PreparationTask) {
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(run_preparation_task(Some(task)));

        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut cur = task;
            loop {
                let st = cur.state.clone();
                match std::thread::Builder::new()
                    .name("cell-trace-pipeline".into())
                    .spawn(move || pollster::block_on(run_preparation_task(Some(cur))))
                {
                    Ok(_) => return,
                    Err(err) => st.publish(PreparationStatus::Failed(bounded_error(&err))),
                }
                let next = self
                    .compile_queue
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .finish();
                match next {
                    Some(queued) => cur = queued,
                    None => return,
                }
            }
        }
    }
}

fn bounded_error(err: &dyn std::fmt::Display) -> String {
    let mut out = String::new();
    let _ = write!(&mut out, "{err}");
    if out.len() > PIPELINE_ERROR_BYTES {
        out.truncate(PIPELINE_ERROR_BYTES);
    }
    out
}

struct PreparationInterest {
    wanted: AtomicBool,
    wake: Mutex<Option<super::job::Wake>>,
}

enum PreparationStatus {
    Pending,
    Ready(Arc<SharedGpuResource<TracePipeline>>),
    Failed(String),
    Unwanted,
}

struct PipelinePreparationState {
    status: Mutex<PreparationStatus>,
    observers: Mutex<[Weak<PreparationInterest>; MAX_PIPELINE_OBSERVERS]>,
}

impl PipelinePreparationState {
    fn new() -> Self {
        Self {
            status: Mutex::new(PreparationStatus::Pending),
            observers: Mutex::new(std::array::from_fn(|_| Weak::new())),
        }
    }

    fn register(&self, interest: &Arc<PreparationInterest>) -> Result<(), String> {
        let mut obs = self.observers.lock().unwrap_or_else(|e| e.into_inner());
        let Some(slot) = obs.iter_mut().find(|s| s.strong_count() == 0) else {
            return Err("Trace pipeline preparation exceeds 64 simultaneous observers".into());
        };
        *slot = Arc::downgrade(interest);
        Ok(())
    }

    fn readers(&self) -> [Option<Arc<PreparationInterest>>; MAX_PIPELINE_OBSERVERS] {
        let obs = self.observers.lock().unwrap_or_else(|e| e.into_inner());
        std::array::from_fn(|i| obs[i].upgrade())
    }

    fn wanted(&self) -> bool {
        self.readers()
            .iter()
            .flatten()
            .any(|v| v.wanted.load(Ordering::Acquire))
    }

    fn publish(&self, next: PreparationStatus) {
        let previous = {
            let mut status = self.status.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::replace(&mut *status, next)
        };
        drop(previous);
        for interest in self.readers().into_iter().flatten() {
            let wake = interest
                .wake
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if let Some(w) = wake {
                w();
            }
        }
    }

    fn settled(&self) -> bool {
        !matches!(
            *self.status.lock().unwrap_or_else(|e| e.into_inner()),
            PreparationStatus::Pending
        )
    }
}

pub struct TracePipelinePreparation {
    cache: Arc<PipelineCache>,
    state: Arc<PipelinePreparationState>,
    interest: Arc<PreparationInterest>,
    waiting: Option<SharedGpuWaiting>,
    ready: Option<SharedGpuAcquire<TracePipeline>>,
    _consumer: ConsumerLease,
    cancelled: bool,
    domain_generation: u64,
    _domain: Arc<DeviceResources>,
}

impl TracePipelinePreparation {
    pub fn set_waker(&mut self, wake: Option<super::job::Wake>) {
        let previous = {
            let mut slot = self.interest.wake.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::replace(&mut *slot, wake.clone())
        };
        drop(previous);
        if self.state.settled()
            && let Some(w) = wake
        {
            w();
        }
    }

    pub fn cancel(&mut self) {
        self.cancelled = true;
        self.interest.wanted.store(false, Ordering::Release);
        drop(self.ready.take());
        drop(self.waiting.take());
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    pub fn is_settled(&self) -> bool {
        self.state.settled()
    }

    pub fn poll(&mut self) -> Result<bool, String> {
        if self
            .ready
            .as_ref()
            .is_some_and(|ready| !ready.lease.is_valid())
        {
            return Err("Trace pipeline preparation device is invalid".into());
        }
        if self.ready.is_some() {
            return Ok(true);
        }
        if self.cancelled {
            return Ok(self.state.settled());
        }
        let resource = {
            let status = self.state.status.lock().unwrap_or_else(|e| e.into_inner());
            match &*status {
                PreparationStatus::Pending => return Ok(false),
                PreparationStatus::Failed(error) => return Err(error.clone()),
                PreparationStatus::Unwanted => {
                    return Err("Trace pipeline preparation was withdrawn".into());
                }
                PreparationStatus::Ready(res) => res.clone(),
            }
        };
        if resource.physical_lease().generation() != self.domain_generation
            || !resource.physical_lease().is_valid()
        {
            return Err("Trace pipeline preparation device is invalid".into());
        }
        let waiting = self
            .waiting
            .as_mut()
            .ok_or("Trace preparation lost its reader reservation")?;
        self.ready = Some(
            self.cache
                .trace
                .finish_waiting(waiting)
                .map_err(|e| e.to_string())?,
        );
        drop(self.waiting.take());
        Ok(true)
    }

    pub fn cpu_layout_upper_bytes() -> Result<usize, String> {
        let ledger = DeviceBudget::static_registered_cpu_metadata(DeviceBudgetLimits {
            max_physical_bytes: 0,
            max_resources: 1,
            max_consumers: 1,
            max_inflight_frames: 0,
            max_frame_pins: 0,
        })
        .map_err(|e| e.to_string())?
        .owned_heap_upper_bytes;
        let ledger =
            usize::try_from(ledger).map_err(|_| "Trace preparation ledger layout overflow")?;
        let task = size_of_val(&run_preparation_task(None));
        Ok(size_of::<Self>()
            + size_of::<PipelinePreparationState>()
            + size_of::<PreparationInterest>()
            + PIPELINE_ERROR_BYTES
            + ledger
            + task
            + 4096)
    }

    pub fn retained_cpu_upper_bytes(&self) -> Result<usize, String> {
        Self::cpu_layout_upper_bytes()
    }
}

impl Drop for TracePipelinePreparation {
    fn drop(&mut self) {
        self.cancel();
    }
}

struct PreparationTask {
    domain: Weak<DeviceResources>,
    cache: Weak<PipelineCache>,
    state: Arc<PipelinePreparationState>,
    creation: SharedGpuCreation,
    spec: TraceTransportSpecialization,
}

async fn run_preparation_task(input: Option<PreparationTask>) {
    let Some(mut task) = input else {
        return;
    };
    let Some(cache) = task.cache.upgrade() else {
        return;
    };
    loop {
        compile_preparation_task(task).await;
        let next = cache
            .compile_queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .finish();
        match next {
            Some(queued) => task = queued,
            None => return,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
async fn compile_preparation_task(task: PreparationTask) {
    let PreparationTask {
        domain,
        cache,
        state,
        creation,
        spec,
    } = task;
    if !state.wanted() {
        drop(creation);
        state.publish(PreparationStatus::Unwanted);
        return;
    }
    let Some(domain) = domain.upgrade() else {
        drop(creation);
        state.publish(PreparationStatus::Failed(
            "Trace preparation device was released".into(),
        ));
        return;
    };
    let Some(cache) = cache.upgrade() else {
        drop(creation);
        state.publish(PreparationStatus::Failed(
            "Trace preparation cache was released".into(),
        ));
        return;
    };
    if !domain.budget().is_valid() {
        drop(creation);
        state.publish(PreparationStatus::Failed(
            "Trace preparation device is invalid".into(),
        ));
        return;
    }
    let device = domain.device();
    let scopes = [
        wgpu::ErrorFilter::OutOfMemory,
        wgpu::ErrorFilter::Internal,
        wgpu::ErrorFilter::Validation,
    ]
    .map(|filter| device.push_error_scope(filter));
    let pipeline = create_native_trace_pipeline(device, spec);
    let mut error = None;
    for scope in scopes.into_iter().rev() {
        if let Some(captured) = pollster::block_on(scope.pop()) {
            error.get_or_insert_with(|| bounded_error(&captured));
        }
    }
    let _guard = cache.preparations.lock().unwrap_or_else(|e| e.into_inner());
    if !state.wanted() || error.is_some() {
        drop(pipeline);
        drop(creation);
        state.publish(error.map_or(PreparationStatus::Unwanted, PreparationStatus::Failed));
        return;
    }
    let value = PoolValue::with_owned_metadata_upper(pipeline, 0);
    match cache.trace.finish_creation(creation, value) {
        Ok(ready) => {
            let res = ready.resource.clone();
            drop(ready);
            state.publish(PreparationStatus::Ready(res));
        }
        Err(err) => state.publish(PreparationStatus::Failed(err.to_string())),
    }
}

#[cfg(target_arch = "wasm32")]
async fn compile_preparation_task(task: PreparationTask) {
    let PreparationTask {
        domain,
        cache,
        state,
        creation,
        spec,
    } = task;
    if !state.wanted() {
        drop(creation);
        state.publish(PreparationStatus::Unwanted);
        return;
    }
    let Some(domain) = domain.upgrade() else {
        drop(creation);
        state.publish(PreparationStatus::Failed(
            "Trace preparation device was released".into(),
        ));
        return;
    };
    let Some(cache) = cache.upgrade() else {
        drop(creation);
        state.publish(PreparationStatus::Failed(
            "Trace preparation cache was released".into(),
        ));
        return;
    };
    if !domain.budget().is_valid() {
        drop(creation);
        state.publish(PreparationStatus::Failed(
            "Trace preparation device is invalid".into(),
        ));
        return;
    }
    let device = domain.device();
    let trace_layout = create_trace_bind_group_layout(device);
    let trace_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("render.pathtrace.megakernel.pl"),
        bind_group_layouts: &[Some(&trace_layout)],
        immediate_size: 0,
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("render.pathtrace.integrator"),
        source: wgpu::ShaderSource::Wgsl(super::INTEGRATOR_SOURCE.into()),
    });
    let constants = spec.constants();
    let index = spec.key_index();
    log::debug!(
        target: "cell_pathtrace_pipeline",
        "CELL_PATHTRACE_PIPELINE {{\"event\":\"NativeCallBegin\",\"index\":{index},\"cache\":{},\"state\":{},\"domain\":{}}}",
        Arc::as_ptr(&cache) as usize,
        Arc::as_ptr(&state) as usize,
        domain.budget().generation(),
    );
    let result = device
        .create_compute_pipeline_async(&wgpu::ComputePipelineDescriptor {
            label: Some("render.pathtrace.megakernel"),
            layout: Some(&trace_pl),
            module: &shader,
            entry_point: Some("main_trace"),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants: &constants,
                ..Default::default()
            },
            cache: None,
        })
        .await;
    log::debug!(
        target: "cell_pathtrace_pipeline",
        "CELL_PATHTRACE_PIPELINE {{\"event\":\"NativeCallReturn\",\"result\":\"{}\",\"index\":{index},\"cache\":{},\"state\":{},\"domain\":{}}}",
        if result.is_ok() { "Ok" } else { "Err" },
        Arc::as_ptr(&cache) as usize,
        Arc::as_ptr(&state) as usize,
        domain.budget().generation(),
    );
    drop(shader);
    drop(trace_pl);
    match result {
        Ok(trace_pipeline) => {
            let (util_layout, clear_pipeline, pack_pipeline) = create_utility_pipelines(device);
            let _guard = cache.preparations.lock().unwrap_or_else(|e| e.into_inner());
            if !state.wanted() {
                drop(creation);
                state.publish(PreparationStatus::Unwanted);
                return;
            }
            let value = PoolValue::with_owned_metadata_upper(
                TracePipeline {
                    trace_layout,
                    trace_pipeline,
                    util_layout,
                    clear_pipeline,
                    pack_pipeline,
                },
                0,
            );
            match cache.trace.finish_creation(creation, value) {
                Ok(ready) => {
                    let res = ready.resource.clone();
                    drop(ready);
                    state.publish(PreparationStatus::Ready(res));
                }
                Err(err) => state.publish(PreparationStatus::Failed(err.to_string())),
            }
        }
        Err(err) => {
            let _guard = cache.preparations.lock().unwrap_or_else(|e| e.into_inner());
            drop(creation);
            state.publish(PreparationStatus::Failed(bounded_error(&err)));
        }
    }
}
