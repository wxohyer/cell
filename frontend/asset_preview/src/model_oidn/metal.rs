//! One thread-confined, size-specific filter per active model. The editor
//! never joins the thread or waits for admission from its frame callback.
use super::{Active, Backend, Task, TraceRecipePreview, backend};
use render::core::{
    device_resources::DeviceResources,
    gpu_work::{GpuWorkPermit, GpuWorkPriority, GpuWorkScheduler},
    resource_budget::{FrameSubmission, ResourceLease},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
    },
    thread,
    time::Duration,
};

// The SDK submits directly to the host Metal queue. Its synchronous return
// is the completion receipt, including on SDK errors and cancellation.
struct Batch {
    receipt: Option<FrameSubmission>,
    _permit: GpuWorkPermit,
}

impl Drop for Batch {
    fn drop(&mut self) {
        if let Some(receipt) = self.receipt.take() {
            receipt.complete();
        }
    }
}

fn has_filter_slot(submitted: usize, limit: usize) -> bool {
    limit.saturating_sub(submitted) >= 3
}

#[test]
fn optional_filter_leaves_both_host_slots_available() {
    assert!(!has_filter_slot(0, 2));
    assert!(!has_filter_slot(6, 8));
    assert!(!has_filter_slot(usize::MAX, 8));
    assert!(has_filter_slot(5, 8));
}

struct Reservation {
    domain: Arc<DeviceResources>,
    lease: ResourceLease,
}

impl Reservation {
    fn admit(&self, priority: GpuWorkPriority, cancel: &AtomicBool) -> Option<Batch> {
        let client = self
            .domain
            .shared(GpuWorkScheduler::default)
            .register(priority);
        let worker = thread::current();
        client.set_waker(Some(Arc::new(move || worker.unpark())));
        let permit = loop {
            if cancel.load(Ordering::Acquire) || !self.domain.budget().is_valid() {
                return None;
            }
            if let Some(permit) = client.try_acquire() {
                break permit;
            }
            // Only background preparation queues for a future turn. A completed
            // image can use CPU immediately if another GPU consumer is busy.
            if priority != GpuWorkPriority::Background {
                return None;
            }
            thread::park_timeout(Duration::from_millis(20));
        };
        let transaction = self.domain.allocation_transaction();
        // Leave slots for both Host uploads and presentation, even with an
        // encoder in progress. Check and pin under the same admission lock.
        let budget = self.domain.budget();
        if cancel.load(Ordering::Acquire)
            || !has_filter_slot(
                budget.submitted_frame_count(),
                budget.limits().max_inflight_frames,
            )
        {
            return None;
        }
        let mut pins = transaction.new_upload_frame().ok()?;
        pins.retain_resource(&self.lease).ok()?;
        Some(Batch {
            receipt: Some(pins.submit().ok()?),
            _permit: permit,
        })
    }
}

// Record a refused reservation too. Do not allocate/retry every draw of
// the same image when the viewport has no room for a second filter.
pub(super) struct Preparation {
    size: [u32; 2],
    pub(super) lane: Option<Lane>,
}

pub(super) struct Lane {
    tx: SyncSender<Task>,
    shutdown: Arc<AtomicBool>,
    ready: Arc<AtomicBool>,
}

impl Drop for Lane {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
    }
}

impl Lane {
    fn start(active: &Active) -> Result<Self, String> {
        let size = active.sampling_size;
        let reservation = Reservation {
            domain: active.job.domain.clone(),
            lease: active.job.tracer.reserve_metal_denoise(size)?,
        };
        let (tx, rx) = mpsc::sync_channel::<Task>(1);
        let shutdown = Arc::new(AtomicBool::new(false));
        let stop = shutdown.clone();
        let ready = Arc::new(AtomicBool::new(false));
        let warmed = ready.clone();
        thread::Builder::new()
            .name("model-oidn-metal".into())
            .spawn(move || {
                let Ok(api) = backend() else { return };
                // SDK setup compiles the filter on this worker. Acquire the
                // shared work permit only for the actual synchronous execution.
                if stop.load(Ordering::Acquire) || !reservation.domain.budget().is_valid() {
                    return;
                }
                let Ok(mut filter) = api.metal_viewport(reservation.domain.queue(), size) else {
                    return;
                };
                let Some(batch) = reservation.admit(GpuWorkPriority::Background, &stop) else {
                    return;
                };
                if filter.warm(&stop).is_err() {
                    return;
                }
                drop(batch);
                warmed.store(true, Ordering::Release);
                for mut task in rx {
                    let Some(batch) = reservation.admit(GpuWorkPriority::Interactive, &task.cancel)
                    else {
                        task.cpu();
                        continue;
                    };
                    let result = filter.denoise(&mut task.image, &task.cancel);
                    drop(batch);
                    if result.is_ok() {
                        let _ = task.tx.send(Ok((task.image, Backend::Metal)));
                    } else if !task.cancel.load(Ordering::Acquire) {
                        // No CPU plane has been modified on failure. Retire the
                        // failed session before retrying the same snapshot once.
                        warmed.store(false, Ordering::Release);
                        drop(filter);
                        drop(reservation);
                        task.cpu();
                        return;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            tx,
            shutdown,
            ready,
        })
    }

    pub(super) fn try_dispatch(&self, task: Task) -> Option<Task> {
        if !self.ready.load(Ordering::Acquire) || self.shutdown.load(Ordering::Acquire) {
            return Some(task);
        }
        match self.tx.try_send(task) {
            Ok(()) => None,
            Err(mpsc::TrySendError::Full(task) | mpsc::TrySendError::Disconnected(task)) => {
                Some(task)
            }
        }
    }
}

impl Active {
    pub(in crate::trace_recipe_preview) fn metal_ready(&self) -> bool {
        self.finish
            .metal
            .as_ref()
            .and_then(|p| p.lane.as_ref())
            .is_some_and(|lane| lane.ready.load(Ordering::Acquire))
    }
}

impl TraceRecipePreview {
    // A hidden/minimized surface withdraws without resetting the displayed
    // frame. Stop background waiters too, without invalidating its snapshot.
    pub(crate) fn withdraw_metal_warmup(&mut self) {
        if let Some(a) = &mut self.active
            && !a.metal_ready()
        {
            a.finish.metal = None;
        }
    }

    pub(crate) fn prepare_metal(&mut self) {
        if !self.final_requested || self.paused || self.cancelled {
            return;
        }
        let Some(a) = &mut self.active else { return };
        // Do not delay first presentation, prepare a motion-resolution filter,
        // or allocate a new filter for a stale camera.
        if a.finish
            .metal
            .as_ref()
            .is_some_and(|p| p.size != a.sampling_size)
        {
            a.finish.metal = None;
        }
        if a.job.paused
            || a.job.cancelled
            || a.job.settings.debug_mode != 0
            || self.model_camera != Some(a.job.camera)
            || self.model_viewport.map(|v| v.sample) != Some(a.sampling_size)
            || a.current_presentation().is_none()
            || !a
                .last_model_resolve
                .as_ref()
                .is_some_and(|(_, done)| done.load(Ordering::Acquire))
            || a.finish.metal.is_some()
            || !matches!(a.finish.stage, super::Stage::Idle)
            || !a.worker_idle()
        {
            return;
        }
        a.finish.metal = Some(Preparation {
            size: a.sampling_size,
            lane: Lane::start(a).ok(),
        });
    }
}
