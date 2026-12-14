//! Fixed-step velocity queries. Call only after a successful solver step.
//! The two state buffers are dense in the caller's current particle order.
//! Rebuild the binding on every step, including after pool growth or field swaps.
use super::{SparseFluid, buffer};
use anyhow::{Result, ensure};
use std::sync::mpsc;
use wgpu::BufferUsages as Usage;

pub const MAX_PROBES: usize = 4096;
const STATE_BYTES: u64 = 16;
const SPACE_BYTES: u64 = 96;
/// Logical buffer capacity, including one outstanding asynchronous map.
pub const MAX_GPU_BYTES: u64 =
    (size_of::<ParticleProbe>() as u64 + 3 * STATE_BYTES) * MAX_PROBES as u64 + SPACE_BYTES;

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct ParticleProbe {
    pub local_metres: [f32; 3],
    pub seconds: f32,
    /// Slot of this exact birth in the preceding step, u32::MAX for a new birth.
    pub previous: u32,
    pub padding: [u32; 3],
}

pub struct ParticleAdvection {
    probes: wgpu::Buffer,
    transforms: wgpu::Buffer,
    states: [wgpu::Buffer; 2],
    count: usize,
    readback: wgpu::Buffer,
    captured_bytes: u64,
    pending: Option<mpsc::Receiver<bool>>,
}

impl ParticleAdvection {
    pub fn new(solver: &SparseFluid) -> Self {
        let device = &solver.device;
        let bytes = STATE_BYTES * MAX_PROBES as u64;
        Self {
            probes: buffer(
                device,
                "粒子随流采样点",
                (size_of::<ParticleProbe>() * MAX_PROBES) as u64,
                Usage::STORAGE | Usage::COPY_DST,
            ),
            transforms: buffer(
                device,
                "粒子随流坐标变换",
                SPACE_BYTES,
                Usage::UNIFORM | Usage::COPY_DST,
            ),
            states: std::array::from_fn(|_| {
                buffer(
                    device,
                    "粒子随流世界位移",
                    bytes,
                    Usage::STORAGE | Usage::COPY_SRC,
                )
            }),
            count: 0,
            readback: buffer(
                device,
                "粒子位移异步回读",
                bytes,
                Usage::MAP_READ | Usage::COPY_DST,
            ),
            pending: None,
            captured_bytes: 0,
        }
    }

    pub fn step(
        &mut self,
        solver: &SparseFluid,
        probes: &[ParticleProbe],
        // Linear parts in column order. Positions are already local to keep translation in f64.
        to_local: [[f32; 3]; 3],
        to_world: [[f32; 3]; 3],
    ) -> Result<()> {
        ensure!(
            solver.steps > 0 && !probes.is_empty() && probes.len() <= MAX_PROBES,
            "粒子随流需要已完成求解步和有效采样点"
        );
        ensure!(
            probes.iter().all(|p| {
                p.local_metres.iter().all(|x| x.is_finite())
                    && (0.0..=1.0 / 60.0).contains(&p.seconds)
                    && (p.previous == u32::MAX || (p.previous as usize) < self.count)
            }),
            "粒子随流输入无效"
        );
        let matrices = [to_local, to_world].map(|m| m.map(|[x, y, z]| [x, y, z, 0.]));
        ensure!(
            matrices.iter().flatten().flatten().all(|x| x.is_finite()),
            "粒子随流变换无效"
        );
        let bytes = bytemuck::cast_slice(probes);
        solver.queue.write_buffer(&self.probes, 0, bytes);
        solver
            .queue
            .write_buffer(&self.transforms, 0, bytemuck::bytes_of(&matrices));
        let name = "advectParticles";
        let pipeline = &solver.pipelines[name];
        let bindings = solver.prepare_group(
            name,
            pipeline,
            &solver.velocity_params,
            &[
                (
                    76,
                    wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.probes,
                        offset: 0,
                        size: wgpu::BufferSize::new(bytes.len() as u64),
                    }),
                ),
                (77, self.states[0].as_entire_binding()),
                (78, self.states[1].as_entire_binding()),
                (79, self.transforms.as_entire_binding()),
            ],
        )?;
        let mut encoder = solver.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("稀疏流场带动粒子"),
                timestamp_writes: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bindings, &[]);
            pass.dispatch_workgroups((probes.len() as u32).div_ceil(64), 1, 1);
        }
        solver.queue.submit([encoder.finish()]);
        self.states.swap(0, 1);
        self.count = probes.len();
        Ok(())
    }

    /// At most one outstanding map per system. A slow consumer may skip samples
    /// but never affects integration, which only reads the previous GPU buffer.
    pub fn capture(&mut self, solver: &SparseFluid) -> bool {
        if self.pending.is_some() || self.count == 0 {
            return false;
        }
        let size = self.count as u64 * STATE_BYTES;
        let mut encoder = solver.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&self.states[0], 0, &self.readback, 0, size);
        solver.queue.submit([encoder.finish()]);
        let (sender, receiver) = mpsc::channel();
        self.readback
            .slice(..size)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send(result.is_ok());
            });
        self.captured_bytes = size;
        self.pending = Some(receiver);
        true
    }

    /// None means no ready sample. Mapping errors discard the entire sample.
    pub fn try_result(&mut self) -> Result<Option<Vec<[f32; 4]>>> {
        let Some(receiver) = &self.pending else {
            return Ok(None);
        };
        let success = match receiver.try_recv() {
            Ok(value) => value,
            Err(mpsc::TryRecvError::Empty) => return Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => false,
        };
        self.pending = None;
        ensure!(success, "粒子位移映射失败");
        // Use the captured length, as the next step may have a different number of particles.
        let data = self
            .readback
            .slice(..self.captured_bytes)
            .get_mapped_range()
            .map(|view| bytemuck::cast_slice::<u8, [f32; 4]>(&view).to_vec());
        self.readback.unmap();
        Ok(Some(data.map_err(|_| anyhow::anyhow!("粒子位移读取失败"))?))
    }
}
