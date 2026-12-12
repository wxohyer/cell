//! Optional final pass for the transient model viewport. Keep the GPU front live
//! through readback, filtering and upload. The Host owns wgpu submissions.
//! Metal OIDN shares the host queue and holds admission through synchronous completion.
#[cfg(target_os = "macos")]
#[path = "model_oidn/metal.rs"]
mod metal;
use super::{Active, TraceImage, TraceRecipePreview, Wake};
use render::pathtrace::denoise_oidn::{OidnBackend, OidnWorker};
use std::{
    path::PathBuf,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
};

static LIBRARY: OnceLock<PathBuf> = OnceLock::new();

/// The native host chooses a trusted location before opening a project. No scene,
/// recipe or preview field can name a library. Loading happens on the worker.
pub fn configure_model_oidn(path: PathBuf) {
    if path.is_absolute() {
        let _ = LIBRARY.set(path);
    }
}
pub fn model_oidn_available() -> bool {
    LIBRARY.get().is_some()
}

#[derive(Default, PartialEq, Eq, Debug)]
enum Stage {
    #[default]
    Idle,
    Reading(u64),
    Draining,
    Filtering,
    Uploading(Backend),
    Displayed(Backend),
    Fallback(&'static str),
}

#[derive(Default)]
pub(super) struct FinalPass {
    stage: Stage,
    worker: Option<Worker>,
    #[cfg(target_os = "macos")]
    metal: Option<metal::Preparation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Backend {
    Cpu,
    #[cfg(target_os = "macos")]
    Metal,
}

type Outcome = Result<(TraceImage, Backend), String>;

struct Worker {
    cancel: Arc<AtomicBool>,
    rx: Receiver<Outcome>,
    reserved: u64,
    retirement: Arc<Retirement>,
}

// A tab can disappear during a native call. Transfer its reservation from the
// document ledger to this process-wide sum until the last owner drops it.
static RETIRED_BYTES: AtomicU64 = AtomicU64::new(0);

pub fn retired_model_oidn_bytes() -> u64 {
    RETIRED_BYTES.load(Ordering::Acquire)
}

#[derive(Default)]
struct Retirement(AtomicU64);

impl Drop for Retirement {
    fn drop(&mut self) {
        RETIRED_BYTES.fetch_sub(*self.0.get_mut(), Ordering::AcqRel);
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        RETIRED_BYTES.fetch_add(self.reserved, Ordering::AcqRel);
        self.retirement.0.store(self.reserved, Ordering::Release);
    }
}

// The worker takes sole ownership of the CPU snapshot and binds its planes
// directly. The SDK's own scratch space is outside Rust's layout counters.
fn peak_bytes([w, h]: [u32; 2], catcher: bool) -> Result<u64, String> {
    let image = TraceImage::readback_layout_bytes_with_catcher(w, h, 0, catcher)? as u64;
    Ok(image + 4 * size_of::<usize>() as u64 + size_of::<OidnWorker>() as u64)
}

fn backend() -> Result<&'static OidnBackend, String> {
    static BACKEND: OnceLock<Result<OidnBackend, String>> = OnceLock::new();
    let path = LIBRARY.get().ok_or("OIDN library not configured")?;
    BACKEND
        .get_or_init(|| OidnBackend::load(path))
        .as_ref()
        .map_err(Clone::clone)
}

struct Notify(Option<Wake>);
impl Drop for Notify {
    fn drop(&mut self) {
        if let Some(wake) = &self.0 {
            wake();
        }
    }
}

// A private reply and cancellation flag per snapshot, including CPU retries.
// Drop image, disconnect and retire before waking, even on worker unwind.
struct Task {
    image: TraceImage,
    cancel: Arc<AtomicBool>,
    tx: mpsc::Sender<Outcome>,
    _charge: Arc<Retirement>,
    _notify: Notify,
}

impl Task {
    fn cpu(self) {
        let result = if self.cancel.load(Ordering::Acquire) {
            Err("OIDN cancelled".into())
        } else {
            backend()
                .and_then(|api| api.denoise_viewport(self.image, &self.cancel))
                .map(|image| (image, Backend::Cpu))
        };
        let _ = self.tx.send(result);
    }
}

impl Worker {
    fn spawn(
        image: Arc<TraceImage>,
        reserved: u64,
        wake: Option<Wake>,
        #[cfg(target_os = "macos")] lane: Option<&metal::Lane>,
    ) -> Result<Self, String> {
        let image = Arc::try_unwrap(image).map_err(|_| "OIDN snapshot is shared")?;
        if image.retained_layout_bytes()? as u64 + size_of::<OidnWorker>() as u64 > reserved {
            return Err("OIDN layout exceeds reservation".into());
        }
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let retirement = Arc::new(Retirement::default());
        let task = Task {
            image,
            tx,
            cancel: cancel.clone(),
            _charge: retirement.clone(),
            _notify: Notify(wake),
        };
        let worker = Self {
            cancel,
            rx,
            reserved,
            retirement,
        };
        #[cfg(target_os = "macos")]
        let task = if let Some(lane) = lane {
            match lane.try_dispatch(task) {
                None => return Ok(worker),
                Some(task) => task,
            }
        } else {
            task
        };
        std::thread::Builder::new()
            .name("model-oidn".into())
            .spawn(move || task.cpu())
            .map_err(|e| e.to_string())?;
        Ok(worker)
    }
}

#[test]
fn physical_viewport_reserves_one_full_snapshot() {
    let size = [1648, 1062];
    let peak = peak_bytes(size, false).unwrap();
    assert!(peak >= 1648 * 1062 * 44 && peak < 74 * 1024 * 1024);
    assert_eq!(peak_bytes(size, true).unwrap() - peak, 1648 * 1062 * 12);
}

#[test]
fn closing_view_keeps_worker_memory_charged_until_return() {
    let (_tx, rx) = mpsc::channel();
    let retirement = Arc::new(Retirement::default());
    let cancel = Arc::new(AtomicBool::new(false));
    let before = retired_model_oidn_bytes();
    let worker = Worker {
        cancel: cancel.clone(),
        rx,
        reserved: 1024,
        retirement: retirement.clone(),
    };
    assert_eq!(retired_model_oidn_bytes(), before);
    drop(worker);
    assert!(cancel.load(Ordering::Acquire));
    assert_eq!(retired_model_oidn_bytes(), before + 1024);
    drop(retirement);
    assert_eq!(retired_model_oidn_bytes(), before);
}

impl Active {
    pub(super) fn stop_final(&mut self) {
        self.reset_final();
        #[cfg(target_os = "macos")]
        {
            self.finish.metal = None;
        }
    }

    pub(super) fn reset_final(&mut self) {
        if let Some(worker) = &self.finish.worker {
            // Keep the slot and its charge until the real worker exits.
            worker.cancel.store(true, Ordering::Release);
        }
        if matches!(self.finish.stage, Stage::Uploading(_) | Stage::Displayed(_)) {
            self.job.restore_raw_presentation();
            self.last_model_resolve = None;
        }
        if self.reading_final() && self.job.pending() {
            // A mapped chunk still owns the readback. Retire it before discard.
            self.finish.stage = Stage::Draining;
            return;
        }
        if self.reading_final() {
            self.job.discard_viewport_snapshot();
        }
        self.finish.stage = Stage::Idle;
    }

    pub(super) fn final_worker_bytes(&self) -> u64 {
        self.finish.worker.as_ref().map_or(0, |w| w.reserved)
    }

    pub(super) fn reading_final(&self) -> bool {
        matches!(self.finish.stage, Stage::Reading(_) | Stage::Draining)
    }

    fn fallback(&mut self, label: &'static str) {
        self.reset_final();
        self.finish.stage = Stage::Fallback(label);
    }

    pub(super) fn recover_final_error(&mut self) -> bool {
        // Never disguise a device loss or an abandoned sampling submission.
        if !self.job.is_complete() || self.job.pending() {
            return false;
        }
        match self.finish.stage {
            Stage::Reading(_) => self.fallback("回读失败，保留实时效果"),
            Stage::Draining => self.reset_final(),
            Stage::Uploading(_) => self.fallback("回传失败，保留实时效果"),
            _ => return false,
        }
        true
    }

    pub(super) fn poll_final(&mut self) -> bool {
        if self.finish.stage == Stage::Draining && !self.job.pending() {
            self.reset_final();
            return true;
        }
        if let Stage::Uploading(backend) = self.finish.stage
            && self.job.tracer.has_denoised_image()
        {
            self.finish.stage = Stage::Displayed(backend);
            self.last_model_resolve = None;
            return true;
        }
        let Some(worker) = &self.finish.worker else {
            return false;
        };
        let result = match worker.rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err("OIDN worker disconnected".into()),
            Ok(result) => result,
        };
        let cancelled = worker.cancel.load(Ordering::Acquire);
        self.finish.worker = None;
        // This private channel belongs to exactly one Active. Retargeting,
        // pausing or changing target SPP invalidates it even if epochs coincide.
        if cancelled || self.finish.stage != Stage::Filtering {
            return true;
        }
        if let Ok((image, backend)) = result
            && self.job.is_complete()
            && !self.job.cancelled
            && !self.job.paused
            && self.current_presentation().is_some()
            && self.job.tracer.epoch() == image.epoch
            && self.sampling_size == [image.width, image.height]
            && self.job.present_denoised(Arc::new(image)).is_ok()
        {
            self.finish.stage = Stage::Uploading(backend);
        } else {
            self.fallback("OIDN 不可用，保留实时效果");
        }
        true
    }
}

impl TraceRecipePreview {
    pub(crate) fn final_readback_size(&self) -> Option<[u32; 2]> {
        self.active
            .as_ref()
            .filter(|a| a.reading_final() && a.job.image.is_none())
            .map(|a| a.sampling_size)
    }

    pub(crate) fn set_final_denoise(&mut self, enabled: bool, moving: bool) {
        self.final_requested = enabled && !moving && model_oidn_available();
        if !self.final_requested
            && let Some(a) = &mut self.active
        {
            // Keep a fully warmed filter across transient resolution drops.
            // Never make an interactive movement wait for a cold start.
            #[cfg(target_os = "macos")]
            if enabled && moving && a.metal_ready() {
                a.reset_final();
                return;
            }
            a.stop_final();
        }
    }

    pub(crate) fn needs_final_admission(&self) -> bool {
        self.final_requested
            && !self.paused
            && self.active.as_ref().is_some_and(|a| {
                !a.job.paused
                    && !a.job.cancelled
                    && a.job.settings.debug_mode == 0
                    && self.model_camera == Some(a.job.camera)
                    && self.model_viewport.map(|v| v.sample) == Some(a.sampling_size)
                    && a.job.is_complete()
                    && !a.job.pending()
                    && a.current_presentation().is_some()
                    && match a.finish.stage {
                        Stage::Idle => a.worker_idle(),
                        Stage::Reading(serial) => a.job.snapshot_serial == serial,
                        _ => false,
                    }
            })
    }

    pub(crate) fn final_status(&self) -> &'static str {
        match self.active.as_ref().map(|a| &a.finish.stage) {
            Some(Stage::Reading(_)) => "OIDN · 正在读取完成帧…",
            Some(Stage::Filtering) => "OIDN · 正在降噪…",
            Some(Stage::Uploading(_)) => "OIDN · 正在更新画面…",
            Some(Stage::Displayed(backend)) => match backend {
                Backend::Cpu => "采样完成 · OIDN 高质量 · CPU",
                #[cfg(target_os = "macos")]
                Backend::Metal => "采样完成 · OIDN 高质量 · Metal",
            },
            Some(Stage::Fallback(reason)) => reason,
            _ => "采样完成",
        }
    }

    /// Called before asking the Host scheduler for a batch. The CPU budget
    /// excludes this optional operation and includes all other document owners.
    pub(crate) fn prepare_final(&mut self, free: u64) {
        if !self.needs_final_admission() {
            return;
        }
        let a = self.active.as_mut().expect("admitted active model");
        let reading_done = a.reading_final();
        let Ok(peak) = peak_bytes(a.sampling_size, a.job.settings.shadow_catcher.is_some()) else {
            a.fallback("尺寸超限，保留实时效果");
            return;
        };
        // On the second check the original image is already in the Host ledger.
        let charged = a
            .job
            .image
            .as_ref()
            .and_then(|i| i.retained_layout_bytes().ok())
            .unwrap_or(0);
        if peak.saturating_sub(charged as u64) > free {
            a.fallback("内存预算不足，保留实时效果");
            return;
        }
        if !reading_done {
            a.finish.stage = Stage::Reading(a.job.snapshot());
            return;
        }
        let Some(image) = a.job.image.take() else {
            a.fallback("回读失败，保留实时效果");
            return;
        };
        if image.epoch != a.job.tracer.epoch() || [image.width, image.height] != a.sampling_size {
            a.reset_final();
            return;
        }
        match Worker::spawn(
            image,
            peak,
            self.wake.clone(),
            #[cfg(target_os = "macos")]
            a.finish.metal.as_ref().and_then(|p| p.lane.as_ref()),
        ) {
            Ok(worker) => {
                a.finish.worker = Some(worker);
                a.finish.stage = Stage::Filtering;
            }
            Err(_) => a.fallback("OIDN 无法启动，保留实时效果"),
        }
    }
}
