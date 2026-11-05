//! 分块快照由 Host 的有限批次驱动；完整图像与准入凭据同寿命。
use super::*;
use std::{any::Any, sync::atomic::AtomicBool};

mod image;
use image::ImageBuilder;

const STAGING_BYTES: u64 = 8 * 1024 * 1024;
const CHUNK_PIXELS: u32 = (STAGING_BYTES / ACCUMULATION_PIXEL_BYTES as u64) as u32;
type OwnedGuard = Box<dyn Any + Send + Sync>;

impl TraceImage {
    /// 完整图像加跨帧 guard 的堆载荷；小图沿用单次解码，不分配 guard box。
    pub fn owned_readback_layout_bytes<G>(
        width: u32,
        height: u32,
        debug_mode: u32,
        shadow_catcher: bool,
    ) -> Result<usize, String> {
        let bytes = Self::readback_layout_bytes_with_catcher(
            width,
            height,
            debug_mode,
            shadow_catcher,
        )?;
        let guard = if u64::from(width) * u64::from(height) > u64::from(CHUNK_PIXELS) {
            std::mem::size_of::<G>()
        } else {
            0
        };
        bytes
            .checked_add(guard)
            .ok_or("Snapshot admission layout overflow".into())
    }
}

struct SnapshotLock(Arc<AtomicBool>);
impl SnapshotLock {
    fn acquire(lock: &Arc<AtomicBool>) -> Result<Self, String> {
        lock.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| "Another snapshot is already freezing this accumulation")?;
        Ok(Self(lock.clone()))
    }
}
impl Drop for SnapshotLock {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

struct AdmittedImage {
    // 数组先释放，随后才归还准入额度；最终图像本身不持有预算 owner。
    builder: ImageBuilder,
    guard: OwnedGuard,
    bytes: usize,
}

pub(super) struct SnapshotReadback {
    origin: ReadbackOrigin,
    configuration: Option<(TraceCamera, TraceSettings)>,
    expected_spp: Option<u32>,
    next_pixel: u32,
    chunk_pixels: u32,
    output: Option<AdmittedImage>,
    _lock: SnapshotLock,
}

impl ReadbackTicket {
    /// 当前真实复制的身份；分块 ticket 每次编码更新 generation 和字节数。
    pub fn encoded_identity(&self) -> crate::pathtrace::job_work::EncodedReadbackWork {
        crate::pathtrace::job_work::EncodedReadbackWork {
            ticket_generation: self.generation,
            epoch: self.epoch,
            width: self.width,
            height: self.height,
            raw_bytes: self.snapshot.as_ref().map_or(self.buffer.size(), |snapshot| {
                u64::from(snapshot.chunk_pixels) * ACCUMULATION_PIXEL_BYTES as u64
            }),
            requires_verified_sweep: self.validation_origin.is_some(),
        }
    }
    pub fn signal(&self) -> Arc<GpuReadbackSignal> {
        self.signal.clone()
    }
    pub(in crate::pathtrace) fn needs_snapshot_chunk(&self) -> bool {
        self.consumed
            && self
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.next_pixel < self.width * self.height)
    }
    pub(in crate::pathtrace) fn retained_snapshot_bytes(&self) -> u64 {
        self.snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.output.as_ref())
            .map_or(0, |output| output.bytes as u64)
    }
    pub(super) fn validate_snapshot_origin(
        &self,
        tracer: &PathTracer,
        camera: TraceCamera,
        settings: TraceSettings,
        size: (u32, u32),
    ) -> Result<(), String> {
        let Some(snapshot) = &self.snapshot else {
            return Ok(());
        };
        let origin = &snapshot.origin;
        if !Arc::ptr_eq(&origin.owner, &tracer.scene_uses)
            || origin.epoch != tracer.epoch
            || origin.mutation != tracer.publication_validation.mutation()
            || (origin.width, origin.height) != tracer.size()
            || tracer.size() != size
            || tracer.configuration != snapshot.configuration
            || snapshot
                .configuration
                .is_some_and(|frozen| frozen != (camera, settings))
            || snapshot.expected_spp != tracer.expected_validation_spp()
        {
            return Err("Chunked snapshot belongs to a stale owner, view or sweep".into());
        }
        Ok(())
    }
    fn layout_bytes(&self) -> Result<usize, String> {
        TraceImage::readback_layout_bytes_with_catcher(
            self.width,
            self.height,
            self.debug_mode,
            self.shadow_catcher,
        )
    }
    fn builder(&self) -> Result<ImageBuilder, String> {
        ImageBuilder::new(
            self.width,
            self.height,
            self.epoch,
            self.debug_mode,
            self.background_mode,
            self.shadow_catcher,
        )
    }
    /// Never blocks; the caller polls the device or processes the browser event loop.
    pub fn poll(&mut self) -> Option<Result<TraceImage, String>> {
        self.poll_with_admission(|_| Ok(()))
            .map(|result| result.map(|(image, ())| image))
    }
    /// 单次小图 API 保留任意生命周期的 G；跨帧大图必须使用 owned 入口。
    pub fn poll_with_admission<G>(
        &mut self,
        admit: impl FnOnce(usize) -> Result<G, String>,
    ) -> Option<Result<(TraceImage, G), String>> {
        if self.consumed {
            return None;
        }
        let result = self.result.lock().unwrap_or_else(|e| e.into_inner()).take()?;
        self.consumed = true;
        if let Err(error) = result {
            self.snapshot = None;
            return Some(Err(error.to_string()));
        }
        let decoded = (|| {
            if self.snapshot.is_some() {
                return Err("Chunked snapshots require owned image admission".into());
            }
            let view = self
                .buffer
                .slice(..)
                .get_mapped_range()
                .map_err(|error| format!("trace readback range failed: {error}"))?;
            if view.len() != self.width as usize * self.height as usize * ACCUMULATION_PIXEL_BYTES {
                return Err("CPU readback byte count mismatch".into());
            }
            let guard = admit(self.layout_bytes()?)?;
            let mut builder = self.builder()?;
            builder.append(&view)?;
            Ok((builder.finish()?, guard))
        })();
        self.buffer.unmap();
        self.snapshot = None;
        Some(decoded)
    }
    pub(in crate::pathtrace) fn poll_owned_with_admission<G: Any + Send + Sync>(
        &mut self,
        admit: impl FnOnce(usize) -> Result<G, String>,
    ) -> Option<Result<(TraceImage, G), String>> {
        if self.snapshot.is_none() {
            return self.poll_with_admission(admit);
        }
        if self.consumed {
            return None;
        }
        let result = self.result.lock().unwrap_or_else(|e| e.into_inner()).take()?;
        self.consumed = true;
        if let Err(error) = result {
            self.snapshot = None;
            return Some(Err(error.to_string()));
        }
        let decoded = (|| {
            let view = self
                .buffer
                .slice(..)
                .get_mapped_range()
                .map_err(|error| format!("snapshot chunk range failed: {error}"))?;
            if self.snapshot.as_ref().unwrap().output.is_none() {
                let bytes = TraceImage::owned_readback_layout_bytes::<G>(
                    self.width,
                    self.height,
                    self.debug_mode,
                    self.shadow_catcher,
                )?;
                let guard = admit(bytes)?;
                let builder = self.builder()?;
                self.snapshot.as_mut().unwrap().output = Some(AdmittedImage {
                    builder,
                    guard: Box::new(guard),
                    bytes,
                });
            }
            let snapshot = self.snapshot.as_mut().unwrap();
            let output = snapshot.output.as_mut().unwrap();
            if !output.guard.is::<G>() {
                return Err("Snapshot admission guard type changed between chunks".into());
            }
            let bytes = snapshot.chunk_pixels as usize * ACCUMULATION_PIXEL_BYTES;
            if bytes > view.len() {
                return Err("Snapshot chunk exceeds mapped bytes".into());
            }
            output.builder.append(&view[..bytes])?;
            snapshot.next_pixel += snapshot.chunk_pixels;
            if snapshot.next_pixel < self.width * self.height {
                return Ok(None);
            }
            let AdmittedImage { builder, guard, .. } = snapshot.output.take().unwrap();
            let image = builder.finish()?;
            match guard.downcast::<G>() {
                Ok(guard) => Ok(Some((image, *guard))),
                Err(guard) => {
                    drop(image);
                    drop(guard);
                    Err("Snapshot admission guard type changed".into())
                }
            }
        })();
        self.buffer.unmap();
        match decoded {
            Ok(None) => None,
            Ok(Some(image)) => {
                self.snapshot = None;
                Some(Ok(image))
            }
            Err(error) => {
                self.snapshot = None;
                Some(Err(error))
            }
        }
    }
    pub(in crate::pathtrace) fn requires_verified_sweep(&self) -> bool {
        self.validation_origin.is_some()
    }
    fn verify_image<G>(
        &self,
        image_and_guard: (TraceImage, G),
        expected_spp: u32,
    ) -> Result<(TraceImage, G, VerifiedSweepProof), String> {
        let image = &image_and_guard.0;
        image.validate_diagnostics()?;
        if image.pixels.iter().flatten().any(|v| !v.is_finite()) {
            return Err("Validated snapshot contains nonfinite radiance".into());
        }
        if expected_spp == 0 || image.samples.iter().any(|spp| *spp != expected_spp) {
            return Err("Readback is not the requested completed whole sweep".into());
        }
        let origin = self
            .validation_origin
            .as_ref()
            .ok_or("Readback has no verified snapshot origin")?;
        Ok((
            image_and_guard.0,
            image_and_guard.1,
            origin.verified(expected_spp),
        ))
    }
    pub(in crate::pathtrace) fn poll_verified_with_admission<G>(
        &mut self,
        expected_spp: u32,
        admit: impl FnOnce(usize) -> Result<G, String>,
    ) -> Option<Result<(TraceImage, G, VerifiedSweepProof), String>> {
        let result = self.poll_with_admission(admit)?;
        Some(result.and_then(|image| self.verify_image(image, expected_spp)))
    }
    pub(in crate::pathtrace) fn poll_verified_owned_with_admission<G: Any + Send + Sync>(
        &mut self,
        expected_spp: u32,
        admit: impl FnOnce(usize) -> Result<G, String>,
    ) -> Option<Result<(TraceImage, G, VerifiedSweepProof), String>> {
        let result = self.poll_owned_with_admission(admit)?;
        Some(result.and_then(|image| self.verify_image(image, expected_spp)))
    }
    /// 旧视图只退休当前 map；已解码的私有数组和 guard 一同释放。
    pub fn retire_without_decode(&mut self) -> Option<Result<(), String>> {
        if self.consumed {
            return self.snapshot.take().map(|_| Ok(()));
        }
        let result = self.result.lock().unwrap_or_else(|e| e.into_inner()).take()?;
        self.consumed = true;
        if result.is_ok() {
            self.buffer.unmap();
        }
        self.snapshot = None;
        Some(result.map_err(|error| error.to_string()))
    }
}

impl PathTracer {
    fn snapshot_origin(&self) -> ReadbackOrigin {
        ReadbackOrigin {
            owner: self.scene_uses.clone(),
            epoch: self.epoch,
            mutation: self.publication_validation.mutation(),
            width: self.width,
            height: self.height,
        }
    }
    pub(in crate::pathtrace) fn encode_job_readback(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
    ) -> Result<ReadbackTicket, String> {
        self.encode_snapshot_readback(encoder, pins, budget, true)
    }
    pub(super) fn encode_snapshot_readback(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
        allow_chunks: bool,
    ) -> Result<ReadbackTicket, String> {
        self.check_static_recipe_frame(budget)?;
        if self.instance_refit_pending() {
            return Err("Instance refit is pending; readback is gated".into());
        }
        if self.requires_verified_sweeps() && !self.can_encode_validation_readback() {
            return Err("Readback requires a completed sweep and retired prior scene uses".into());
        }
        let pixels = self.width * self.height;
        let chunked = pixels > CHUNK_PIXELS;
        if chunked && !allow_chunks {
            return Err("Snapshot exceeds 8 MiB; use RenderJob with owned image admission".into());
        }
        if self.snapshot_locked.load(Ordering::Acquire) {
            return Err("Another snapshot is already freezing this accumulation".into());
        }
        let signal = budget
            .create_readback_signal()
            .map_err(|error| error.to_string())?;
        let snapshot = if chunked {
            Some(SnapshotReadback {
                origin: self.snapshot_origin(),
                // 未采样的零 SPP 图也可冻结；配置建立同样受快照锁约束。
                configuration: self.configuration,
                expected_spp: self.expected_validation_spp(),
                next_pixel: 0,
                chunk_pixels: self.accumulation_slice(0, CHUNK_PIXELS)?.pixel_count,
                output: None,
                _lock: SnapshotLock::acquire(&self.snapshot_locked)?,
            })
        } else {
            None
        };
        self.pin(pins)?;
        let size = u64::from(pixels.min(CHUNK_PIXELS)) * ACCUMULATION_PIXEL_BYTES as u64;
        let buffer = allocate_buffer(
            &self.domain,
            &self.consumer,
            size,
            wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            ResourceClass::Readback,
            "raytrace bounded snapshot staging",
        )?;
        pins.retain_resource(&buffer.lease)
            .map_err(|error| error.to_string())?;
        let count = snapshot
            .as_ref()
            .map_or(pixels, |snapshot| snapshot.chunk_pixels);
        self.copy_snapshot_pixels(encoder, &buffer.buffer, 0, count)?;
        let result = Arc::new(Mutex::new(None));
        budget
            .register_readback(signal.clone())
            .map_err(|error| error.to_string())?;
        encoder.map_buffer_on_submit(
            &buffer.buffer,
            wgpu::MapMode::Read,
            ..,
            map_completion(MapGuard {
                result: result.clone(),
                signal: signal.clone(),
                finished: false,
            }),
        );
        self.track_scene_use(encoder)?;
        Ok(ReadbackTicket {
            buffer: buffer.buffer,
            _lease: buffer.lease,
            result,
            signal,
            width: self.width,
            height: self.height,
            consumed: false,
            generation: NEXT_READBACK.fetch_add(1, Ordering::Relaxed),
            epoch: self.epoch,
            debug_mode: self.configuration.map_or(0, |(_, s)| s.debug_mode),
            background_mode: self.configuration.map_or(0, |(_, s)| s.background_mode),
            shadow_catcher: self
                .configuration
                .is_some_and(|(_, s)| s.shadow_catcher.is_some()),
            validation_origin: self
                .requires_verified_sweeps()
                .then(|| self.snapshot_origin()),
            summary_spp: None,
            snapshot,
        })
    }
    fn copy_snapshot_pixels(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        staging: &wgpu::Buffer,
        first: u32,
        count: u32,
    ) -> Result<(), String> {
        let mut copied = 0;
        while copied < count {
            let slice = self.accumulation_slice(first + copied, count - copied)?;
            let stride = ACCUMULATION_PIXEL_BYTES as u64;
            encoder.copy_buffer_to_buffer(
                slice.buffer,
                u64::from(slice.local_pixel) * stride,
                staging,
                u64::from(copied) * stride,
                u64::from(slice.pixel_count) * stride,
            );
            copied += slice.pixel_count;
        }
        Ok(())
    }
    pub(in crate::pathtrace) fn encode_snapshot_chunk(
        &self,
        ticket: &mut ReadbackTicket,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
    ) -> Result<(), String> {
        self.check_static_recipe_frame(budget)?;
        if !ticket.needs_snapshot_chunk() {
            return Err("Snapshot is not ready for another chunk".into());
        }
        let snapshot = ticket.snapshot.as_ref().unwrap();
        let (camera, settings) = snapshot.configuration.unwrap_or_default();
        ticket.validate_snapshot_origin(self, camera, settings, self.size())?;
        let first = snapshot.next_pixel;
        let count = self.accumulation_slice(first, CHUNK_PIXELS)?.pixel_count;
        let signal = budget
            .create_readback_signal()
            .map_err(|error| error.to_string())?;
        self.pin(pins)?;
        pins.retain_resource(&ticket._lease)
            .map_err(|error| error.to_string())?;
        budget
            .register_readback(signal.clone())
            .map_err(|error| error.to_string())?;
        // 前一块已 unmap，复用同一个 staging，峰值不会短暂变成两个 8 MiB。
        self.copy_snapshot_pixels(encoder, &ticket.buffer, first, count)?;
        ticket.snapshot.as_mut().unwrap().chunk_pixels = count;
        ticket.consumed = false;
        ticket.signal = signal.clone();
        ticket.generation = NEXT_READBACK.fetch_add(1, Ordering::Relaxed);
        encoder.map_buffer_on_submit(
            &ticket.buffer,
            wgpu::MapMode::Read,
            ..,
            map_completion(MapGuard {
                result: ticket.result.clone(),
                signal,
                finished: false,
            }),
        );
        self.track_scene_use(encoder)?;
        Ok(())
    }
}
