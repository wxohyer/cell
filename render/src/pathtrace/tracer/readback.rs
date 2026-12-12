//! 路径追踪快照异步回读（ReadbackTicket）、分块映射守卫与像素解码。

use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ReadbackCompletionError {
    Map(wgpu::BufferAsyncError),
    Discarded,
}

impl std::fmt::Display for ReadbackCompletionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Map(e) => std::fmt::Display::fmt(e, f),
            Self::Discarded => f.write_str("Readback encoder was discarded before submission"),
        }
    }
}

pub(super) struct MapGuard {
    pub(super) result: Arc<Mutex<Option<Result<(), ReadbackCompletionError>>>>,
    pub(super) signal: Arc<GpuReadbackSignal>,
    pub(super) finished: bool,
}

impl MapGuard {
    pub(super) fn finish(mut self, res: Result<(), ReadbackCompletionError>) {
        *self.result.lock().unwrap_or_else(|e| e.into_inner()) = Some(res);
        self.finished = true;
        self.signal.complete();
    }
}

impl Drop for MapGuard {
    fn drop(&mut self) {
        if !self.finished {
            *self.result.lock().unwrap_or_else(|e| e.into_inner()) =
                Some(Err(ReadbackCompletionError::Discarded));
            self.signal.complete();
        }
    }
}

pub(super) struct InflightChunk {
    pub(super) staging: wgpu::Buffer,
    pub(super) _lease: ResourceLease,
    pub(super) result: Arc<Mutex<Option<Result<(), ReadbackCompletionError>>>>,
    pub(super) pixel_offset: u32,
    pub(super) pixel_count: u32,
    pub(super) generation: u64,
}

pub(super) struct PartialSnapshot {
    pub(super) pixels: Vec<[f32; 4]>,
    pub(super) samples: Vec<u32>,
    pub(super) albedo: Option<Vec<[f32; 3]>>,
    pub(super) normals: Option<Vec<[f32; 3]>>,
    pub(super) shadow_catcher: Option<Vec<[f32; 3]>>,
    pub(super) retained_bytes: u64,
    pub(super) boxed_guard: Option<Box<dyn std::any::Any + Send + Sync>>,
}

// tally.wgsl writes contiguous RGBA, SPP, then optional RGB planes.
// Every active output layer and the actual masked sample count use one word.
pub(super) fn snapshot_pixel_bytes(debug_mode: u32, catcher: bool) -> usize {
    (AccumulationTargets::required_layers(debug_mode, catcher) as usize + 1) * size_of::<u32>()
}

#[derive(Clone, Copy)]
pub(super) struct SnapshotLayout {
    pub(super) guides: bool,
    pub(super) catcher: bool,
    pub(super) pixel_bytes: usize,
}

impl SnapshotLayout {
    pub(super) fn new(settings: TraceSettings) -> Self {
        let guides = settings.debug_mode == 0;
        let catcher = guides && settings.background_mode != 0 && settings.shadow_catcher.is_some();
        Self {
            guides,
            catcher,
            pixel_bytes: snapshot_pixel_bytes(settings.debug_mode, catcher),
        }
    }

    pub(super) fn chunk_pixels(self) -> u32 {
        (SNAPSHOT_CHUNK_BYTES / self.pixel_bytes) as u32
    }
}

impl PartialSnapshot {
    fn append_planes(&mut self, mapped: &[u8], count: usize) {
        // The pack kernel already clamps coverage and all guides. The mapped
        // range starts at zero and all planes are aligned to a 32-bit word.
        let (rgba, rest) = mapped.split_at(count * size_of::<[f32; 4]>());
        let (samples, mut rest) = rest.split_at(count * size_of::<u32>());
        self.pixels.extend_from_slice(bytemuck::cast_slice(rgba));
        self.samples
            .extend_from_slice(bytemuck::cast_slice(samples));
        for target in [
            &mut self.albedo,
            &mut self.normals,
            &mut self.shadow_catcher,
        ]
        .into_iter()
        .flatten()
        {
            let (data, tail) = rest.split_at(count * size_of::<[f32; 3]>());
            target.extend_from_slice(bytemuck::cast_slice(data));
            rest = tail;
        }
        debug_assert!(rest.is_empty());
    }
}

pub struct ReadbackTicket {
    pub generation: u64,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) epoch: u32,
    pub(super) camera: TraceCamera,
    pub(super) settings: TraceSettings,
    pub(super) total_pixels: u32,
    pub(super) next_offset: u32,
    pub(super) layout: SnapshotLayout,
    pub(super) pack_storage: ManagedBuffer,
    pub(super) inflight: Option<InflightChunk>,
    pub(super) partial: Option<PartialSnapshot>,
    pub(super) finished: bool,
}

impl ReadbackTicket {
    pub(in super::super::super) fn retained_snapshot_bytes(&self) -> u64 {
        self.partial.as_ref().map_or(0, |p| p.retained_bytes)
    }

    pub(in super::super::super) fn needs_snapshot_chunk(&self) -> bool {
        !self.finished && self.inflight.is_none() && self.next_offset < self.total_pixels
    }

    pub(in super::super::super) fn encoded_identity(
        &self,
    ) -> super::super::job_work::EncodedReadbackWork {
        let count = self
            .inflight
            .as_ref()
            .map_or(0, |c| u64::from(c.pixel_count));
        super::super::job_work::EncodedReadbackWork {
            ticket_generation: self
                .inflight
                .as_ref()
                .map_or(self.generation, |c| c.generation),
            epoch: self.epoch,
            width: self.width,
            height: self.height,
            raw_bytes: count * self.layout.pixel_bytes as u64,
            requires_verified_sweep: false,
        }
    }

    pub(in super::super::super) fn retire_without_decode(&mut self) -> Option<Result<(), String>> {
        if let Some(chunk) = &self.inflight {
            let outcome = chunk
                .result
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()?;
            chunk.staging.unmap();
            self.inflight = None;
            self.finished = true;
            self.partial = None;
            return Some(outcome.map_err(|e| e.to_string()));
        }
        self.finished = true;
        self.partial = None;
        Some(Ok(()))
    }

    pub(super) fn consume_inflight_into_partial<G>(
        &mut self,
        admit: &mut impl FnMut(usize) -> Result<G, String>,
        box_guard: impl FnOnce(G) -> Option<Box<dyn std::any::Any + Send + Sync>>,
    ) -> Option<
        Result<
            Option<(
                TraceImage,
                Option<G>,
                Option<Box<dyn std::any::Any + Send + Sync>>,
            )>,
            String,
        >,
    > {
        if let Some(chunk) = &self.inflight {
            let outcome = chunk
                .result
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()?;
            if let Err(err) = outcome {
                self.inflight = None;
                self.finished = true;
                self.partial = None;
                return Some(Err(err.to_string()));
            }
        } else {
            return None;
        }

        let chunk = self.inflight.take().expect("checked inflight chunk");
        let has_guides = self.layout.guides;
        let has_catcher = self.layout.catcher;

        let mut single_guard: Option<G> = None;
        if self.partial.is_none() {
            let layout_bytes = match TraceImage::readback_layout_bytes_with_catcher(
                self.width,
                self.height,
                self.settings.debug_mode,
                has_catcher,
            ) {
                Ok(b) => b,
                Err(e) => {
                    chunk.staging.unmap();
                    self.finished = true;
                    return Some(Err(e));
                }
            };
            let guard = match admit(layout_bytes) {
                Ok(g) => g,
                Err(e) => {
                    chunk.staging.unmap();
                    self.finished = true;
                    return Some(Err(e));
                }
            };
            let total = self.total_pixels as usize;
            let mut pixels = Vec::new();
            let mut samples = Vec::new();
            if pixels.try_reserve_exact(total).is_err() || samples.try_reserve_exact(total).is_err()
            {
                chunk.staging.unmap();
                self.finished = true;
                return Some(Err("Trace snapshot CPU allocation failed".into()));
            }
            let albedo = if has_guides {
                let mut v = Vec::new();
                if v.try_reserve_exact(total).is_err() {
                    chunk.staging.unmap();
                    self.finished = true;
                    return Some(Err("Trace snapshot albedo allocation failed".into()));
                }
                Some(v)
            } else {
                None
            };
            let normals = if has_guides {
                let mut v = Vec::new();
                if v.try_reserve_exact(total).is_err() {
                    chunk.staging.unmap();
                    self.finished = true;
                    return Some(Err("Trace snapshot normal allocation failed".into()));
                }
                Some(v)
            } else {
                None
            };
            let shadow_catcher = if has_catcher {
                let mut v = Vec::new();
                if v.try_reserve_exact(total).is_err() {
                    chunk.staging.unmap();
                    self.finished = true;
                    return Some(Err("Trace snapshot catcher allocation failed".into()));
                }
                Some(v)
            } else {
                None
            };

            let single_chunk = self.next_offset >= self.total_pixels;
            let boxed_guard = if single_chunk {
                single_guard = Some(guard);
                None
            } else {
                box_guard(guard)
            };
            self.partial = Some(PartialSnapshot {
                pixels,
                samples,
                albedo,
                normals,
                shadow_catcher,
                retained_bytes: layout_bytes as u64,
                boxed_guard,
            });
        }

        let mapped = match chunk.staging.slice(..).get_mapped_range() {
            Ok(r) => r,
            Err(e) => {
                self.finished = true;
                self.partial = None;
                return Some(Err(format!("Failed to read mapped snapshot buffer: {e}")));
            }
        };
        let part = self.partial.as_mut().expect("initialized partial snapshot");
        debug_assert_eq!(part.pixels.len(), chunk.pixel_offset as usize);
        part.append_planes(&mapped, chunk.pixel_count as usize);
        drop(mapped);
        chunk.staging.unmap();

        if self.next_offset < self.total_pixels {
            return Some(Ok(None));
        }

        self.finished = true;
        let part = self.partial.take().expect("complete snapshot");
        let image = TraceImage {
            width: self.width,
            height: self.height,
            epoch: self.epoch,
            pixels: part.pixels,
            albedo: part.albedo,
            shadow_catcher: part.shadow_catcher,
            normals: part.normals,
            samples: part.samples,
            invalid_samples: 0,
            diagnostics: TraceDiagnosticSummary::default(),
            debug_mode: self.settings.debug_mode,
            background_mode: self.settings.background_mode,
        };
        Some(Ok(Some((image, single_guard, part.boxed_guard))))
    }

    pub(in super::super::super) fn poll_borrowed<G>(
        &mut self,
        admit: &mut impl FnMut(usize) -> Result<G, String>,
    ) -> Option<Result<(TraceImage, G), String>> {
        if self.total_pixels > self.layout.chunk_pixels() {
            return Some(Err(
                "Multi-chunk images require owned readback admission".into()
            ));
        }
        match self.consume_inflight_into_partial(admit, |_| None)? {
            Ok(Some((image, Some(guard), _))) => Some(Ok((image, guard))),
            Ok(Some((_, None, _))) | Ok(None) => Some(Err("Unexpected multi-chunk state".into())),
            Err(e) => Some(Err(e)),
        }
    }

    pub(in super::super::super) fn poll_owned_any<G: Send + Sync + 'static>(
        &mut self,
        admit: &mut impl FnMut(usize) -> Result<G, String>,
    ) -> Option<Result<(TraceImage, G), String>> {
        match self.consume_inflight_into_partial(admit, |g| Some(Box::new(g)))? {
            Ok(Some((image, Some(guard), _))) => Some(Ok((image, guard))),
            Ok(Some((image, None, Some(boxed)))) => match boxed.downcast::<G>() {
                Ok(g) => Some(Ok((image, *g))),
                Err(_) => Some(Err("Snapshot guard type mismatch across chunks".into())),
            },
            Ok(Some((_, None, None))) => Some(Err("Missing multi-chunk snapshot guard".into())),
            Ok(None) => None,
            Err(e) => Some(Err(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_chunks_charge_only_active_planes_and_fit_the_copy_budget() {
        for (debug_mode, catcher, bytes) in
            [(1, false, 20), (2, true, 20), (0, false, 44), (0, true, 56)]
        {
            let settings = TraceSettings {
                debug_mode,
                background_mode: 4,
                shadow_catcher: catcher
                    .then_some(cell_3d::render_recipe::ShadowCatcher { ground_height: 0. }),
                ..Default::default()
            };
            let layout = SnapshotLayout::new(settings);
            assert_eq!(layout.pixel_bytes, bytes);
            assert_eq!(layout.catcher, catcher && debug_mode == 0);
            assert_eq!(layout.guides, debug_mode == 0);
            let cap = layout.chunk_pixels() as usize;
            assert!(cap >= SNAPSHOT_CHUNK_PIXELS as usize);
            assert!(cap * bytes <= SNAPSHOT_CHUNK_BYTES);
            assert!((cap + 1) * bytes > SNAPSHOT_CHUNK_BYTES);
            assert_eq!(
                TraceImage::readback_layout_bytes_with_catcher(319, 243, debug_mode, catcher)
                    .unwrap(),
                size_of::<TraceImage>() + 319 * 243 * bytes,
            );
        }
    }

    #[test]
    fn snapshot_planes_preserve_hdr_coverage_per_pixel_spp_and_short_tail() {
        let mut part = PartialSnapshot {
            pixels: Vec::with_capacity(3),
            samples: Vec::with_capacity(3),
            albedo: Some(Vec::with_capacity(3)),
            normals: Some(Vec::with_capacity(3)),
            shadow_catcher: Some(Vec::with_capacity(3)),
            retained_bytes: 0,
            boxed_guard: None,
        };
        let pixels = [[50.25_f32, 0.5, 0.25, 1.], [0.1, 0.2, 0.3, 0.5], [0.; 4]];
        let samples = [65536_u32, 37, 0];
        let albedo = [[1_f32, 0.1, 0.25], [0.2, 0.3, 0.4], [0.; 3]];
        let normals = [[-1_f32, 0., 0.], [-0.2, 0.3, 0.1], [0.; 3]];
        let catcher = [[0_f32; 3], [1., 0.5, 0.25], [2., 0.5, 1.]];
        for range in [0..2, 2..3] {
            let mut words = Vec::<u32>::new();
            words.extend_from_slice(bytemuck::cast_slice(&pixels[range.clone()]));
            words.extend_from_slice(&samples[range.clone()]);
            for plane in [&albedo, &normals, &catcher] {
                words.extend_from_slice(bytemuck::cast_slice(&plane[range.clone()]));
            }
            part.append_planes(bytemuck::cast_slice(&words), range.len());
        }
        assert_eq!(part.pixels, pixels);
        assert_eq!(part.samples, samples);
        assert_eq!(part.albedo.unwrap(), albedo);
        assert_eq!(part.normals.unwrap(), normals);
        assert_eq!(part.shadow_catcher.unwrap(), catcher);
    }
}
