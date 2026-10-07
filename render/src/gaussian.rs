//! Anisotropic Gaussian splats composed into a host-owned linear scene render pass.
//! Hosts call `prepare` only when the frozen cloud/camera changes. No device creation or submission.
mod auxiliary;
mod streamed;
pub use auxiliary::GaussianAuxiliaryStats;
use auxiliary::{GaussianAuxiliary, LegacyProgram, PreparedAuxiliary, Signature};
pub use streamed::GaussianResourceStatus;

use crate::core::resource_budget::{DeviceBudget, Reservation};
use crate::core::{
    device_resources::DeviceResources,
    resource_budget::{
        ConsumerLease, FramePins, PhysicalKey, ResourceBudgetError, ResourceClass, ResourceInfo,
        ResourceLease,
    },
    shared_gpu_pool::{SharedGpuPool, SharedGpuPoolStats, SharedGpuResource},
};
use cell_3d::gaussian::{GaussianCloud, MAX_GAUSSIANS};
use std::collections::BTreeMap;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use wgpu::util::DeviceExt;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GaussianCamera {
    /// Column-major, WebGPU depth 0..1, operating on origin-relative positions.
    pub view_projection: [[f32; 4]; 4],
    pub origin: [f64; 3],
    /// Eye relative to origin; forward is a world-space unit direction.
    pub eye: [f32; 3],
    pub forward: [f32; 3],
    pub viewport: [u32; 2],
}
#[derive(Debug, thiserror::Error)]
pub enum GaussianRenderError {
    #[error("Gaussian camera or relative coordinate is non-finite or invalid")]
    InvalidCamera,
    #[error("Gaussian GPU buffer exceeds device or 500000-splat budget")]
    Budget,
    #[error(transparent)]
    Resources(#[from] ResourceBudgetError),
    #[error(transparent)]
    Upload(#[from] crate::core::upload_scheduler::UploadError),
    #[error(transparent)]
    Frame(#[from] crate::core::frame_resources::FrameResourceError),
    #[error("Gaussian CPU preparation needs a {required}-byte step, frame limit is {limit}")]
    CpuBudgetTooSmall { required: u64, limit: u64 },
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    view_projection: [[f32; 4]; 4],
    viewport: [f32; 4],
    eye_degree: [f32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Instance {
    center_opacity: [f32; 4],
    covariance_a: [f32; 4],
    covariance_b: [f32; 4],
    color: [f32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SourceSplat {
    covariance_a: [f32; 4],
    covariance_b: [f32; 4],
    sh: [[f32; 4]; 16],
}
// Relative positions remain a view-dependent CPU projection: doing the f64-origin subtraction
// before one f32 cast preserves subunit precision even far from the cloud's first point.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SortedSplat {
    center: [f32; 3],
    index: u32,
}
struct GaussianGpuSource {
    buffer: wgpu::Buffer,
}
type SourcePool = SharedGpuPool<GaussianGpuSource>;
/// Immutable view preparation. Retaining this Arc keeps an earlier encoded frame independent
/// from subsequent camera/cloud preparations. Pin it into every submitted frame that uses it.
pub struct PreparedGaussian {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    instances: wgpu::Buffer,
    _uniform: wgpu::Buffer,
    _source: Option<Arc<SharedGpuResource<GaussianGpuSource>>>,
    auxiliary: Option<PreparedAuxiliary>,
    count: u32,
    bytes: u64,
    instance_offset: u64,
    camera: GaussianCamera,
    leases: Vec<ResourceLease>,
}
impl PreparedGaussian {
    pub fn camera(&self) -> GaussianCamera {
        self.camera
    }
    pub fn uses_shared_source(&self) -> bool {
        self._source.is_some()
    }
    pub fn pin_frame(&self, pins: &mut FramePins) -> Result<(), GaussianRenderError> {
        for lease in &self.leases {
            pins.retain_resource(lease)?;
        }
        if let Some(auxiliary) = &self.auxiliary {
            auxiliary.pin_frame(pins)?;
        }
        Ok(())
    }
    pub fn encode_in_linear_pass(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(
            0,
            self.instances
                .slice(self.instance_offset..self.instance_offset + self.bytes),
        );
        pass.draw(0..6, 0..self.count);
    }
}
type ManagedGaussian = (
    Arc<DeviceResources>,
    ConsumerLease,
    Arc<SourcePool>,
    Arc<GaussianAuxiliary>,
);
type ManagedGaussianRef<'a> = (
    &'a Arc<DeviceResources>,
    &'a ConsumerLease,
    &'a Arc<SourcePool>,
    &'a Arc<GaussianAuxiliary>,
);

pub struct GaussianRenderer {
    legacy: Option<LegacyProgram>,
    current: Option<Arc<PreparedGaussian>>,
    managed: Option<ManagedGaussian>,
    storage: bool,
    formats: (wgpu::TextureFormat, Option<wgpu::TextureFormat>),
    streamed: Option<streamed::Pending>,
    streamed_latest: Option<(Arc<GaussianCloud>, GaussianCamera)>,
    streamed_status: GaussianResourceStatus,
    current_fingerprint: Option<[u8; 32]>,
}
impl GaussianRenderer {
    pub fn new(
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        depth_format: Option<wgpu::TextureFormat>,
    ) -> Self {
        Self {
            legacy: Some(auxiliary::legacy(
                device,
                Signature {
                    storage: false,
                    color: color_format,
                    depth: depth_format,
                },
            )),
            current: None,
            managed: None,
            storage: false,
            formats: (color_format, depth_format),
            streamed: None,
            streamed_latest: None,
            streamed_status: Default::default(),
            current_fingerprint: None,
        }
    }
    /// Managed views share immutable Gaussian source buffers in this exact device domain.
    /// Devices without vertex storage, or clouds larger than one storage binding, use the
    /// budgeted private-instance fallback. Inspect PreparedGaussian::uses_shared_source.
    pub fn with_consumer(
        domain: Arc<DeviceResources>,
        color_format: wgpu::TextureFormat,
        depth_format: Option<wgpu::TextureFormat>,
        consumer: ConsumerLease,
    ) -> Result<Self, GaussianRenderError> {
        if !domain.budget().owns_consumer(&consumer) {
            return Err(ResourceBudgetError::WrongDomain.into());
        }
        if !consumer.is_valid() {
            return Err(ResourceBudgetError::DeviceLost.into());
        }
        let storage = domain
            .device()
            .limits()
            .max_storage_buffers_per_shader_stage
            > 0;
        let pool = domain.shared(|| SourcePool::new(domain.budget().clone()));
        let auxiliary = domain.shared(|| GaussianAuxiliary::new(domain.budget().clone()));
        Ok(Self {
            legacy: None,
            current: None,
            managed: Some((domain, consumer, pool, auxiliary)),
            storage,
            formats: (color_format, depth_format),
            streamed: None,
            streamed_latest: None,
            streamed_status: Default::default(),
            current_fingerprint: None,
        })
    }
    pub fn shared_auxiliary_stats(&self) -> Option<GaussianAuxiliaryStats> {
        self.managed
            .as_ref()
            .map(|(_, _, _, auxiliary)| auxiliary.stats())
    }
    pub fn uses_shared_source(&self) -> bool {
        self.current
            .as_ref()
            .map_or(self.storage, |v| v.uses_shared_source())
    }
    pub fn shared_source_stats(&self) -> Option<SharedGpuPoolStats> {
        self.managed.as_ref().map(|(_, _, pool, _)| pool.stats())
    }
    pub fn prepared(&self) -> Option<Arc<PreparedGaussian>> {
        self.current.clone()
    }
    pub fn pin_frame(&self, pins: &mut FramePins) -> Result<(), GaussianRenderError> {
        if let Some(current) = &self.current {
            current.pin_frame(pins)?;
        }
        Ok(())
    }
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        _queue: &wgpu::Queue,
        cloud: &GaussianCloud,
        camera: GaussianCamera,
    ) -> Result<(), GaussianRenderError> {
        if self.managed.is_some() {
            return self.prepare_managed(cloud, camera);
        }
        let prepared = self.prepare_view(device, cloud, camera, None)?;
        self.cancel_streamed();
        self.current_fingerprint = Some(cloud.fingerprint());
        self.current = Some(Arc::new(prepared));
        Ok(())
    }
    /// Validate and admit the complete candidate before allocating frozen buffers. Failures
    /// preserve the current view; callers may retain older prepared views for in-flight frames.
    /// Mapped-at-creation initialization performs no Queue writes and needs no upload submit.
    pub fn prepare_managed(
        &mut self,
        cloud: &GaussianCloud,
        camera: GaussianCamera,
    ) -> Result<(), GaussianRenderError> {
        validate_camera(camera)?;
        let (domain, consumer, pool, auxiliary) = self
            .managed
            .as_ref()
            .ok_or(ResourceBudgetError::WrongDomain)?;
        let _transaction = domain.allocation_transaction();
        let prepared = self.prepare_view(
            domain.device(),
            cloud,
            camera,
            Some((domain, consumer, pool, auxiliary)),
        )?;
        drop(_transaction);
        self.cancel_streamed();
        self.current_fingerprint = Some(cloud.fingerprint());
        self.current = Some(Arc::new(prepared));
        Ok(())
    }
    fn prepare_view(
        &self,
        device: &wgpu::Device,
        cloud: &GaussianCloud,
        camera: GaussianCamera,
        managed: Option<ManagedGaussianRef<'_>>,
    ) -> Result<PreparedGaussian, GaussianRenderError> {
        validate_camera(camera)?;
        let storage = self.storage
            && cloud.len() as u64 * std::mem::size_of::<SourceSplat>() as u64
                <= device
                    .limits()
                    .max_storage_buffer_binding_size
                    .min(device.limits().max_buffer_size);
        let signature = Signature {
            storage,
            color: self.formats.0,
            depth: self.formats.1,
        };
        let order = ordered_indices(cloud, camera)?;
        let instances: Vec<u8> = if storage {
            bytemuck::cast_slice(
                &order
                    .iter()
                    .map(|(i, _, center)| SortedSplat {
                        center: *center,
                        index: *i as u32,
                    })
                    .collect::<Vec<_>>(),
            )
            .to_vec()
        } else {
            bytemuck::cast_slice(&ordered_instances(cloud, camera)?).to_vec()
        };
        let bytes = instances.len().max(4) as u64;
        let source_bytes = cloud.len() as u64 * std::mem::size_of::<SourceSplat>() as u64;
        if cloud.len() > MAX_GAUSSIANS
            || bytes > device.limits().max_buffer_size
            || (storage
                && (source_bytes > device.limits().max_buffer_size
                    || source_bytes > device.limits().max_storage_buffer_binding_size))
        {
            return Err(GaussianRenderError::Budget);
        }
        let mut source_reservation = None;
        let mut view_reservation = None;
        let mut auxiliary_reservations = BTreeMap::new();
        let _auxiliary_candidates = managed.map(|(_, _, _, a)| a.candidates(signature));
        // Do not evict a requested resident source during aggregate candidate preflight.
        let _candidate = managed.and_then(|(_, _, pool, _)| pool.peek(source_key(cloud)));
        if let Some((domain, consumer, pool, auxiliary)) = managed {
            let view_key = view_key();
            let mut requests = signature.requests();
            requests.insert(
                view_key,
                ResourceInfo {
                    class: ResourceClass::Gaussian,
                    bytes: bytes + std::mem::size_of::<Uniform>() as u64,
                },
            );
            if storage {
                requests.insert(
                    source_key(cloud),
                    ResourceInfo {
                        class: ResourceClass::Gaussian,
                        bytes: source_bytes,
                    },
                );
            }
            let mut reserved =
                reserve_candidate(domain.budget(), consumer, pool, auxiliary, &requests)?;
            view_reservation = reserved.remove(&view_key);
            if storage {
                source_reservation = reserved.remove(&source_key(cloud));
            }
            auxiliary_reservations = reserved;
        }
        let prepared_auxiliary = if let Some((_, _, _, auxiliary)) = managed {
            Some(auxiliary.acquire(device, signature, auxiliary_reservations)?)
        } else {
            None
        };
        let mut leases = Vec::new();
        let source =
            if let (Some(reservation), Some((_, _, pool, _))) = (source_reservation, managed) {
                let acquired = pool.acquire_reserved(reservation, || {
                    let values: Vec<_> = cloud
                        .splats()
                        .iter()
                        .map(|s| {
                            let c = s.covariance();
                            SourceSplat {
                                covariance_a: [c[0], c[1], c[2], c[3]],
                                covariance_b: [c[4], c[5], s.opacity, 0.],
                                sh: s.sh.map(|v| [v[0], v[1], v[2], 0.]),
                            }
                        })
                        .collect();
                    Ok::<_, GaussianRenderError>(GaussianGpuSource {
                        buffer: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("gaussian.shared.source"),
                            contents: bytemuck::cast_slice(&values),
                            usage: wgpu::BufferUsages::STORAGE,
                        }),
                    })
                })?;
                leases.push(acquired.lease);
                Some(acquired.resource)
            } else {
                None
            };
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("gaussian.frozen.camera"),
            usage: wgpu::BufferUsages::UNIFORM,
            contents: bytemuck::bytes_of(&Uniform {
                view_projection: camera.view_projection,
                viewport: [camera.viewport[0] as f32, camera.viewport[1] as f32, 0., 0.],
                eye_degree: [
                    camera.eye[0],
                    camera.eye[1],
                    camera.eye[2],
                    cloud.sh_degree() as f32,
                ],
            }),
        });
        let instances = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("gaussian.frozen.order"),
            usage: wgpu::BufferUsages::VERTEX,
            contents: if instances.is_empty() {
                &[0; 4]
            } else {
                &instances
            },
        });
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }];
        if let Some(source) = &source {
            entries.push(wgpu::BindGroupEntry {
                binding: 1,
                resource: source.buffer.as_entire_binding(),
            });
        }
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gaussian.frozen.bind"),
            layout: if let Some(aux) = &prepared_auxiliary {
                &aux.binding.0
            } else {
                &self.legacy.as_ref().expect("legacy program").layout
            },
            entries: &entries,
        });
        // Own allocations before attempting commit so failure drops GPU handles before reservation.
        let mut result = PreparedGaussian {
            pipeline: if let Some(aux) = &prepared_auxiliary {
                aux.pipeline.0.clone()
            } else {
                self.legacy
                    .as_ref()
                    .expect("legacy program")
                    .pipeline
                    .clone()
            },
            bind_group,
            instances,
            _uniform: uniform,
            _source: source,
            auxiliary: prepared_auxiliary,
            count: order.len() as u32,
            bytes,
            instance_offset: 0,
            camera,
            leases,
        };
        if let Some(reservation) = &mut view_reservation {
            match reservation.try_commit() {
                Ok(lease) => result.leases.push(lease),
                Err(error) => {
                    drop(result);
                    return Err(error.into());
                }
            }
        }
        Ok(result)
    }
    pub fn encode_in_linear_pass(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(current) = &self.current {
            current.encode_in_linear_pass(pass);
        }
    }
    pub fn visible_count(&self) -> u32 {
        self.current.as_ref().map_or(0, |v| v.count)
    }
    pub fn instance_bytes(&self) -> u64 {
        self.current.as_ref().map_or(0, |v| v.bytes)
    }
}
fn reserve_candidate(
    budget: &DeviceBudget,
    consumer: &ConsumerLease,
    pool: &SourcePool,
    auxiliary: &GaussianAuxiliary,
    requests: &BTreeMap<PhysicalKey, ResourceInfo>,
) -> Result<BTreeMap<PhysicalKey, Reservation>, GaussianRenderError> {
    use crate::core::resource_budget::AllocationState;
    let attempt = || -> Result<BTreeMap<PhysicalKey, Reservation>, ResourceBudgetError> {
        let mut pending = BTreeMap::new();
        for (&key, &info) in requests {
            let reservation = budget.reserve(consumer, key, info)?;
            if reservation.allocation_state()? == AllocationState::Waiting {
                return Err(ResourceBudgetError::Busy);
            }
            pending.insert(key, reservation);
        }
        Ok(pending)
    };
    match attempt() {
        Ok(value) => return Ok(value),
        Err(error) => {
            if !matches!(
                error,
                ResourceBudgetError::DeviceBudgetExceeded | ResourceBudgetError::LimitExceeded(_)
            ) {
                return Err(error.into());
            }
            let stats = budget.stats();
            let logical = consumer.stats();
            let extra_logical = requests
                .iter()
                .filter(|(key, _)| !consumer.contains_resource(**key))
                .try_fold(0u64, |n, (_, i)| {
                    n.checked_add(i.bytes).ok_or(ResourceBudgetError::Overflow)
                })?;
            let extra_logical_count = requests
                .keys()
                .filter(|key| !consumer.contains_resource(**key))
                .count();
            if logical
                .working_set_bytes
                .checked_add(extra_logical)
                .is_none_or(|n| n > consumer.limits().max_working_set_bytes)
                || logical.resources.saturating_add(extra_logical_count)
                    > consumer.limits().max_resources
            {
                return Err(ResourceBudgetError::ConsumerBudgetExceeded.into());
            }
            let extra_physical = requests
                .iter()
                .filter(|(key, _)| budget.resource_info(**key).is_none())
                .try_fold(0u64, |n, (_, i)| {
                    n.checked_add(i.bytes).ok_or(ResourceBudgetError::Overflow)
                })?;
            let extra_physical_count = requests
                .keys()
                .filter(|key| budget.resource_info(**key).is_none())
                .count();
            let reclaim = pool.reclaimable_bytes();
            let reclaim_count = pool.reclaimable_entries() + auxiliary.reclaimable_entries();
            if stats
                .physical_bytes
                .saturating_sub(reclaim)
                .checked_add(extra_physical)
                .is_none_or(|n| n > budget.limits().max_physical_bytes)
                || stats
                    .physical_resources
                    .saturating_sub(reclaim_count)
                    .saturating_add(extra_physical_count)
                    > budget.limits().max_resources
                || reclaim_count == 0
            {
                return Err(error.into());
            }
            pool.clear_unused();
            auxiliary.clear_unused();
        }
    }
    attempt().map_err(Into::into)
}

fn source_key(cloud: &GaussianCloud) -> PhysicalKey {
    let mut representation = [0; 32];
    representation[..26].copy_from_slice(b"cell.gaussian.storage.v1__");
    PhysicalKey {
        digest: cloud.fingerprint(),
        representation,
    }
}
fn view_key() -> PhysicalKey {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let mut digest = [0; 32];
    digest[..8].copy_from_slice(
        &NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_add(1))
            .expect("Gaussian view identity exhausted")
            .to_le_bytes(),
    );
    let mut representation = [0; 32];
    representation[..22].copy_from_slice(b"cell.gaussian.view.v1_");
    PhysicalKey {
        digest,
        representation,
    }
}
fn validate_camera(camera: GaussianCamera) -> Result<(), GaussianRenderError> {
    let norm = camera.forward.iter().map(|v| v * v).sum::<f32>();
    if !camera
        .view_projection
        .iter()
        .flatten()
        .chain(camera.eye.iter())
        .chain(camera.forward.iter())
        .all(|v| v.is_finite())
        || !camera.origin.iter().all(|v| v.is_finite())
        || (norm - 1.).abs() > 1e-4
        || camera.viewport.contains(&0)
        || camera.viewport.iter().any(|v| *v > 8192)
    {
        return Err(GaussianRenderError::InvalidCamera);
    }
    Ok(())
}
fn ordered_indices(
    cloud: &GaussianCloud,
    camera: GaussianCamera,
) -> Result<Vec<(usize, f32, [f32; 3])>, GaussianRenderError> {
    let mut order = Vec::with_capacity(cloud.len());
    for (index, splat) in cloud.splats().iter().enumerate() {
        let position: [f32; 3] =
            std::array::from_fn(|i| (splat.position[i] as f64 - camera.origin[i]) as f32);
        if !position.iter().all(|v| v.is_finite() && v.abs() <= 1e15) {
            return Err(GaussianRenderError::InvalidCamera);
        }
        let depth = (0..3)
            .map(|i| (position[i] - camera.eye[i]) * camera.forward[i])
            .sum::<f32>();
        if depth > 0. && splat.opacity >= 1. / 255. {
            order.push((index, depth, position));
        }
    }
    order.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    Ok(order)
}
fn ordered_instances(
    cloud: &GaussianCloud,
    camera: GaussianCamera,
) -> Result<Vec<Instance>, GaussianRenderError> {
    let order = ordered_indices(cloud, camera)?;
    Ok(order
        .into_iter()
        .map(|(index, _, position)| {
            let splat = &cloud.splats()[index];
            let delta: [f32; 3] = std::array::from_fn(|i| position[i] - camera.eye[i]);
            let length = delta.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-12);
            let rgb = splat
                .color(cloud.sh_degree(), delta.map(|v| v / length))
                .map(srgb_to_linear);
            let cov = splat.covariance();
            Instance {
                center_opacity: [position[0], position[1], position[2], splat.opacity],
                covariance_a: [cov[0], cov[1], cov[2], cov[3]],
                covariance_b: [cov[4], cov[5], 0., 0.],
                color: [rgb[0], rgb[1], rgb[2], 1.],
            }
        })
        .collect())
}
fn srgb_to_linear(value: f32) -> f32 {
    let v = value.clamp(0., 1.);
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::gaussian::{GaussianSplat, SH_DC};
    fn point(z: f32, rgb: [f32; 3]) -> GaussianSplat {
        let mut sh = [[0.; 3]; 16];
        sh[0] = rgb.map(|v| (v - 0.5) / SH_DC);
        GaussianSplat {
            position: [0., 0., z],
            scale: [0.15, 0.04, 0.03],
            rotation_wxyz: [1., 0., 0., 0.],
            opacity: 0.8,
            sh,
        }
    }
    fn camera() -> GaussianCamera {
        GaussianCamera {
            view_projection: [
                [1., 0., 0., 0.],
                [0., 1., 0., 0.],
                [0., 0., 1., 0.],
                [0., 0., 0., 1.],
            ],
            origin: [0.; 3],
            eye: [0.; 3],
            forward: [0., 0., 1.],
            viewport: [64, 64],
        }
    }
    #[test]
    fn camera_sort_reverses_with_view_and_converts_display_rgb_to_linear() {
        let cloud =
            GaussianCloud::new(vec![point(0.2, [0.5, 0., 0.]), point(0.8, [0., 0., 1.])], 0)
                .unwrap();
        let front = ordered_instances(&cloud, camera()).unwrap();
        assert_eq!(front[0].center_opacity[2], 0.8);
        assert!((front[1].color[0] - 0.214_041).abs() < 1e-5);
        let mut back = camera();
        back.eye = [0., 0., 1.];
        back.forward = [0., 0., -1.];
        let reversed = ordered_instances(&cloud, back).unwrap();
        assert_eq!(reversed[0].center_opacity[2], 0.2);
        back.forward = [0.; 3];
        assert!(validate_camera(back).is_err());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires a real GPU adapter and pixel readback"]
    fn gaussian_gpu_ellipse_alpha_sort_and_depth_occlusion() {
        pollster::block_on(async {
            let instance =
                wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
            let adapter = instance
                .request_adapter(&Default::default())
                .await
                .expect("Gaussian GPU regression needs an adapter");
            eprintln!("Gaussian GPU: {:?}", adapter.get_info());
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor::default())
                .await
                .unwrap();
            let mut renderer = GaussianRenderer::new(
                &device,
                wgpu::TextureFormat::Rgba8Unorm,
                Some(wgpu::TextureFormat::Depth32Float),
            );
            let cloud =
                GaussianCloud::new(vec![point(0.2, [1., 0., 0.]), point(0.8, [0., 0., 1.])], 0)
                    .unwrap();
            renderer.prepare(&device, &queue, &cloud, camera()).unwrap();
            let pixels = read_pixels(&device, &queue, &renderer, 1.).await;
            let at = |x: usize, y: usize| &pixels[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4];
            assert!(
                at(32, 32)[0] > at(32, 32)[2] * 2,
                "near red must composite over far blue"
            );
            assert!(
                at(38, 32)[3] > 20,
                "ellipse must extend along its major axis"
            );
            assert_eq!(
                at(32, 39)[3],
                0,
                "anisotropic minor axis cannot be a circular point sprite"
            );
            assert!(
                at(32, 32)[3] > at(38, 32)[3],
                "Gaussian opacity must decay away from center"
            );
            image::save_buffer(
                std::env::temp_dir().join("cell-gaussian-ellipse.png"),
                &pixels,
                64,
                64,
                image::ColorType::Rgba8,
            )
            .unwrap();
            let hidden = read_pixels(&device, &queue, &renderer, 0.1).await;
            assert!(
                hidden.iter().all(|v| *v == 0),
                "opaque scene depth must hide splats"
            );
            let mut rotated = point(0.4, [0., 1., 0.]);
            rotated.rotation_wxyz = [
                std::f32::consts::FRAC_1_SQRT_2,
                0.,
                0.,
                std::f32::consts::FRAC_1_SQRT_2,
            ];
            renderer
                .prepare(
                    &device,
                    &queue,
                    &GaussianCloud::new(vec![rotated], 0).unwrap(),
                    camera(),
                )
                .unwrap();
            let pixels = read_pixels(&device, &queue, &renderer, 1.).await;
            assert!(
                pixels[(39 * 64 + 32) * 4 + 3] > 20,
                "rotated covariance must rotate the ellipse"
            );
            assert_eq!(pixels[(32 * 64 + 39) * 4 + 3], 0);
            let mut invalid = camera();
            invalid.viewport = [0, 64];
            assert!(renderer.prepare(&device, &queue, &cloud, invalid).is_err());
            assert_eq!(
                renderer.visible_count(),
                1,
                "failed prepare preserves the last valid frozen view"
            );
        });
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires a real GPU adapter and pixel readback"]
    fn gaussian_managed_shares_source_freezes_views_and_preserves_rejected_frame() {
        use crate::core::resource_budget::{ConsumerBudgetLimits, ConsumerKind};
        pollster::block_on(async {
            let instance = Arc::new(wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle(),
            ));
            let adapter = instance.request_adapter(&Default::default()).await.unwrap();
            eprintln!("Gaussian shared GPU: {:?}", adapter.get_info());
            let descriptor = wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits {
                    max_storage_buffer_binding_size: 1024,
                    ..Default::default()
                },
                ..Default::default()
            };
            let (device, queue) = adapter.request_device(&descriptor).await.unwrap();
            let domain = DeviceResources::new(instance, device, queue, Default::default());
            let a = domain
                .budget()
                .register_consumer(ConsumerKind::Asset, Default::default())
                .unwrap();
            let b = domain
                .budget()
                .register_consumer(ConsumerKind::Asset, Default::default())
                .unwrap();
            let mut first = GaussianRenderer::with_consumer(
                domain.clone(),
                wgpu::TextureFormat::Rgba8Unorm,
                Some(wgpu::TextureFormat::Depth32Float),
                a,
            )
            .unwrap();
            let mut second = GaussianRenderer::with_consumer(
                domain.clone(),
                wgpu::TextureFormat::Rgba8Unorm,
                Some(wgpu::TextureFormat::Depth32Float),
                b,
            )
            .unwrap();
            assert!(
                first.uses_shared_source(),
                "this regression requires vertex-storage support"
            );
            let mut near = point(0.2, [1., 0., 0.]);
            near.sh[3] = [0.2, 0.1, 0.];
            let cloud = GaussianCloud::new(vec![near, point(0.8, [0., 0., 1.])], 1).unwrap();
            first.prepare_managed(&cloud, camera()).unwrap();
            let original = first.prepared().unwrap();
            let baseline = read_pixels(domain.device(), domain.queue(), &first, 1.).await;
            let mut legacy = GaussianRenderer::new(
                domain.device(),
                wgpu::TextureFormat::Rgba8Unorm,
                Some(wgpu::TextureFormat::Depth32Float),
            );
            legacy
                .prepare(domain.device(), domain.queue(), &cloud, camera())
                .unwrap();
            let cpu = read_pixels(domain.device(), domain.queue(), &legacy, 1.).await;
            assert!(
                baseline.iter().zip(&cpu).all(|(a, b)| a.abs_diff(*b) <= 1),
                "GPU SH/source path must match validated CPU projection"
            );
            let mut other = camera();
            other.eye = [0., 0., 1.];
            other.forward = [0., 0., -1.];
            second.prepare_managed(&cloud, other).unwrap();
            let stats = first.shared_source_stats().unwrap();
            assert_eq!(stats.allocations, 1);
            assert_eq!(stats.hits, 1);
            assert_eq!(stats.bytes, 2 * std::mem::size_of::<SourceSplat>() as u64);
            assert!(Arc::ptr_eq(
                original._source.as_ref().unwrap(),
                second.prepared().unwrap()._source.as_ref().unwrap()
            ));
            let reverse = read_pixels(domain.device(), domain.queue(), &second, 1.).await;
            assert_ne!(baseline, reverse);
            first.prepare_managed(&cloud, other).unwrap();
            let newer = first.current.replace(original.clone()).unwrap();
            let frozen = read_pixels(domain.device(), domain.queue(), &first, 1.).await;
            assert_eq!(
                baseline, frozen,
                "later preparation must not overwrite previous view buffers"
            );
            first.current = Some(newer);
            let before = first.prepared().unwrap();
            let before_stats = domain.budget().stats();
            let mut invalid = camera();
            invalid.viewport = [0, 64];
            assert!(first.prepare_managed(&cloud, invalid).is_err());
            assert!(Arc::ptr_eq(&before, &first.prepared().unwrap()));
            assert_eq!(
                before_stats.physical_bytes,
                domain.budget().stats().physical_bytes
            );
            let tiny = domain
                .budget()
                .register_consumer(
                    ConsumerKind::Asset,
                    ConsumerBudgetLimits {
                        max_working_set_bytes: 1,
                        ..Default::default()
                    },
                )
                .unwrap();
            let mut rejected = GaussianRenderer::with_consumer(
                domain.clone(),
                wgpu::TextureFormat::Rgba8Unorm,
                None,
                tiny,
            )
            .unwrap();
            assert!(rejected.prepare_managed(&cloud, camera()).is_err());
            assert_eq!(
                stats.allocations,
                first.shared_source_stats().unwrap().allocations
            );
            let exact = domain
                .budget()
                .register_consumer(
                    ConsumerKind::Asset,
                    ConsumerBudgetLimits {
                        max_working_set_bytes: stats.bytes
                            + 32
                            + std::mem::size_of::<Uniform>() as u64,
                        ..Default::default()
                    },
                )
                .unwrap();
            let mut bounded = GaussianRenderer::with_consumer(
                domain.clone(),
                wgpu::TextureFormat::Rgba8Unorm,
                Some(wgpu::TextureFormat::Depth32Float),
                exact,
            )
            .unwrap();
            bounded.prepare_managed(&cloud, camera()).unwrap();
            let accepted = bounded.prepared().unwrap();
            assert!(
                bounded.prepare_managed(&cloud, other).is_err(),
                "old + replacement view peak must be admitted"
            );
            assert!(Arc::ptr_eq(&accepted, &bounded.prepared().unwrap()));
            drop(accepted);
            drop(bounded);
            let larger = GaussianCloud::new(vec![point(0.2, [1., 0., 0.]); 4], 0).unwrap();
            second.prepare_managed(&larger, camera()).unwrap();
            assert!(
                !second.prepared().unwrap().uses_shared_source(),
                "oversized binding falls back without truncating"
            );
            assert_eq!(second.visible_count(), 4);
            assert_eq!(second.shared_source_stats().unwrap().allocations, 1);
            let mut far = point(0.2, [1., 0., 0.]);
            far.position[0] = 1e12;
            let distant = GaussianCloud::new(vec![point(0.2, [0., 0., 0.]), far], 0).unwrap();
            let mut relative = camera();
            relative.origin[0] = distant.splats()[1].position[0] as f64 - 0.25;
            second.prepare_managed(&distant, relative).unwrap();
            legacy
                .prepare(domain.device(), domain.queue(), &distant, relative)
                .unwrap();
            let gpu_far = read_pixels(domain.device(), domain.queue(), &second, 1.).await;
            let cpu_far = read_pixels(domain.device(), domain.queue(), &legacy, 1.).await;
            assert!(cpu_far.iter().any(|v| *v != 0));
            assert!(
                gpu_far
                    .iter()
                    .zip(&cpu_far)
                    .all(|(a, b)| a.abs_diff(*b) <= 1),
                "view-relative centers preserve subunit coordinates far from source origin"
            );
            // Drop the extra precision-test source before checking the pinned baseline below.
            second.prepare_managed(&cloud, camera()).unwrap();
            second.managed.as_ref().unwrap().2.clear_unused();
            // An encoded frame's ledger pins keep the immutable source resident after all views
            // close, even when the backend has not been submitted/polled yet.
            let mut pins = domain.new_frame().unwrap();
            original.pin_frame(&mut pins).unwrap();
            let pool = first.managed.as_ref().unwrap().2.clone();
            drop(before);
            drop(original);
            drop(first);
            drop(second);
            drop(rejected);
            assert_eq!(pool.clear_unused(), 0);
            drop(pins);
            assert_eq!(pool.clear_unused(), 1);
        });
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires a real GPU adapter"]
    fn gaussian_auxiliary_is_lazy_shared_format_specific_and_frame_pinned() {
        use crate::core::resource_budget::{ConsumerBudgetLimits, ConsumerKind};
        pollster::block_on(async {
            let instance = Arc::new(wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle(),
            ));
            let adapter = instance.request_adapter(&Default::default()).await.unwrap();
            eprintln!("Gaussian auxiliary GPU: {:?}", adapter.get_info());
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    required_limits: wgpu::Limits {
                        max_storage_buffer_binding_size: 1024,
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .await
                .unwrap();
            let domain = DeviceResources::new(instance.clone(), device, queue, Default::default());
            let consumer = || {
                domain
                    .budget()
                    .register_consumer(ConsumerKind::Asset, Default::default())
                    .unwrap()
            };
            let create = |format, depth| {
                GaussianRenderer::with_consumer(domain.clone(), format, depth, consumer()).unwrap()
            };
            let depth = Some(wgpu::TextureFormat::Depth32Float);
            let mut first = create(wgpu::TextureFormat::Rgba8Unorm, depth);
            let mut second = create(wgpu::TextureFormat::Rgba8Unorm, depth);
            assert_eq!(
                first.shared_auxiliary_stats().unwrap(),
                GaussianAuxiliaryStats::default()
            );
            assert_eq!(domain.budget().stats().physical_resources, 0);
            let cloud = GaussianCloud::new(vec![point(0.2, [1., 0., 0.])], 0).unwrap();
            let mut invalid = camera();
            invalid.viewport = [0, 64];
            assert!(first.prepare_managed(&cloud, invalid).is_err());
            assert_eq!(first.shared_auxiliary_stats().unwrap().resident_objects, 0);
            let restricted = domain
                .budget()
                .register_consumer(
                    ConsumerKind::Asset,
                    ConsumerBudgetLimits {
                        max_resources: 5,
                        ..Default::default()
                    },
                )
                .unwrap();
            let mut denied = GaussianRenderer::with_consumer(
                domain.clone(),
                wgpu::TextureFormat::Rgba8Unorm,
                depth,
                restricted,
            )
            .unwrap();
            assert!(
                denied.prepare_managed(&cloud, camera()).is_err(),
                "four auxiliary objects + source + view are one admission"
            );
            assert_eq!(denied.shared_auxiliary_stats().unwrap().resident_objects, 0);
            assert_eq!(domain.budget().stats().physical_resources, 0);
            first.prepare_managed(&cloud, camera()).unwrap();
            second.prepare_managed(&cloud, camera()).unwrap();
            let expected = GaussianAuxiliaryStats {
                shader_creations: 1,
                bind_layout_creations: 1,
                pipeline_layout_creations: 1,
                pipeline_creations: 1,
                resident_objects: 4,
            };
            assert_eq!(first.shared_auxiliary_stats().unwrap(), expected);
            let a = first.prepared().unwrap();
            let b = second.prepared().unwrap();
            assert!(Arc::ptr_eq(
                &a.auxiliary.as_ref().unwrap().pipeline,
                &b.auxiliary.as_ref().unwrap().pipeline
            ));
            let baseline = read_pixels(domain.device(), domain.queue(), &first, 1.).await;
            let mut changed = camera();
            changed.eye = [0.1, 0., 0.];
            first.prepare_managed(&cloud, changed).unwrap();
            assert_eq!(first.shared_auxiliary_stats().unwrap(), expected);
            let mut color = create(wgpu::TextureFormat::Rgba16Float, depth);
            color.prepare_managed(&cloud, camera()).unwrap();
            let mut without_depth = create(wgpu::TextureFormat::Rgba8Unorm, None);
            without_depth.prepare_managed(&cloud, camera()).unwrap();
            assert_eq!(
                first.shared_auxiliary_stats().unwrap().pipeline_creations,
                3
            );
            assert_eq!(first.shared_auxiliary_stats().unwrap().shader_creations, 1);
            assert_eq!(
                first
                    .shared_auxiliary_stats()
                    .unwrap()
                    .bind_layout_creations,
                1
            );
            assert_eq!(
                first
                    .shared_auxiliary_stats()
                    .unwrap()
                    .pipeline_layout_creations,
                1
            );
            let large = GaussianCloud::new(vec![point(0.2, [1., 0., 0.]); 4], 0).unwrap();
            second.prepare_managed(&large, camera()).unwrap();
            assert!(!second.prepared().unwrap().uses_shared_source());
            assert_eq!(
                first.shared_auxiliary_stats().unwrap(),
                GaussianAuxiliaryStats {
                    shader_creations: 2,
                    bind_layout_creations: 2,
                    pipeline_layout_creations: 2,
                    pipeline_creations: 4,
                    resident_objects: 10
                }
            );
            let fallback_pixels = read_pixels(domain.device(), domain.queue(), &second, 1.).await;
            assert!(fallback_pixels.iter().any(|v| *v != 0));
            let auxiliary = first.managed.as_ref().unwrap().3.clone();
            let mut pins = domain.new_frame().unwrap();
            a.pin_frame(&mut pins).unwrap();
            let receipt = pins.submit().unwrap();
            drop(a);
            drop(b);
            drop(first);
            drop(second);
            drop(color);
            drop(without_depth);
            drop(denied);
            assert_eq!(auxiliary.clear_unused(), 6);
            assert_eq!(
                auxiliary.stats().resident_objects,
                4,
                "submitted baseline pins retain all four objects"
            );
            receipt.complete();
            assert_eq!(auxiliary.clear_unused(), 4);
            assert_eq!(auxiliary.stats().resident_objects, 0);
            // Fully evicted formats rebuild safely; the original exact format still renders identically.
            let mut reopened = create(wgpu::TextureFormat::Rgba8Unorm, depth);
            reopened.prepare_managed(&cloud, camera()).unwrap();
            assert_eq!(
                read_pixels(domain.device(), domain.queue(), &reopened, 1.).await,
                baseline
            );
            let (other_device, other_queue) = adapter
                .request_device(&wgpu::DeviceDescriptor::default())
                .await
                .unwrap();
            let other_domain =
                DeviceResources::new(instance, other_device, other_queue, Default::default());
            let other_consumer = other_domain
                .budget()
                .register_consumer(ConsumerKind::Asset, Default::default())
                .unwrap();
            let mut isolated = GaussianRenderer::with_consumer(
                other_domain.clone(),
                wgpu::TextureFormat::Rgba8Unorm,
                depth,
                other_consumer,
            )
            .unwrap();
            assert_eq!(
                isolated.shared_auxiliary_stats().unwrap(),
                GaussianAuxiliaryStats::default()
            );
            isolated.prepare_managed(&cloud, camera()).unwrap();
            assert_eq!(isolated.shared_auxiliary_stats().unwrap(), expected);
            assert_ne!(
                domain.budget().generation(),
                other_domain.budget().generation()
            );
            assert!(!Arc::ptr_eq(
                &reopened
                    .prepared()
                    .unwrap()
                    .auxiliary
                    .as_ref()
                    .unwrap()
                    .pipeline,
                &isolated
                    .prepared()
                    .unwrap()
                    .auxiliary
                    .as_ref()
                    .unwrap()
                    .pipeline
            ));
        });
    }
    #[test]
    fn gaussian_sort_preserves_source_relative_large_coordinates() {
        let mut a = point(0.5, [1., 0., 0.]);
        a.position[0] = 1e12;
        let cloud = GaussianCloud::new(vec![a], 0).unwrap();
        let mut view = camera();
        view.origin[0] = cloud.splats()[0].position[0] as f64 - 0.25;
        let positions = ordered_indices(&cloud, view).unwrap();
        assert_eq!(positions[0].2[0], 0.25);
        let origin = cloud.splats()[0].position.map(f64::from);
        assert_eq!((origin[0] - view.origin[0]) as f32, 0.25);
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires a real GPU adapter and pixel readback"]
    fn gaussian_streamed_budget_large_source_suspended_owner_and_fallback() {
        use crate::core::resource_budget::ConsumerKind;
        use crate::core::{
            frame_resources::{FrameResourceBudget, FrameResourceLimits},
            upload_scheduler::UploadScheduler,
        };
        pollster::block_on(async {
            let instance = Arc::new(wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle(),
            ));
            let adapter = instance.request_adapter(&Default::default()).await.unwrap();
            eprintln!("Gaussian streamed GPU: {:?}", adapter.get_info());
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    required_limits: wgpu::Limits {
                        max_storage_buffer_binding_size: 65536,
                        max_uniform_buffer_binding_size: 1024,
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .await
                .unwrap();
            let domain = DeviceResources::new(instance, device, queue, Default::default());
            let scheduler = UploadScheduler::shared(&domain).unwrap();
            let consumer = || {
                domain
                    .budget()
                    .register_consumer(ConsumerKind::Asset, Default::default())
                    .unwrap()
            };
            let mut a = GaussianRenderer::with_consumer(
                domain.clone(),
                wgpu::TextureFormat::Rgba8Unorm,
                Some(wgpu::TextureFormat::Depth32Float),
                consumer(),
            )
            .unwrap();
            let mut b = GaussianRenderer::with_consumer(
                domain.clone(),
                wgpu::TextureFormat::Rgba8Unorm,
                Some(wgpu::TextureFormat::Depth32Float),
                consumer(),
            )
            .unwrap();
            let cloud = Arc::new(
                GaussianCloud::new(
                    (0..128)
                        .map(|i| {
                            let mut p = point(0.2 + i as f32 / 256., [0.6, 0.2, 0.1]);
                            p.sh[3] = [0.1, 0., 0.];
                            p
                        })
                        .collect(),
                    1,
                )
                .unwrap(),
            );
            let mut total_upload = 0;
            let limits = FrameResourceLimits {
                cpu_prepare_bytes: 2048,
                upload_bytes: 512,
            };
            // A claims the first candidate, then stops progressing. B must take the shared source
            // all the way to Ready without depending on hidden A to submit its creation ticket.
            for _ in 0..3 {
                let mut frame = FrameResourceBudget::new(limits);
                assert!(
                    a.prepare_managed_with_budget(cloud.clone(), camera(), &mut frame)
                        .unwrap()
                        .is_none()
                );
                assert!(frame.stats().cpu_prepared_bytes <= 2048);
                let report = scheduler.pump(frame.begin_upload_pump().unwrap()).unwrap();
                total_upload += report.payload_bytes;
                domain
                    .device()
                    .poll(wgpu::PollType::Wait {
                        submission_index: None,
                        timeout: Some(std::time::Duration::from_secs(5)),
                    })
                    .unwrap();
            }
            let mut accepted = false;
            let mut b_camera = camera();
            b_camera.eye[0] = 0.1;
            for _ in 0..2000 {
                let mut frame = FrameResourceBudget::new(limits);
                let ready = b
                    .prepare_managed_with_budget(cloud.clone(), b_camera, &mut frame)
                    .unwrap();
                assert!(frame.stats().cpu_prepared_bytes <= 2048);
                assert_eq!(frame.stats().dynamic_upload_reserved_bytes, 0);
                if let Some(ready) = ready {
                    assert_eq!(ready.camera(), b_camera);
                    accepted = true;
                    break;
                }
                let report = scheduler.pump(frame.begin_upload_pump().unwrap()).unwrap();
                assert!(report.staging_bytes <= 512);
                total_upload += report.payload_bytes;
                domain
                    .device()
                    .poll(wgpu::PollType::Wait {
                        submission_index: None,
                        timeout: Some(std::time::Duration::from_secs(5)),
                    })
                    .unwrap();
            }
            assert!(accepted);
            assert_eq!(b.visible_count(), 128);
            assert_eq!(b.shared_source_stats().unwrap().adoptions, 1);
            assert_eq!(
                total_upload,
                128 * std::mem::size_of::<SourceSplat>() as u64 + 256 + 128 * 16
            );
            let streamed = read_pixels(domain.device(), domain.queue(), &b, 1.).await;
            let mut legacy = GaussianRenderer::new(
                domain.device(),
                wgpu::TextureFormat::Rgba8Unorm,
                Some(wgpu::TextureFormat::Depth32Float),
            );
            legacy
                .prepare(domain.device(), domain.queue(), &cloud, b_camera)
                .unwrap();
            let expected = read_pixels(domain.device(), domain.queue(), &legacy, 1.).await;
            assert!(
                streamed
                    .iter()
                    .zip(&expected)
                    .all(|(a, b)| a.abs_diff(*b) <= 1)
            );
            let mut latest = camera();
            latest.eye[0] = -0.2;
            let mut caught_up = false;
            let mut saw_frozen = false;
            for _ in 0..2000 {
                let mut frame = FrameResourceBudget::new(limits);
                if let Some(ready) = a
                    .prepare_managed_with_budget(cloud.clone(), latest, &mut frame)
                    .unwrap()
                {
                    if ready.camera() == latest {
                        caught_up = true;
                        break;
                    } else {
                        assert_eq!(ready.camera(), camera());
                        saw_frozen = true;
                    }
                }
                let report = scheduler.pump(frame.begin_upload_pump().unwrap()).unwrap();
                assert!(report.staging_bytes <= 512);
                domain
                    .device()
                    .poll(wgpu::PollType::Wait {
                        submission_index: None,
                        timeout: Some(std::time::Duration::from_secs(5)),
                    })
                    .unwrap();
            }
            assert!(
                caught_up && saw_frozen,
                "camera changes publish an internally coherent frozen candidate then catch the latest request without restarting the source"
            );
            assert_eq!(a.shared_source_stats().unwrap().adoptions, 1);
            let frozen = b.prepared().unwrap();
            let before = domain.budget().stats();
            let mut invalid = camera();
            invalid.viewport = [0, 64];
            assert!(
                b.prepare_managed_with_budget(
                    cloud.clone(),
                    invalid,
                    &mut FrameResourceBudget::new(limits)
                )
                .is_err()
            );
            assert!(Arc::ptr_eq(&frozen, &b.prepared().unwrap()));
            assert_eq!(
                domain.budget().stats().physical_bytes,
                before.physical_bytes
            );
            // Two-record fallback data exceed a binding limit independently of frame upload cap.
            let fallback = Arc::new(
                GaussianCloud::new(
                    (0..512)
                        .map(|i| point(0.2 + i as f32 / 1024., [0.1, 0.5, 0.2]))
                        .collect(),
                    0,
                )
                .unwrap(),
            );
            let mut fallback_upload = 0;
            let mut done = false;
            for _ in 0..4000 {
                let mut frame = FrameResourceBudget::new(limits);
                if let Some(ready) = b
                    .prepare_managed_with_budget(fallback.clone(), camera(), &mut frame)
                    .unwrap()
                {
                    assert!(!ready.uses_shared_source());
                    done = true;
                    break;
                }
                assert!(
                    Arc::ptr_eq(&frozen, &b.prepared().unwrap()),
                    "unfinished replacement preserves previous frozen view"
                );
                let report = scheduler.pump(frame.begin_upload_pump().unwrap()).unwrap();
                assert!(report.staging_bytes <= 512);
                fallback_upload += report.payload_bytes;
                domain
                    .device()
                    .poll(wgpu::PollType::Wait {
                        submission_index: None,
                        timeout: Some(std::time::Duration::from_secs(5)),
                    })
                    .unwrap();
            }
            assert!(done);
            assert_eq!(b.visible_count(), 512);
            assert_eq!(fallback_upload, 256 + 512 * 64);
            assert!(
                b.instance_bytes() > domain.device().limits().max_uniform_buffer_binding_size,
                "large combined buffer uses only its 96-byte uniform prefix"
            );
            let actual = read_pixels(domain.device(), domain.queue(), &b, 1.).await;
            legacy
                .prepare(domain.device(), domain.queue(), &fallback, camera())
                .unwrap();
            assert_eq!(
                actual,
                read_pixels(domain.device(), domain.queue(), &legacy, 1.).await
            );
            let limited = domain
                .budget()
                .register_consumer(
                    ConsumerKind::Asset,
                    crate::core::resource_budget::ConsumerBudgetLimits {
                        max_working_set_bytes: 50000,
                        ..Default::default()
                    },
                )
                .unwrap();
            let mut bounded = GaussianRenderer::with_consumer(
                domain.clone(),
                wgpu::TextureFormat::Rgba8Unorm,
                Some(wgpu::TextureFormat::Depth32Float),
                limited,
            )
            .unwrap();
            for _ in 0..2000 {
                let mut frame = FrameResourceBudget::new(limits);
                if bounded
                    .prepare_managed_with_budget(cloud.clone(), camera(), &mut frame)
                    .unwrap()
                    .is_some()
                {
                    break;
                }
                scheduler.pump(frame.begin_upload_pump().unwrap()).unwrap();
                domain
                    .device()
                    .poll(wgpu::PollType::Wait {
                        submission_index: None,
                        timeout: Some(std::time::Duration::from_secs(5)),
                    })
                    .unwrap();
            }
            let accepted = bounded.prepared().unwrap();
            let before = domain.budget().stats().physical_bytes;
            assert!(matches!(
                bounded.prepare_managed_with_budget(
                    fallback.clone(),
                    camera(),
                    &mut FrameResourceBudget::default()
                ),
                Err(GaussianRenderError::Resources(
                    ResourceBudgetError::ConsumerBudgetExceeded
                ))
            ));
            assert!(Arc::ptr_eq(&accepted, &bounded.prepared().unwrap()));
            assert_eq!(domain.budget().stats().physical_bytes, before);
            bounded.cancel_streamed();
            drop(accepted);
            drop(bounded);
            let mut far = point(0.2, [1., 0., 0.]);
            far.position[0] = 1e12;
            let distant =
                Arc::new(GaussianCloud::new(vec![point(0.2, [0., 0., 0.]), far], 0).unwrap());
            let mut relative = camera();
            relative.origin[0] = distant.splats()[1].position[0] as f64 - 0.25;
            let mut precision = GaussianRenderer::with_consumer(
                domain.clone(),
                wgpu::TextureFormat::Rgba8Unorm,
                Some(wgpu::TextureFormat::Depth32Float),
                consumer(),
            )
            .unwrap();
            for _ in 0..2000 {
                let mut frame = FrameResourceBudget::new(limits);
                if precision
                    .prepare_managed_with_budget(distant.clone(), relative, &mut frame)
                    .unwrap()
                    .is_some()
                {
                    break;
                }
                scheduler.pump(frame.begin_upload_pump().unwrap()).unwrap();
                domain
                    .device()
                    .poll(wgpu::PollType::Wait {
                        submission_index: None,
                        timeout: Some(std::time::Duration::from_secs(5)),
                    })
                    .unwrap();
            }
            assert_eq!(precision.visible_count(), 2);
            let actual = read_pixels(domain.device(), domain.queue(), &precision, 1.).await;
            legacy
                .prepare(domain.device(), domain.queue(), &distant, relative)
                .unwrap();
            let expected = read_pixels(domain.device(), domain.queue(), &legacy, 1.).await;
            assert!(expected.iter().any(|v| *v != 0));
            assert!(
                actual
                    .iter()
                    .zip(&expected)
                    .all(|(a, b)| a.abs_diff(*b) <= 1),
                "incremental scan preserves f64-origin subunit precision"
            );
            drop(precision);
            a.managed.as_ref().unwrap().2.clear_unused();
            let mut pins = domain.new_frame().unwrap();
            frozen.pin_frame(&mut pins).unwrap();
            let source_pool = a.managed.as_ref().unwrap().2.clone();
            drop(frozen);
            drop(a);
            drop(b);
            assert_eq!(source_pool.clear_unused(), 0);
            drop(pins);
            assert_eq!(source_pool.clear_unused(), 1);
            scheduler.collect_unused();
            assert_eq!(scheduler.cpu_source_bytes(), 0);
        });
    }
    #[cfg(not(target_arch = "wasm32"))]
    async fn read_pixels(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        renderer: &GaussianRenderer,
        depth: f32,
    ) -> Vec<u8> {
        let size = wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Gaussian regression output"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let depth_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Gaussian regression depth"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let depth_view = depth_texture.create_view(&Default::default());
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 64 * 64 * 4,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(depth),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            renderer.encode_in_linear_pass(&mut pass);
        }
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(64),
                },
            },
            size,
        );
        queue.submit([encoder.finish()]);
        let (tx, rx) = flume::bounded(1);
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                tx.send(result).unwrap();
            });
        device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(10)),
            })
            .unwrap();
        rx.recv_async().await.unwrap().unwrap();
        let pixels = buffer
            .slice(..)
            .get_mapped_range()
            .expect("GPU readback range must be mapped")
            .to_vec();
        buffer.unmap();
        pixels
    }
}
