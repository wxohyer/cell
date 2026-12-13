//! Sparse, opt-in diagnostics. Nothing waits for the device or maps a live render target.
use super::*;

const MAX_PASSES: usize = 8;
const BYTES: u64 = MAX_PASSES as u64 * 16;

pub(super) struct Sample {
    queries: wgpu::QuerySet,
    charge: ResourceLease,
    labels: Vec<&'static str>,
}

impl Sample {
    pub fn begin(renderer: &StaticSceneRenderer) -> Option<Self> {
        let device = &renderer.device;
        #[cfg(target_arch = "wasm32")]
        let enabled = false;
        #[cfg(not(target_arch = "wasm32"))]
        let enabled = {
            static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *ENABLED.get_or_init(|| std::env::var_os("CELL_GPU_TIMING").is_some())
        };
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        if !enabled
            || !device.features().contains(wgpu::Features::TIMESTAMP_QUERY)
            || !SERIAL.fetch_add(1, Ordering::Relaxed).is_multiple_of(30)
        {
            return None;
        }
        // Diagnostics must yield to real frame allocations. Keep both buffers
        // charged through readback, even if the view is closed before completion.
        let charge = renderer
            .resources
            .budget()
            .reserve(
                renderer.consumer(),
                view_key(),
                ResourceInfo {
                    class: ResourceClass::Readback,
                    bytes: 2 * BYTES,
                },
            )
            .ok()?
            .commit()
            .ok()?;
        Some(Self {
            charge,
            queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("scene timing"),
                ty: wgpu::QueryType::Timestamp,
                count: MAX_PASSES as u32 * 2,
            }),
            labels: Vec::with_capacity(MAX_PASSES),
        })
    }

    pub fn pass(&mut self, name: &'static str) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        if self.labels.len() == MAX_PASSES {
            return None;
        }
        let first = self.labels.len() as u32 * 2;
        self.labels.push(name);
        Some(wgpu::RenderPassTimestampWrites {
            query_set: &self.queries,
            beginning_of_pass_write_index: Some(first),
            end_of_pass_write_index: Some(first + 1),
        })
    }

    pub fn finish(self, encoder: &mut wgpu::CommandEncoder, device: &wgpu::Device, period: f32) {
        let count = self.labels.len() as u32 * 2;
        if count == 0 {
            return;
        }
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("scene timing"),
                size: BYTES,
                usage,
                mapped_at_creation: false,
            })
        };
        use wgpu::BufferUsages as U;
        let resolve = buffer(U::QUERY_RESOLVE | U::COPY_SRC);
        let read = buffer(U::COPY_DST | U::MAP_READ);
        encoder.resolve_query_set(&self.queries, 0..count, &resolve, 0);
        encoder.copy_buffer_to_buffer(&resolve, 0, &read, 0, BYTES);
        let mapped = read.clone();
        encoder.map_buffer_on_submit(&read, wgpu::MapMode::Read, .., move |result| {
            let _charge = self.charge;
            if result.is_err() {
                return;
            }
            let Ok(data) = mapped.slice(..).get_mapped_range() else {
                return;
            };
            for (label, pair) in self.labels.iter().zip(data.chunks_exact(16)) {
                let start = u64::from_ne_bytes(pair[..8].try_into().unwrap());
                let end = u64::from_ne_bytes(pair[8..].try_into().unwrap());
                if end > start {
                    eprintln!(
                        "CELL_GPU_MS {label} {:.5}",
                        (end - start) as f64 * f64::from(period) / 1e6
                    );
                }
            }
            drop(data);
            mapped.unmap();
        });
    }
}
