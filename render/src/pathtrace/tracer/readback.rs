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

pub struct ReadbackTicket {
    pub generation: u64,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) epoch: u32,
    pub(super) camera: TraceCamera,
    pub(super) settings: TraceSettings,
    pub(super) total_pixels: u32,
    pub(super) next_offset: u32,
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

    pub(in super::super::super) fn encoded_identity(&self) -> super::super::job_work::EncodedReadbackWork {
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
            raw_bytes: count * SNAPSHOT_RECORD_BYTES as u64,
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
        let has_guides = self.settings.debug_mode == 0;
        let has_catcher = self.settings.debug_mode == 0
            && self.settings.background_mode != 0
            && self.settings.shadow_catcher.is_some();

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
        let records: &[SnapshotPixelRecordGpu] =
            bytemuck::cast_slice(&mapped[..chunk.pixel_count as usize * SNAPSHOT_RECORD_BYTES]);
        let part = self.partial.as_mut().expect("initialized partial snapshot");
        debug_assert_eq!(part.pixels.len(), chunk.pixel_offset as usize);
        for rec in records {
            let cov = rec.rgba[3].clamp(0.0, 1.0);
            part.pixels
                .push([rec.rgba[0], rec.rgba[1], rec.rgba[2], cov]);
            part.samples.push(rec.albedo_spp[3]);
            if let Some(alb) = &mut part.albedo {
                alb.push([
                    f32::from_bits(rec.albedo_spp[0]).clamp(0.0, cov),
                    f32::from_bits(rec.albedo_spp[1]).clamp(0.0, cov),
                    f32::from_bits(rec.albedo_spp[2]).clamp(0.0, cov),
                ]);
            }
            if let Some(nrm) = &mut part.normals {
                nrm.push([
                    rec.normal_pad[0].clamp(-cov, cov),
                    rec.normal_pad[1].clamp(-cov, cov),
                    rec.normal_pad[2].clamp(-cov, cov),
                ]);
            }
            if let Some(cat) = &mut part.shadow_catcher {
                let cu = rec.catcher_pad[0].max(0.0);
                let cb = rec.catcher_pad[1].clamp(0.0, cu);
                let cc = rec.catcher_pad[2].clamp(0.0, (1.0 - cov).max(0.0));
                cat.push([cu, cb, cc]);
            }
        }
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
        if self.total_pixels > SNAPSHOT_CHUNK_PIXELS {
            return Some(Err(
                "Images exceeding 131072 pixels require owned readback admission".into(),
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

