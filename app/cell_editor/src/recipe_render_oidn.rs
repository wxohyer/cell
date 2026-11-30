//! One explicit native CLI denoiser. Shared render owns every filtering operation.
//! Rust owner accounting here remains a known subset; SDK/runtime storage is unknown.
use cell_3d::render_recipe::RecipeDenoise;
use cell_storage::CancellationToken;
use render::pathtrace::tracer::TraceImage;
use serde::Serialize;
use std::{
    alloc::Layout,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

const WAIT_SLICE: Duration = Duration::from_millis(10);
const PATH_CAP: usize = 8192; // same explicit native selector envelope as CLI option values

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RawTag {
    pub epoch: u32,
    pub snapshot: u64,
    pub width: u32,
    pub height: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Forecast {
    pub raw_bytes: u64,
    pub worker_old_bytes: u64,
    pub worker_next_bytes: u64,
    pub output_bytes: u64,
}
impl Forecast {
    /// Worker inline/startup was reserved before thread creation. Only payload
    /// growth is additional here; no old payload can be freed before reallocation.
    pub(super) fn phase_bytes(self, worker_inline: u64) -> Result<u64, String> {
        let old = self
            .worker_old_bytes
            .checked_sub(worker_inline)
            .ok_or("OIDN old layout below inline")?;
        let next = self
            .worker_next_bytes
            .checked_sub(worker_inline)
            .ok_or("OIDN next layout below inline")?;
        add(&[
            self.raw_bytes,
            old,
            if next > old { next } else { 0 },
            self.output_bytes,
        ])
    }
}
#[derive(Clone, Debug, Serialize)]
pub(super) struct DenoiseReport {
    pub requested_mode: RecipeDenoise,
    pub applied_mode: RecipeDenoise,
    pub backend: &'static str,
    pub canonical_library_path: PathBuf,
    /// Hash of the selected file, not an attestation of all loaded SDK modules.
    pub observed_library_file_sha256: String,
    pub setup_seconds: f64,
    pub auxiliary_passes: u8,
    pub auxiliary_seconds: f64,
    pub beauty_seconds: f64,
    pub total_seconds: f64,
    pub worker_rust_forecast_bytes: u64,
    pub worker_rust_retained_bytes: u64,
    pub returned_image_bytes: u64,
    pub raw_epoch: u32,
    pub raw_snapshot_serial: u64,
    pub sdk_memory_coverage: &'static str,
}
pub(super) struct Output {
    pub image: Arc<TraceImage>,
    pub report: DenoiseReport,
}
#[cfg(any(test, feature = "pathtrace-denoise-oidn"))]
#[derive(Clone)]
struct Identity {
    path: PathBuf,
    hash: String,
}
#[cfg(any(test, feature = "pathtrace-denoise-oidn"))]
#[derive(Clone, Copy, Default)]
struct Statistics {
    auxiliary_passes: u8,
    auxiliary_seconds: f64,
    beauty_seconds: f64,
}
/// Construct E inside its owner thread; E deliberately has no Send bound.
#[cfg(any(test, feature = "pathtrace-denoise-oidn"))]
trait Engine: 'static {
    fn identity(&self) -> Identity;
    fn retained(&self) -> Result<u64, String>;
    fn forecast(&self, image: &TraceImage) -> Result<u64, String>;
    fn run(
        &mut self,
        image: &TraceImage,
        cancel: &AtomicBool,
        mode: RecipeDenoise,
    ) -> Result<TraceImage, String>;
    fn statistics(&self) -> Statistics;
}
#[cfg(feature = "pathtrace-denoise-oidn")]
struct RealEngine {
    worker: render::pathtrace::denoise_oidn::OidnWorker,
    identity: Identity,
}
#[cfg(feature = "pathtrace-denoise-oidn")]
impl RealEngine {
    fn load(path: PathBuf, cancel: &AtomicBool) -> Result<Self, String> {
        use sha2::{Digest, Sha256};
        use std::io::Read;
        check_cancel(cancel)?;
        let path = std::fs::canonicalize(path).map_err(|e| format!("OIDN library path: {e}"))?;
        if path.capacity() > PATH_CAP || path.to_str().is_none() {
            return Err("OIDN canonical path exceeds the supported UTF-8 selector envelope".into());
        }
        let mut file = std::fs::File::open(&path).map_err(|e| format!("OIDN library open: {e}"))?;
        let mut digest = Sha256::new();
        let mut bytes = [0u8; 16 * 1024]; // execution-stack IO scratch, no image allocation
        loop {
            check_cancel(cancel)?;
            let n = file
                .read(&mut bytes)
                .map_err(|e| format!("OIDN library hash: {e}"))?;
            if n == 0 {
                break;
            }
            digest.update(&bytes[..n]);
        }
        let hash = format!("{:x}", digest.finalize());
        let backend = render::pathtrace::denoise_oidn::OidnBackend::load(&path)?;
        check_cancel(cancel)?;
        let worker = backend.worker()?;
        check_cancel(cancel)?;
        Ok(Self {
            worker,
            identity: Identity { path, hash },
        })
    }
}
#[cfg(feature = "pathtrace-denoise-oidn")]
impl Engine for RealEngine {
    fn identity(&self) -> Identity {
        self.identity.clone()
    }
    fn retained(&self) -> Result<u64, String> {
        Ok(self.worker.retained_buffer_bytes()? as u64)
    }
    fn forecast(&self, image: &TraceImage) -> Result<u64, String> {
        Ok(self.worker.forecast_buffer_bytes(image)? as u64)
    }
    fn run(
        &mut self,
        image: &TraceImage,
        cancel: &AtomicBool,
        mode: RecipeDenoise,
    ) -> Result<TraceImage, String> {
        self.worker.denoise_with_options(
            image,
            cancel,
            render::pathtrace::denoise_oidn::OidnOptions {
                prefilter_auxiliary: mode == RecipeDenoise::OidnPrefiltered,
            },
        )
    }
    fn statistics(&self) -> Statistics {
        self.worker
            .last_statistics()
            .map(|s| Statistics {
                auxiliary_passes: s.auxiliary_passes,
                auxiliary_seconds: s.auxiliary_seconds,
                beauty_seconds: s.beauty_seconds,
            })
            .unwrap_or_default()
    }
}

#[cfg_attr(not(any(test, feature = "pathtrace-denoise-oidn")), allow(dead_code))]
enum Command {
    Prepare { image: Arc<TraceImage>, tag: RawTag },
    Run(Forecast),
}
#[cfg_attr(not(any(test, feature = "pathtrace-denoise-oidn")), allow(dead_code))]
enum Event {
    Ready(u64),
    Forecast(Forecast),
    Finished,
}
pub(super) struct DenoiseWork {
    commands: Option<SyncSender<Command>>,
    events: Option<Receiver<Event>>,
    thread: Option<JoinHandle<Result<Output, String>>>,
    cancel: Arc<AtomicBool>,
    raw: Option<Arc<TraceImage>>,
    prepared: Option<Forecast>,
    worker_inline_bytes: u64,
    /// Retained with unknown work; this cannot be recycled before join.
    admitted_peak_bytes: u64,
}
fn add(values: &[u64]) -> Result<u64, String> {
    values.iter().try_fold(0u64, |sum, value| {
        sum.checked_add(*value)
            .ok_or_else(|| "OIDN Rust layout overflow".into())
    })
}
fn arc_bytes<T>() -> Result<u64, String> {
    let (layout, _) = Layout::new::<[AtomicUsize; 2]>()
        .extend(Layout::new::<T>())
        .map_err(|_| "OIDN Arc layout overflow")?;
    Ok(layout.pad_to_align().size() as u64)
}
pub(super) fn image_arc_bytes(image: &TraceImage, clone: bool) -> Result<u64, String> {
    let body = if clone {
        image.cloned_layout_bytes()?
    } else {
        image.retained_layout_bytes()?
    } as u64;
    add(&[
        body,
        arc_bytes::<TraceImage>()?
            .checked_sub(std::mem::size_of::<TraceImage>() as u64)
            .ok_or("OIDN Arc header underflow")?,
    ])
}
#[cfg(any(test, feature = "pathtrace-denoise-oidn"))]
fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        Err("OIDN cancelled".into())
    } else {
        Ok(())
    }
}
#[cfg(any(test, feature = "pathtrace-denoise-oidn"))]
fn validate_derived(raw: &TraceImage, output: &TraceImage) -> Result<(), String> {
    if (
        raw.width,
        raw.height,
        raw.epoch,
        raw.debug_mode,
        raw.background_mode,
    ) != (
        output.width,
        output.height,
        output.epoch,
        output.debug_mode,
        output.background_mode,
    ) || raw.samples != output.samples
        || raw.albedo != output.albedo
        || raw.normals != output.normals
        || raw.shadow_catcher != output.shadow_catcher
        || raw.invalid_samples != output.invalid_samples
        || raw.diagnostics != output.diagnostics
        || raw.pixels.len() != output.pixels.len()
        || raw
            .pixels
            .iter()
            .zip(&output.pixels)
            .any(|(a, b)| a[3].to_bits() != b[3].to_bits())
    {
        return Err("OIDN derived image changed raw identity, coverage, samples or guides".into());
    }
    output.validate_diagnostics()?;
    if output.pixels.iter().flatten().any(|v| !v.is_finite()) {
        return Err("OIDN derived image is non-finite".into());
    }
    Ok(())
}
#[cfg(any(test, feature = "pathtrace-denoise-oidn"))]
fn execute<E: Engine>(
    mut engine: E,
    mode: RecipeDenoise,
    cancel: &AtomicBool,
    commands: &Receiver<Command>,
    events: &SyncSender<Event>,
    setup_seconds: f64,
) -> Result<Output, String> {
    check_cancel(cancel)?;
    let old = engine.retained()?;
    events
        .send(Event::Ready(old))
        .map_err(|_| "OIDN Host disconnected during setup")?;
    let (raw, tag) = match commands
        .recv()
        .map_err(|_| "OIDN Host disconnected before input")?
    {
        Command::Prepare { image, tag } => (image, tag),
        _ => return Err("OIDN command out of sequence".into()),
    };
    check_cancel(cancel)?;
    if (tag.epoch, tag.width, tag.height) != (raw.epoch, raw.width, raw.height)
        || raw.debug_mode != 0
    {
        return Err("OIDN raw identity or Beauty mode mismatch".into());
    }
    raw.validate_diagnostics()?;
    let plan = Forecast {
        raw_bytes: image_arc_bytes(&raw, false)?,
        worker_old_bytes: old,
        worker_next_bytes: engine.forecast(&raw)?,
        output_bytes: image_arc_bytes(&raw, true)?,
    };
    events
        .send(Event::Forecast(plan))
        .map_err(|_| "OIDN Host disconnected before admission")?;
    match commands
        .recv()
        .map_err(|_| "OIDN Host disconnected before grant")?
    {
        Command::Run(grant) if grant == plan => (),
        _ => return Err("OIDN grant differs from prepared layout".into()),
    }
    check_cancel(cancel)?;
    let started = Instant::now();
    let image = engine.run(&raw, cancel, mode)?;
    check_cancel(cancel)?;
    validate_derived(&raw, &image)?;
    let actual = engine.retained()?;
    let output_bytes = image_arc_bytes(&image, false)?;
    if actual > plan.worker_next_bytes || output_bytes > plan.output_bytes {
        return Err("OIDN actual Rust capacity exceeds admitted layout".into());
    }
    let statistics = engine.statistics();
    let identity = engine.identity();
    let report = DenoiseReport {
        requested_mode: mode,
        applied_mode: mode,
        backend: "oidn-cpu",
        canonical_library_path: identity.path,
        observed_library_file_sha256: identity.hash,
        setup_seconds,
        auxiliary_passes: statistics.auxiliary_passes,
        auxiliary_seconds: statistics.auxiliary_seconds,
        beauty_seconds: statistics.beauty_seconds,
        total_seconds: setup_seconds + started.elapsed().as_secs_f64(),
        worker_rust_forecast_bytes: plan.worker_next_bytes,
        worker_rust_retained_bytes: actual,
        returned_image_bytes: output_bytes,
        raw_epoch: tag.epoch,
        raw_snapshot_serial: tag.snapshot,
        sdk_memory_coverage: "unknown_sdk_filters_weights_threads_not_in_rust_layout",
    };
    drop(engine); // filter/device/library owner finishes on this same thread before completion
    Ok(Output {
        image: Arc::new(image),
        report,
    })
}
impl DenoiseWork {
    pub(super) fn initial_worker_inline_bytes() -> u64 {
        #[cfg(feature = "pathtrace-denoise-oidn")]
        {
            std::mem::size_of::<render::pathtrace::denoise_oidn::OidnWorker>() as u64
        }
        #[cfg(not(feature = "pathtrace-denoise-oidn"))]
        {
            0
        }
    }
    pub(super) fn startup_known_bytes() -> Result<u64, String> {
        #[cfg(feature = "pathtrace-denoise-oidn")]
        let worker = std::mem::size_of::<render::pathtrace::denoise_oidn::OidnWorker>() as u64;
        #[cfg(not(feature = "pathtrace-denoise-oidn"))]
        let worker = 0;
        // Bounded path copies: selected/closure, canonical, Core API owner and final report.
        // Channel/JoinHandle private runtime allocations remain an explicit coverage gap.
        add(&[
            std::mem::size_of::<Self>() as u64,
            std::mem::size_of::<Command>() as u64,
            std::mem::size_of::<Event>() as u64,
            arc_bytes::<AtomicBool>()?,
            worker,
            4 * PATH_CAP as u64,
            2 * 64,
        ])
    }
    pub(super) fn start(
        path: PathBuf,
        mode: RecipeDenoise,
        admitted_peak_bytes: u64,
    ) -> Result<Self, String> {
        if !path.is_absolute() || path.capacity() > PATH_CAP || mode == RecipeDenoise::Off {
            return Err(
                "OIDN requires an explicit absolute bounded library path and saved OIDN mode"
                    .into(),
            );
        }
        #[cfg(feature = "pathtrace-denoise-oidn")]
        {
            Self::spawn(mode, admitted_peak_bytes, move |cancel| {
                RealEngine::load(path, cancel)
            })
        }
        #[cfg(not(feature = "pathtrace-denoise-oidn"))]
        {
            let _ = admitted_peak_bytes;
            Err("OIDN requires the pathtrace-denoise-oidn feature".into())
        }
    }
    #[cfg(any(test, feature = "pathtrace-denoise-oidn"))]
    fn spawn<E: Engine, F>(
        mode: RecipeDenoise,
        admitted_peak_bytes: u64,
        factory: F,
    ) -> Result<Self, String>
    where
        F: FnOnce(&AtomicBool) -> Result<E, String> + Send + 'static,
    {
        let (send_command, commands) = mpsc::sync_channel(1);
        let (send_event, events) = mpsc::sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let owned_cancel = cancel.clone();
        let thread = std::thread::Builder::new()
            .name("cell.recipe.oidn".into())
            .spawn(move || {
                let result = (|| {
                    let started = Instant::now();
                    let engine = factory(&owned_cancel)?;
                    execute(
                        engine,
                        mode,
                        &owned_cancel,
                        &commands,
                        &send_event,
                        started.elapsed().as_secs_f64(),
                    )
                })();
                let _ = send_event.send(Event::Finished);
                #[cfg(test)]
                tests::after_finished();
                result
            })
            .map_err(|e| format!("OIDN worker spawn: {e}"))?;
        Ok(Self {
            commands: Some(send_command),
            events: Some(events),
            thread: Some(thread),
            cancel,
            raw: None,
            prepared: None,
            worker_inline_bytes: 0,
            admitted_peak_bytes,
        })
    }
    pub(super) fn unfinished(&self) -> bool {
        self.thread.is_some()
    }
    pub(super) fn admitted_peak_bytes(&self) -> u64 {
        self.admitted_peak_bytes
    }
    pub(super) fn cancel(&mut self) {
        self.cancel.store(true, Ordering::Release);
        self.commands.take();
        self.events.take(); // unblock worker send as well as recv before join
    }
    fn event(&mut self, cancel: &CancellationToken, deadline: Instant) -> Result<Event, String> {
        loop {
            if cancel.is_cancelled() || Instant::now() >= deadline {
                self.cancel();
                return Err("OIDN cancelled or cooperative deadline expired".into());
            }
            match self
                .events
                .as_ref()
                .ok_or("OIDN event channel closed")?
                .recv_timeout(WAIT_SLICE.min(deadline.saturating_duration_since(Instant::now())))
            {
                Ok(event) => return Ok(event),
                Err(mpsc::RecvTimeoutError::Timeout) => (),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("OIDN worker disconnected; original handle requires drain".into());
                }
            }
        }
    }
    fn joined(&mut self) -> Result<Output, String> {
        let thread = self.thread.take().ok_or("OIDN worker already joined")?;
        let result = thread.join().map_err(|panic| {
            if let Some(message) = panic.downcast_ref::<String>() {
                format!("OIDN worker panicked: {message}")
            } else if let Some(message) = panic.downcast_ref::<&str>() {
                format!("OIDN worker panicked: {message}")
            } else {
                "OIDN worker panicked with a non-text payload".into()
            }
        })?;
        self.raw = None;
        self.prepared = None;
        result
    }
    fn wait_join(
        &mut self,
        cancel: &CancellationToken,
        deadline: Instant,
    ) -> Result<Output, String> {
        while self
            .thread
            .as_ref()
            .is_some_and(|thread| !thread.is_finished())
        {
            if cancel.is_cancelled() || Instant::now() >= deadline {
                self.cancel();
                return Err("OIDN worker has not joined after cancellation/deadline".into());
            }
            std::thread::sleep(WAIT_SLICE);
        }
        self.joined()
    }
    pub(super) fn wait_ready(
        &mut self,
        cancel: &CancellationToken,
        deadline: Instant,
    ) -> Result<u64, String> {
        match self.event(cancel, deadline)? {
            Event::Ready(bytes) => {
                self.worker_inline_bytes = bytes;
                Ok(bytes)
            }
            Event::Finished => self
                .wait_join(cancel, deadline)
                .and_then(|_| Err("OIDN completed without setup receipt".into())),
            _ => Err("OIDN setup event out of sequence".into()),
        }
    }
    pub(super) fn prepare(
        &mut self,
        raw: Arc<TraceImage>,
        snapshot: u64,
        cancel: &CancellationToken,
        deadline: Instant,
    ) -> Result<Forecast, String> {
        if self.raw.is_some() {
            return Err("OIDN worker accepts one raw request only".into());
        }
        let tag = RawTag {
            epoch: raw.epoch,
            snapshot,
            width: raw.width,
            height: raw.height,
        };
        self.raw = Some(raw.clone());
        self.commands
            .as_ref()
            .ok_or("OIDN command channel closed")?
            .try_send(Command::Prepare { image: raw, tag })
            .map_err(|_| "OIDN prepare command could not be queued")?;
        match self.event(cancel, deadline)? {
            Event::Forecast(plan) => {
                self.prepared = Some(plan);
                Ok(plan)
            }
            Event::Finished => self
                .wait_join(cancel, deadline)
                .and_then(|_| Err("OIDN completed before grant".into())),
            _ => Err("OIDN forecast event out of sequence".into()),
        }
    }
    pub(super) fn worker_inline_bytes(&self) -> u64 {
        self.worker_inline_bytes
    }
    pub(super) fn run_after_admission(
        &mut self,
        admitted_peak_bytes: u64,
        cancel: &CancellationToken,
        deadline: Instant,
    ) -> Result<Output, String> {
        let plan = self
            .prepared
            .take()
            .ok_or("OIDN has no prepared forecast")?;
        self.admitted_peak_bytes = self.admitted_peak_bytes.max(admitted_peak_bytes);
        self.commands
            .as_ref()
            .ok_or("OIDN command channel closed")?
            .try_send(Command::Run(plan))
            .map_err(|_| "OIDN grant could not be queued")?;
        match self.event(cancel, deadline)? {
            Event::Finished => self.wait_join(cancel, deadline),
            _ => Err("OIDN completion event out of sequence".into()),
        }
    }
    /// A false result retains the handle, raw and charge; no detached thread.
    pub(super) fn try_drain(&mut self, grace: Duration) -> Result<bool, String> {
        self.cancel();
        let end = Instant::now()
            .checked_add(grace)
            .ok_or("OIDN drain deadline overflow")?;
        while self
            .thread
            .as_ref()
            .is_some_and(|thread| !thread.is_finished())
        {
            if Instant::now() >= end {
                return Ok(false);
            }
            std::thread::sleep(WAIT_SLICE);
        }
        if self.thread.is_some() {
            let _ = self.joined()?;
        }
        Ok(true)
    }
}
impl Drop for DenoiseWork {
    fn drop(&mut self) {
        self.cancel();
        // Synchronous native calls may outlive a cooperative deadline. Explicit
        // retained failure lets callers retry; dropping it must never detach.
        if self.thread.is_some() {
            let _ = self.joined();
        }
    }
}

#[cfg(test)]
#[path = "recipe_render_oidn_tests.rs"]
mod tests;
