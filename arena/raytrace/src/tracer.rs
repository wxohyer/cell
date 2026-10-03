//! Window-independent, bounded GPU path tracing. Hosts own encoders, submission and polling.
use crate::{input::TraceCamera, prepare::PreparedScene};
use bytemuck::{Pod, Zeroable};
use render::core::{
    device_resources::DeviceResources,
    frame_resources::{FrameResourceBudget, GpuReadbackSignal},
    resource_budget::{
        ConsumerBudgetLimits, ConsumerKind, ConsumerLease, FramePins, PhysicalKey, ResourceClass,
        ResourceInfo, ResourceLease,
    },
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use wgpu::util::DeviceExt;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TraceSettings {
    pub seed: u32,
    pub max_bounces: u32,
    pub diffuse_bounces: u32,
    pub glossy_bounces: u32,
    pub roulette_start: u32,
    pub environment_rotation: f32,
    pub environment_intensity: f32,
    /// 0 beauty, 1 world shading normals, 2 scene-relative depth.
    pub debug_mode: u32,
}
impl Default for TraceSettings {
    fn default() -> Self {
        Self {
            seed: 1,
            max_bounces: 6,
            diffuse_bounces: 4,
            glossy_bounces: 4,
            roulette_start: 3,
            environment_rotation: 0.0,
            environment_intensity: 1.0,
            debug_mode: 0,
        }
    }
}
/// A linear pixel interval. Each invocation adds exactly one sample to its own pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceTile {
    pub start: u32,
    pub count: u32,
}

#[derive(Clone, Debug)]
pub struct TraceImage {
    pub width: u32,
    pub height: u32,
    /// Linear HDR averages, before exposure or display mapping.
    pub pixels: Vec<[f32; 4]>,
    pub samples: Vec<u32>,
    pub invalid_samples: u64,
    pub debug_mode: u32,
}
impl TraceImage {
    pub fn min_spp(&self) -> u32 {
        self.samples.iter().copied().min().unwrap_or(0)
    }
    pub fn mean_spp(&self) -> f64 {
        if self.samples.is_empty() {
            0.0
        } else {
            self.samples.iter().map(|v| *v as f64).sum::<f64>() / self.samples.len() as f64
        }
    }
    /// Same ACES fitted curve as resolve.wgsl, followed by sRGB encoding for PNG.
    pub fn tone_mapped_rgba8(&self, exposure: f32) -> Vec<u8> {
        let scale = 2.0f32.powf(exposure.clamp(-20.0, 20.0));
        let mut rgba = Vec::with_capacity(self.pixels.len() * 4);
        for p in &self.pixels {
            for value in &p[..3] {
                let x = (value * scale).max(0.0);
                let linear = if self.debug_mode == 0 {
                    ((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
                } else {
                    value.clamp(0.0, 1.0)
                };
                let encoded = if linear <= 0.0031308 {
                    12.92 * linear
                } else {
                    1.055 * linear.powf(1.0 / 2.4) - 0.055
                };
                rgba.push((encoded * 255.0 + 0.5) as u8);
            }
            rgba.push(255);
        }
        rgba
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Pixel {
    sum: [f32; 4],
    count: [u32; 4],
}

pub struct ReadbackTicket {
    buffer: wgpu::Buffer,
    result: Arc<Mutex<Option<Result<(), String>>>>,
    signal: Arc<GpuReadbackSignal>,
    _lease: ResourceLease,
    width: u32,
    height: u32,
    consumed: bool,
    pub generation: u64,
    epoch: u32,
    debug_mode: u32,
}
impl ReadbackTicket {
    pub fn signal(&self) -> Arc<GpuReadbackSignal> {
        self.signal.clone()
    }
    /// Never blocks; the caller/host must poll the device or process the browser event loop.
    pub fn poll(&mut self) -> Option<Result<TraceImage, String>> {
        if self.consumed {
            return None;
        }
        let result = self
            .result
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()?;
        self.consumed = true;
        if let Err(e) = result {
            return Some(Err(e));
        }
        let view = self.buffer.slice(..).get_mapped_range();
        let mut pixels = Vec::with_capacity((self.width * self.height) as usize);
        let mut samples = Vec::with_capacity(pixels.capacity());
        let mut invalid_samples = 0;
        for bytes in view.chunks_exact(std::mem::size_of::<Pixel>()) {
            let p = bytemuck::pod_read_unaligned::<Pixel>(bytes);
            let count = if p.count[1] == self.epoch {
                p.count[0]
            } else {
                0
            };
            let scale = if count > 0 { 1.0 / count as f32 } else { 0.0 };
            pixels.push([p.sum[0] * scale, p.sum[1] * scale, p.sum[2] * scale, 1.0]);
            samples.push(count);
            if p.count[1] == self.epoch {
                invalid_samples += p.count[2] as u64;
            }
        }
        drop(view);
        self.buffer.unmap();
        Some(Ok(TraceImage {
            width: self.width,
            height: self.height,
            pixels,
            samples,
            invalid_samples,
            debug_mode: self.debug_mode,
        }))
    }
}
struct MapGuard {
    result: Arc<Mutex<Option<Result<(), String>>>>,
    signal: Arc<GpuReadbackSignal>,
    finished: bool,
}
impl MapGuard {
    fn finish(mut self, result: Result<(), String>) {
        *self.result.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
        self.finished = true;
        self.signal.complete();
    }
}
impl Drop for MapGuard {
    fn drop(&mut self) {
        if !self.finished {
            *self.result.lock().unwrap_or_else(|e| e.into_inner()) = Some(Err(
                "Readback encoder was discarded before submission".into(),
            ));
            self.signal.complete();
        }
    }
}

static NEXT_RESOURCE: AtomicU64 = AtomicU64::new(1);
static NEXT_READBACK: AtomicU64 = AtomicU64::new(1);
fn lease(
    domain: &DeviceResources,
    consumer: &ConsumerLease,
    class: ResourceClass,
    bytes: u64,
) -> Result<ResourceLease, String> {
    let id = NEXT_RESOURCE.fetch_add(1, Ordering::Relaxed);
    let mut digest = [0; 32];
    digest[..8].copy_from_slice(&id.to_le_bytes());
    let mut representation = [0; 32];
    let tag = b"cell.arena.raytrace.v1";
    representation[..tag.len()].copy_from_slice(tag);
    domain
        .budget()
        .reserve(
            consumer,
            PhysicalKey {
                digest,
                representation,
            },
            ResourceInfo { class, bytes },
        )
        .and_then(|r| r.commit())
        .map_err(|e| e.to_string())
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TraceUniform {
    origin: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    forward: [f32; 4],
    image: [u32; 4],
    settings: [u32; 4],
    misc: [u32; 4],
    env: [u32; 4],
    environment: [f32; 4],
    state: [u32; 4],
    record_offsets: [u32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DisplayUniform {
    image: [u32; 4],
    display: [f32; 4],
    output: [u32; 4],
}
struct ManagedBuffer {
    buffer: wgpu::Buffer,
    lease: ResourceLease,
}
struct UploadReceipt {
    end: u64,
    state: Arc<std::sync::atomic::AtomicU8>,
}
struct UploadGuard(Arc<std::sync::atomic::AtomicU8>);
impl Drop for UploadGuard {
    fn drop(&mut self) {
        let _ = self
            .0
            .compare_exchange(0, 2, Ordering::Release, Ordering::Relaxed);
    }
}

/// Four storage bindings, no float atomics, texture arrays, ray queries or optional features.
pub struct PathTracer {
    domain: Arc<DeviceResources>,
    consumer: ConsumerLease,
    scene: Arc<PreparedScene>,
    scene_buffers: Vec<ManagedBuffer>,
    accumulation: ManagedBuffer,
    trace_pipeline: wgpu::ComputePipeline,
    trace_layout: wgpu::BindGroupLayout,
    resolve_shader: wgpu::ShaderModule,
    resolve_layout: wgpu::BindGroupLayout,
    resolve_pipeline: Option<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    width: u32,
    height: u32,
    epoch: u32,
    configuration: Option<(TraceCamera, TraceSettings)>,
    uploaded: u64,
    upload_total: u64,
    pending_upload: Option<UploadReceipt>,
}
impl PathTracer {
    pub fn new(
        domain: Arc<DeviceResources>,
        scene: Arc<PreparedScene>,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        let limits = domain.device().limits();
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err("Tracing dimensions must be 1–8192".into());
        }
        if limits.max_storage_buffers_per_shader_stage < 4
            || limits.max_compute_invocations_per_workgroup < 64
            || limits.max_compute_workgroup_size_x < 64
        {
            return Err(
                "Device does not support the baseline compute tracing bindings/workgroup".into(),
            );
        }
        let pixel_bytes = (width as u64)
            .checked_mul(height as u64)
            .and_then(|v| v.checked_mul(32))
            .ok_or("Image size overflow")?;
        if pixel_bytes > limits.max_storage_buffer_binding_size as u64 {
            return Err(
                "Accumulation exceeds device storage binding limit; reduce resolution".into(),
            );
        }
        let consumer = domain
            .budget()
            .register_consumer(
                ConsumerKind::Other,
                ConsumerBudgetLimits {
                    max_working_set_bytes: 512 * 1024 * 1024,
                    max_resources: 256,
                },
            )
            .map_err(|e| e.to_string())?;
        let mut scene_buffers = Vec::new();
        let mut upload_total = 0;
        for i in 0..3 {
            let bytes = scene_bytes(&scene, i);
            let size = bytes.len().max([288, 16, 16][i]) as u64;
            if size > limits.max_storage_buffer_binding_size as u64 || size > limits.max_buffer_size
            {
                return Err(format!("Scene buffer {i} exceeds device limits"));
            }
            upload_total += bytes.len() as u64;
            scene_buffers.push(allocate_buffer(
                &domain,
                &consumer,
                size,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                ResourceClass::Geometry,
                "raytrace scene",
            )?);
        }
        let accumulation = allocate_buffer(
            &domain,
            &consumer,
            pixel_bytes,
            wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            ResourceClass::ViewTarget,
            "raytrace HDR accumulation",
        )?;
        let device = domain.device();
        let mut bindings = vec![buffer_layout(
            0,
            wgpu::ShaderStages::COMPUTE,
            wgpu::BufferBindingType::Uniform,
        )];
        for i in 1..=4 {
            bindings.push(buffer_layout(
                i,
                wgpu::ShaderStages::COMPUTE,
                wgpu::BufferBindingType::Storage { read_only: i != 4 },
            ));
        }
        let trace_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("raytrace trace layout"),
            entries: &bindings,
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("raytrace trace pipeline layout"),
            bind_group_layouts: &[Some(&trace_layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("raytrace integrator"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/trace.wgsl").into()),
        });
        let trace_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("raytrace trace"),
            layout: Some(&layout),
            module: &shader,
            entry_point: Some("trace_main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let resolve_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("raytrace display"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/resolve.wgsl").into()),
        });
        let resolve_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
        Ok(Self {
            domain,
            consumer,
            scene,
            scene_buffers,
            accumulation,
            trace_pipeline,
            trace_layout,
            resolve_shader,
            resolve_layout,
            resolve_pipeline: None,
            width,
            height,
            epoch: 1,
            configuration: None,
            uploaded: 0,
            upload_total,
            pending_upload: None,
        })
    }
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
    pub fn epoch(&self) -> u32 {
        self.epoch
    }
    /// Invalidates pixels lazily in the shader. A dropped encoder cannot lose a required clear.
    pub fn reset(&mut self) {
        self.epoch = self.epoch.checked_add(1).expect("raytrace epoch exhausted");
        self.configuration = None;
    }
    pub fn preparation_progress(&self) -> (u64, u64) {
        (self.uploaded, self.upload_total)
    }
    pub fn device_resources(&self) -> &Arc<DeviceResources> {
        &self.domain
    }
    fn pin(&self, pins: &mut FramePins) -> Result<(), String> {
        if !pins.belongs_to(self.domain.budget()) {
            return Err("Raytrace frame belongs to another device".into());
        }
        for b in &self.scene_buffers {
            pins.retain_resource(&b.lease).map_err(|e| e.to_string())?;
        }
        pins.retain_resource(&self.accumulation.lease)
            .map_err(|e| e.to_string())
    }
    fn advance_upload(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
    ) -> Result<bool, String> {
        if let Some(receipt) = &self.pending_upload {
            match receipt.state.load(Ordering::Acquire) {
                0 => return Ok(false),
                1 => self.uploaded = receipt.end,
                _ => {}
            }
            self.pending_upload = None;
        }
        if self.uploaded == self.upload_total {
            return Ok(true);
        }
        let mut allowed = budget
            .upload_remaining()
            .min(budget.cpu_prepare_remaining())
            .min(4 * 1024 * 1024)
            & !3;
        if allowed == 0 {
            return Ok(false);
        }
        let mut offset = self.uploaded;
        let mut base = 0;
        for i in 0..3 {
            let source = scene_bytes(&self.scene, i);
            let size = source.len() as u64;
            if offset < base + size && allowed > 0 {
                let local = offset.saturating_sub(base);
                let count = (size - local).min(allowed) & !3;
                if count == 0 {
                    break;
                }
                budget
                    .reserve_dynamic_upload(count)
                    .map_err(|e| e.to_string())?;
                budget
                    .report_cpu_prepared(count)
                    .map_err(|e| e.to_string())?;
                let staging_lease =
                    lease(&self.domain, &self.consumer, ResourceClass::Upload, count)?;
                let staging =
                    self.domain
                        .device()
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("raytrace upload chunk"),
                            contents: &source[local as usize..(local + count) as usize],
                            usage: wgpu::BufferUsages::COPY_SRC,
                        });
                pins.retain_resource(&staging_lease)
                    .map_err(|e| e.to_string())?;
                encoder.copy_buffer_to_buffer(
                    &staging,
                    0,
                    &self.scene_buffers[i].buffer,
                    local,
                    count,
                );
                offset += count;
                allowed -= count;
            }
            base += size;
        }
        if offset > self.uploaded {
            let state = Arc::new(std::sync::atomic::AtomicU8::new(0));
            let guard = UploadGuard(state.clone());
            encoder.on_submitted_work_done(move || {
                guard.0.store(1, Ordering::Release);
            });
            self.pending_upload = Some(UploadReceipt { end: offset, state });
        }
        Ok(false)
    }
    /// Returns false when only upload preparation progressed. Hosts do not advance the tile then.
    pub fn encode_batch(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
        camera: TraceCamera,
        settings: TraceSettings,
        tile: TraceTile,
    ) -> Result<bool, String> {
        self.pin(pins)?;
        if !self.advance_upload(encoder, pins, budget)? {
            return Ok(false);
        }
        if tile.count == 0
            || tile.start >= self.width * self.height
            || tile.count > self.width * self.height - tile.start
            || tile.count > 1_048_576
        {
            return Err("Invalid or oversized trace tile".into());
        }
        if tile.count.div_ceil(64)
            > self
                .domain
                .device()
                .limits()
                .max_compute_workgroups_per_dimension
        {
            return Err("Trace tile exceeds dispatch limit".into());
        }
        if settings.max_bounces == 0
            || settings.max_bounces > 32
            || settings.diffuse_bounces > 32
            || settings.glossy_bounces > 32
            || settings.roulette_start > 32
            || !settings.environment_rotation.is_finite()
            || !settings.environment_intensity.is_finite()
            || settings.environment_intensity < 0.0
            || settings.debug_mode > 2
        {
            return Err("Invalid tracing settings".into());
        }
        if self.configuration != Some((camera, settings)) {
            if self.configuration.is_some() {
                self.reset();
            }
            self.configuration = Some((camera, settings));
        }
        let forward =
            unit(sub(camera.target, camera.position)).ok_or("Camera target coincides with eye")?;
        let right =
            unit(cross(forward, camera.up)).ok_or("Camera up is parallel to view direction")?;
        let up = cross(right, forward);
        if !(1.0..179.0).contains(&camera.fov_y)
            || !camera
                .position
                .into_iter()
                .chain(camera.target)
                .chain(camera.up)
                .all(f32::is_finite)
        {
            return Err("Invalid camera".into());
        }
        let tan = (camera.fov_y.to_radians() * 0.5).tan();
        let aspect = self.width as f32 / self.height as f32;
        let rot = self.scene.env_rotation + settings.environment_rotation;
        let extent = self
            .scene
            .bounds_max
            .iter()
            .zip(self.scene.bounds_min)
            .map(|(a, b)| (a - b).abs())
            .fold(0f32, f32::max);
        let uniform = TraceUniform {
            origin: [
                camera.position[0],
                camera.position[1],
                camera.position[2],
                0.,
            ],
            right: [
                right[0] * tan * aspect,
                right[1] * tan * aspect,
                right[2] * tan * aspect,
                0.,
            ],
            up: [up[0] * tan, up[1] * tan, up[2] * tan, 0.],
            forward: [forward[0], forward[1], forward[2], extent.max(1e-6)],
            image: [self.width, self.height, tile.start, tile.count],
            settings: [
                settings.seed,
                settings.max_bounces,
                settings.diffuse_bounces,
                settings.glossy_bounces,
            ],
            misc: [
                settings.roulette_start,
                self.scene.tlas_root,
                self.scene.lights.len() as u32,
                self.scene.instances.len() as u32,
            ],
            env: [
                self.scene.env_offset,
                self.scene.env_width,
                self.scene.env_height,
                self.scene.texels.len() as u32,
            ],
            environment: [
                rot.cos(),
                rot.sin(),
                self.scene.env_intensity * settings.environment_intensity,
                // Scene-relative floor; a fixed metre epsilon would erase valid tiny scenes.
                (extent * 1e-6).max(1e-20),
            ],
            state: [
                self.epoch,
                self.scene
                    .lights
                    .iter()
                    .position(|light| light.meta[0] == 4)
                    .unwrap_or(self.scene.lights.len()) as u32,
                settings.debug_mode,
                0,
            ],
            record_offsets: self.scene.record_offsets,
        };
        if budget.upload_remaining() < std::mem::size_of::<TraceUniform>() as u64 {
            return Ok(false);
        }
        let uniform = self.uniform(bytemuck::bytes_of(&uniform), pins, budget)?;
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }];
        for (i, b) in self.scene_buffers.iter().enumerate() {
            entries.push(wgpu::BindGroupEntry {
                binding: i as u32 + 1,
                resource: b.buffer.as_entire_binding(),
            });
        }
        entries.push(wgpu::BindGroupEntry {
            binding: 4,
            resource: self.accumulation.buffer.as_entire_binding(),
        });
        let group = self
            .domain
            .device()
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("raytrace dispatch"),
                layout: &self.trace_layout,
                entries: &entries,
            });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("raytrace tile"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.trace_pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(tile.count.div_ceil(64), 1, 1);
        Ok(true)
    }
    fn uniform(
        &self,
        bytes: &[u8],
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
    ) -> Result<wgpu::Buffer, String> {
        budget
            .reserve_dynamic_upload(bytes.len() as u64)
            .map_err(|e| e.to_string())?;
        let allocation = lease(
            &self.domain,
            &self.consumer,
            ResourceClass::Upload,
            bytes.len() as u64,
        )?;
        let buffer = self
            .domain
            .device()
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("raytrace immutable frame parameters"),
                contents: bytes,
                usage: wgpu::BufferUsages::UNIFORM,
            });
        pins.retain_resource(&allocation)
            .map_err(|e| e.to_string())?;
        Ok(buffer)
    }
    /// Resolves to a host-provided display target; no queue submission or surface access.
    pub fn encode_resolve(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        output_size: (u32, u32),
        exposure: f32,
    ) -> Result<(), String> {
        if !exposure.is_finite() {
            return Err("Exposure must be finite".into());
        }
        if output_size.0 == 0 || output_size.1 == 0 {
            return Err("Display target dimensions must be nonzero".into());
        }
        self.pin(pins)?;
        let device = self.domain.device();
        if self.resolve_pipeline.as_ref().is_none_or(|p| p.0 != format) {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("raytrace resolve pipeline layout"),
                bind_group_layouts: &[Some(&self.resolve_layout)],
                immediate_size: 0,
            });
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("raytrace resolve"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &self.resolve_shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.resolve_shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            });
            self.resolve_pipeline = Some((format, pipeline));
        }
        let params = DisplayUniform {
            image: [self.width, self.height, self.epoch, 0],
            display: [
                2f32.powf(exposure.clamp(-20., 20.)),
                self.configuration.map_or(0, |(_, s)| s.debug_mode) as f32,
                0.,
                0.,
            ],
            output: [output_size.0, output_size.1, 0, 0],
        };
        let uniform = self.uniform(bytemuck::bytes_of(&params), pins, budget)?;
        let group = self
            .domain
            .device()
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("raytrace resolve bindings"),
                layout: &self.resolve_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: self.accumulation.buffer.as_entire_binding(),
                    },
                ],
            });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("raytrace display"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.resolve_pipeline.as_ref().unwrap().1);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
        Ok(())
    }
    pub fn encode_readback(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
    ) -> Result<ReadbackTicket, String> {
        self.pin(pins)?;
        let size = self.width as u64 * self.height as u64 * 32;
        let buffer = allocate_buffer(
            &self.domain,
            &self.consumer,
            size,
            wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            ResourceClass::Readback,
            "raytrace readback",
        )?;
        pins.retain_resource(&buffer.lease)
            .map_err(|e| e.to_string())?;
        let result = Arc::new(Mutex::new(None));
        let signal = GpuReadbackSignal::new();
        budget
            .register_readback(signal.clone())
            .map_err(|e| e.to_string())?;
        encoder.copy_buffer_to_buffer(&self.accumulation.buffer, 0, &buffer.buffer, 0, size);
        let guard = MapGuard {
            result: result.clone(),
            signal: signal.clone(),
            finished: false,
        };
        encoder.map_buffer_on_submit(&buffer.buffer, wgpu::MapMode::Read, .., move |r| {
            guard.finish(r.map_err(|e| e.to_string()))
        });
        Ok(ReadbackTicket {
            buffer: buffer.buffer,
            result,
            signal,
            _lease: buffer.lease,
            width: self.width,
            height: self.height,
            consumed: false,
            generation: NEXT_READBACK.fetch_add(1, Ordering::Relaxed),
            epoch: self.epoch,
            debug_mode: self.configuration.map_or(0, |(_, s)| s.debug_mode),
        })
    }
}
fn scene_bytes(scene: &PreparedScene, index: usize) -> &[u8] {
    match index {
        0 => bytemuck::cast_slice(&scene.triangles),
        1 => bytemuck::cast_slice(&scene.records),
        _ => bytemuck::cast_slice(&scene.texels),
    }
}
fn allocate_buffer(
    domain: &DeviceResources,
    consumer: &ConsumerLease,
    size: u64,
    usage: wgpu::BufferUsages,
    class: ResourceClass,
    label: &str,
) -> Result<ManagedBuffer, String> {
    if size > domain.device().limits().max_buffer_size {
        return Err("GPU buffer exceeds device limit".into());
    }
    let allocation = lease(domain, consumer, class, size)?;
    let buffer = domain.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage,
        mapped_at_creation: false,
    });
    Ok(ManagedBuffer {
        buffer,
        lease: allocation,
    })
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
fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (l.is_finite() && l > 1e-10).then(|| v.map(|x| x / l))
}
