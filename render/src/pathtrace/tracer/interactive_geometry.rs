//! Device-local ranges retain their mesh identity through encoding and GPU completion.
use super::*;
use crate::pathtrace::prepare::{GpuBvhNode, GpuInstance, GpuLight, GpuTriangle, MeshRange};
use std::{collections::BTreeMap, ops::Range};

pub(super) const ARENA_BUSY: &str = "Interactive BLAS arena is full with active mesh ranges";
const ARENA_MAX_SLOTS: usize = 2048;
const ARENA_MAX_BYTES: u64 = 64 * 1024 * 1024;
const TRIANGLE_BYTES: u64 = std::mem::size_of::<GpuTriangle>() as u64;
const NODE_BYTES: u64 = std::mem::size_of::<GpuBvhNode>() as u64;
const BLAS_BIT: u32 = 1 << 31;

#[derive(Default)]
pub(super) struct GeometryService(Mutex<Option<Arc<Arena>>>);

pub(super) struct Arena {
    pub buffer: ManagedBuffer,
    slots: Mutex<Slots>,
    _consumer: ConsumerLease,
}
#[derive(Default)]
struct Slots {
    entries: BTreeMap<[u8; 32], (Arc<Slot>, u64)>,
    occupied: BTreeMap<u64, u64>,
    clock: u64,
}
struct Slot {
    bytes: Range<u64>,
    triangle_bytes: u64,
    upload: Mutex<(u64, Option<UploadReceipt>)>,
}
impl Slot {
    fn triangle_index(&self) -> u32 {
        (self.bytes.start / TRIANGLE_BYTES) as u32
    }
    fn node_index(&self) -> u32 {
        BLAS_BIT | ((self.bytes.start + self.triangle_bytes) / 16) as u32
    }
}

impl GeometryService {
    pub(super) fn arena(&self, domain: &DeviceResources) -> Result<Arc<Arena>, String> {
        let mut value = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(arena) = &*value {
            return Ok(arena.clone());
        }
        let consumer = domain
            .budget()
            .register_consumer(ConsumerKind::Other, Default::default())
            .map_err(|e| e.to_string())?;
        let limits = domain.device().limits();
        let size = ARENA_MAX_BYTES
            .min(limits.max_storage_buffer_binding_size)
            .min(limits.max_buffer_size);
        let buffer = allocate_buffer(
            domain,
            &consumer,
            size,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            ResourceClass::Geometry,
            "interactive trace mesh arena",
        )?;
        let arena = Arc::new(Arena {
            buffer,
            slots: Mutex::default(),
            _consumer: consumer,
        });
        *value = Some(arena.clone());
        Ok(arena)
    }
}

impl Arena {
    fn slot(&self, range: &MeshRange) -> Result<Arc<Slot>, String> {
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        slots.clock = slots.clock.saturating_add(1);
        let tick = slots.clock;
        if let Some((slot, used)) = slots.entries.get_mut(&range.key) {
            *used = tick;
            return Ok(slot.clone());
        }
        let triangle_bytes = range.triangles.len() as u64 * TRIANGLE_BYTES;
        let bytes = triangle_bytes + range.nodes.len() as u64 * NODE_BYTES;
        let capacity = self.buffer.buffer.size();
        if bytes > capacity {
            return Err("Mesh exceeds the device interactive BLAS arena".into());
        }
        loop {
            let mut start = 0;
            if slots.entries.len() < ARENA_MAX_SLOTS {
                for (&low, &high) in &slots.occupied {
                    if start + bytes <= low {
                        break;
                    }
                    start = high.div_ceil(TRIANGLE_BYTES) * TRIANGLE_BYTES;
                }
                if start + bytes <= capacity {
                    let slot = Arc::new(Slot {
                        bytes: start..start + bytes,
                        triangle_bytes,
                        upload: Mutex::default(),
                    });
                    slots.entries.insert(range.key, (slot.clone(), tick));
                    slots.occupied.insert(slot.bytes.start, slot.bytes.end);
                    return Ok(slot);
                }
            }
            let victim = slots
                .entries
                .iter()
                .filter(|(_, (slot, _))| Arc::strong_count(slot) == 1)
                .min_by_key(|(_, (_, used))| *used)
                .map(|(key, _)| *key)
                .ok_or(ARENA_BUSY)?;
            let (retired, _) = slots.entries.remove(&victim).expect("known arena slot");
            slots.occupied.remove(&retired.bytes.start);
        }
    }
}

pub(super) struct InteractiveGeometry {
    pub arena: Arc<Arena>,
    slots: Arc<Vec<Arc<Slot>>>,
    pub offsets: [u32; 4],
}
impl InteractiveGeometry {
    pub fn new(domain: &DeviceResources, scene: &PreparedScene) -> Result<Self, String> {
        let service = domain.shared(GeometryService::default);
        let arena = service.arena(domain)?;
        let mut unique = std::collections::BTreeSet::new();
        let mut size = 0;
        for range in &scene.interactive_meshes {
            if unique.insert(range.key) {
                size += range.triangles.len() as u64 * TRIANGLE_BYTES
                    + (range.nodes.len() as u64 * NODE_BYTES).div_ceil(TRIANGLE_BYTES)
                        * TRIANGLE_BYTES;
            }
        }
        if unique.len() > ARENA_MAX_SLOTS || size > arena.buffer.buffer.size() {
            return Err("Scene exceeds the device interactive BLAS arena budget".into());
        }
        let mut slots = Vec::new();
        slots
            .try_reserve_exact(scene.interactive_meshes.len())
            .map_err(|_| "Cannot allocate trace mesh range leases")?;
        for range in &scene.interactive_meshes {
            slots.push(arena.slot(range)?);
        }
        let tlas_start = scene.tlas_root * 3;
        let mut offsets = scene
            .record_offsets
            .map(|offset| offset.saturating_sub(tlas_start));
        offsets[0] = 0;
        Ok(Self {
            arena,
            slots: Arc::new(slots),
            offsets,
        })
    }

    pub fn dynamic_records(scene: &PreparedScene) -> &[u8] {
        bytemuck::cast_slice(&scene.records[scene.tlas_root as usize * 3..])
    }

    fn instance_root(&self, scene: &PreparedScene, instance: &GpuInstance) -> u32 {
        let index = scene
            .interactive_meshes
            .binary_search_by_key(&(instance.meta[0] as usize), |range| range.nodes.start)
            .expect("prepared root identifies a mesh");
        self.slots[index].node_index()
    }

    fn light_triangle(&self, scene: &PreparedScene, light: &GpuLight) -> u32 {
        let triangle = light.meta[2] as usize;
        let index = scene
            .interactive_meshes
            .partition_point(|range| range.triangles.end <= triangle);
        self.slots[index].triangle_index()
            + (triangle - scene.interactive_meshes[index].triangles.start) as u32
    }

    pub fn scene_records(
        &self,
        scene: &PreparedScene,
        offset: u64,
        source: &[u8],
    ) -> Result<Vec<u8>, String> {
        let mut bytes = upload_copy(source)?;
        self.patch_instances(
            scene,
            &scene.instances,
            self.offsets[1] as usize * 16,
            offset as usize,
            &mut bytes,
        );
        self.patch_lights(
            scene,
            &scene.lights,
            self.offsets[3] as usize * 16,
            offset as usize,
            &mut bytes,
        );
        Ok(bytes)
    }

    pub fn refit_bytes(
        &self,
        scene: &PreparedScene,
        candidate: &crate::pathtrace::prepare::InstanceRefitCandidate,
        kind: usize,
        offset: u64,
        source: &[u8],
    ) -> Result<Option<Vec<u8>>, String> {
        if kind == 0 {
            return Ok(None);
        }
        let mut bytes = upload_copy(source)?;
        if kind == 1 {
            self.patch_instances(scene, &candidate.instances, 0, offset as usize, &mut bytes);
        } else {
            self.patch_lights(scene, &candidate.lights, 0, offset as usize, &mut bytes);
        }
        Ok(Some(bytes))
    }

    fn patch_instances(
        &self,
        scene: &PreparedScene,
        instances: &[GpuInstance],
        base: usize,
        offset: usize,
        bytes: &mut [u8],
    ) {
        let stride = size_of::<GpuInstance>();
        let first = offset.saturating_sub(base) / stride;
        let end = (offset + bytes.len())
            .saturating_sub(base)
            .div_ceil(stride)
            .min(instances.len());
        for (index, instance) in instances[first.min(end)..end].iter().enumerate() {
            let address = base + (first + index) * stride + std::mem::offset_of!(GpuInstance, meta);
            patch_u32(bytes, offset, address, self.instance_root(scene, instance));
        }
    }

    fn patch_lights(
        &self,
        scene: &PreparedScene,
        lights: &[GpuLight],
        base: usize,
        offset: usize,
        bytes: &mut [u8],
    ) {
        let stride = size_of::<GpuLight>();
        let first = offset.saturating_sub(base) / stride;
        let end = (offset + bytes.len())
            .saturating_sub(base)
            .div_ceil(stride)
            .min(lights.len());
        for (index, light) in lights[first.min(end)..end].iter().enumerate() {
            if light.meta[0] == 4 {
                patch_u32(
                    bytes,
                    offset,
                    base + (first + index) * stride + 8,
                    self.light_triangle(scene, light),
                );
            }
        }
    }

    pub fn pin(&self, encoder: &mut wgpu::CommandEncoder) {
        let slots = self.slots.clone();
        encoder.on_submitted_work_done(move || drop(slots));
    }

    pub fn advance(
        &self,
        scene: &PreparedScene,
        domain: &DeviceResources,
        consumer: &ConsumerLease,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
        work: &mut super::super::job_work::EncodedJobWork,
    ) -> Result<bool, String> {
        for (slot, range) in self.slots.iter().zip(&scene.interactive_meshes) {
            let mut upload = slot.upload.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(receipt) = &upload.1 {
                match receipt.state.load(Ordering::Acquire) {
                    0 => return Ok(false),
                    1 => upload.0 = receipt.end,
                    _ => {}
                }
                upload.1 = None;
            }
            let offset = upload.0;
            if offset == slot.bytes.end - slot.bytes.start {
                continue;
            }
            let allowance = budget
                .upload_remaining()
                .min(budget.cpu_prepare_remaining())
                .min(4 * 1024 * 1024);
            let node_upload = offset >= slot.triangle_bytes;
            let mut nodes = Vec::new();
            let bytes = if node_upload {
                let start = ((offset - slot.triangle_bytes) / NODE_BYTES) as usize;
                let count =
                    (range.nodes.len() - start).min((allowance / (2 * NODE_BYTES)) as usize);
                nodes
                    .try_reserve_exact(count)
                    .map_err(|_| "Cannot allocate relocated BLAS upload")?;
                let from = range.nodes.start + start;
                for &node in &scene.nodes[from..from + count] {
                    let mut node = node;
                    if node.links[3] != 0 {
                        node.links[2] =
                            slot.triangle_index() + (node.links[2] - range.triangles.start as u32);
                    } else {
                        for link in &mut node.links[..2] {
                            *link = slot.node_index() + (*link - range.nodes.start as u32) * 3;
                        }
                    }
                    nodes.push(node);
                }
                bytemuck::cast_slice(&nodes)
            } else {
                let source: &[u8] = bytemuck::cast_slice(&scene.triangles[range.triangles.clone()]);
                let count = (slot.triangle_bytes - offset).min(allowance) & !3;
                &source[offset as usize..(offset + count) as usize]
            };
            if bytes.is_empty() {
                return Ok(false);
            }
            let count = bytes.len() as u64;
            budget
                .reserve_dynamic_upload(count)
                .map_err(|e| e.to_string())?;
            budget
                .report_cpu_prepared(if node_upload { count * 2 } else { count })
                .map_err(|e| e.to_string())?;
            let allocation = lease(domain, consumer, ResourceClass::Upload, count)?;
            pins.retain_resource(&allocation)
                .map_err(|e| e.to_string())?;
            let staging = domain
                .device()
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("interactive trace mesh upload"),
                    contents: bytes,
                    usage: wgpu::BufferUsages::COPY_SRC,
                });
            encoder.copy_buffer_to_buffer(
                &staging,
                0,
                &self.arena.buffer.buffer,
                slot.bytes.start + offset,
                count,
            );
            work.scene_upload_bytes += count;
            let state = Arc::new(std::sync::atomic::AtomicU8::new(0));
            let guard = UploadGuard(state.clone());
            let slot = slot.clone();
            encoder.on_submitted_work_done(move || {
                guard.0.store(1, Ordering::Release);
                drop(slot);
            });
            upload.1 = Some(UploadReceipt {
                end: offset + count,
                state,
            });
            return Ok(false);
        }
        Ok(true)
    }
}

fn upload_copy(source: &[u8]) -> Result<Vec<u8>, String> {
    let mut output = Vec::new();
    output
        .try_reserve_exact(source.len())
        .map_err(|_| "Cannot allocate relocated trace records")?;
    output.extend_from_slice(source);
    Ok(output)
}

fn patch_u32(bytes: &mut [u8], offset: usize, address: usize, value: u32) {
    if (offset..offset + bytes.len()).contains(&address) {
        let index = address - offset;
        bytes[index..index + 4].copy_from_slice(&value.to_ne_bytes());
    }
}
