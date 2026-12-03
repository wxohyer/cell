//! Frozen, resumable three-span uploads. Partial copies are never called rollback.
use super::*;
use crate::pathtrace::prepare::InstanceRefitCandidate;

#[derive(Default)]
pub(super) struct InstanceRefitState {
    active: Option<Arc<InstanceRefitCandidate>>,
    pending: Option<Pending>,
    receipt: Option<Receipt>,
    serial: u64,
}
impl InstanceRefitState {
    pub(super) fn is_static_pristine(&self) -> bool {
        static_refit_pristine(
            self.active.is_some(),
            self.pending.is_some(),
            self.receipt.is_some(),
            self.serial,
        )
    }
}
fn static_refit_pristine(active: bool, pending: bool, receipt: bool, serial: u64) -> bool {
    !active && !pending && !receipt && serial == 0
}
struct Pending {
    candidate: Arc<InstanceRefitCandidate>,
    serial: u64,
    uploaded: u64,
}
struct Receipt {
    serial: u64,
    end: u64,
    state: Arc<std::sync::atomic::AtomicU8>,
}
struct SceneUseGuard(Arc<AtomicU64>);
impl Drop for SceneUseGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}
fn scene_use_completion(guard: SceneUseGuard) -> impl FnOnce() + Send + 'static {
    move || drop(guard)
}
pub(super) fn scene_use_callback_layout()
-> Result<u64, crate::core::resource_budget::ResourceBudgetError> {
    super::cpu_metadata::factory_layout(scene_use_completion)
}

#[cfg(test)]
mod static_callback_tests {
    use super::*;
    #[test]
    fn readback_completion_does_not_retire_separate_scene_or_submission_owners() {
        use crate::core::resource_budget::{DeviceBudget, DeviceBudgetLimits, FramePins};
        for outcome in 0..3 {
            let budget = DeviceBudget::new(711, DeviceBudgetLimits::default());
            let receipt = FramePins::new(&budget).unwrap().submit().unwrap();
            let count = Arc::new(AtomicU64::new(1));
            let scene_callback = scene_use_completion(SceneUseGuard(count.clone()));
            let result = Arc::new(Mutex::new(None));
            let signal = GpuReadbackSignal::new();
            let map_callback = map_completion(MapGuard {
                result: result.clone(),
                signal: signal.clone(),
                finished: false,
            });
            match outcome {
                0 => map_callback(Ok(())),
                1 => map_callback(Err(wgpu::BufferAsyncError)),
                _ => drop(map_callback),
            }
            assert!(signal.is_complete());
            assert!(result.lock().unwrap().is_some());
            assert_eq!(count.load(Ordering::Acquire), 1);
            assert_eq!(budget.submitted_frame_count(), 1);
            scene_callback();
            assert_eq!(count.load(Ordering::Acquire), 0);
            assert_eq!(budget.submitted_frame_count(), 1);
            assert!(receipt.complete());
            assert_eq!(budget.submitted_frame_count(), 0);
        }
    }
    #[test]
    fn scene_use_factory_retires_exactly_once_on_completion_or_abandon() {
        for complete in [false, true] {
            let count = Arc::new(AtomicU64::new(1));
            let callback = scene_use_completion(SceneUseGuard(count.clone()));
            assert_eq!(
                scene_use_callback_layout().unwrap(),
                std::mem::size_of_val(&callback) as u64
            );
            assert_eq!(Arc::strong_count(&count), 2);
            if complete {
                callback();
            } else {
                drop(callback);
            }
            assert_eq!(count.load(Ordering::Acquire), 0);
            assert_eq!(Arc::strong_count(&count), 1);
        }
    }
}

impl PathTracer {
    /// Every encoded accumulation use, including an encoder not yet submitted,
    /// must retire before modifying scene buffers or starting the new epoch.
    pub(super) fn track_scene_use(&self, encoder: &mut wgpu::CommandEncoder) -> Result<(), String> {
        self.scene_uses
            .try_update(Ordering::AcqRel, Ordering::Acquire, |v| v.checked_add(1))
            .map_err(|_| "Tracing scene-use count exhausted")?;
        if let Some(geometry) = &self.interactive_geometry {
            geometry.pin(encoder);
        }
        let guard = SceneUseGuard(self.scene_uses.clone());
        encoder.on_submitted_work_done(scene_use_completion(guard));
        Ok(())
    }

    pub(in crate::pathtrace) fn queue_instance_refit(
        &mut self,
        candidate: Arc<InstanceRefitCandidate>,
    ) -> Result<bool, String> {
        self.reject_static_recipe_operation()?;
        if !self.domain.budget().is_valid() {
            return Err("Tracing device was lost; rebuild the refit job".into());
        }
        if !Arc::ptr_eq(&self.scene, candidate.base_scene()) {
            return Err("Instance refit belongs to another prepared scene owner".into());
        }
        let digest = candidate.dynamic_digest();
        let same = if let Some(pending) = &self.instance_refit.pending {
            pending.candidate.dynamic_digest() == digest
        } else if let Some(active) = &self.instance_refit.active {
            active.dynamic_digest() == digest
        } else {
            candidate.statistics().changed_instances == 0
        };
        if same {
            return Ok(false);
        }
        let serial = self
            .instance_refit
            .serial
            .checked_add(1)
            .ok_or("Instance refit serial exhausted")?;
        self.invalidate_verified_sweep();
        self.instance_refit.serial = serial;
        self.instance_refit.pending = Some(Pending {
            candidate,
            serial,
            uploaded: 0,
        });
        // An older submitted span still retires before any newer span is encoded.
        // Its serial cannot advance the latest candidate's cursor.
        self.discard_pending_publication();
        Ok(true)
    }

    pub fn instance_refit_pending(&self) -> bool {
        self.instance_refit.pending.is_some() || self.instance_refit.receipt.is_some()
    }
    /// Accepted GPU state only; callers must still distinguish the retained old front.
    pub fn applied_instance_refit(&self) -> Option<&Arc<InstanceRefitCandidate>> {
        self.instance_refit.active.as_ref()
    }
    /// Explicit, potentially expensive export qualification. Never hashes from
    /// encode_batch. Partial GPU data cannot be labelled with either endpoint.
    pub fn applied_prepared_input_digest(&self) -> Result<[u8; 32], String> {
        if self.uploaded != self.upload_total || self.pending_upload.is_some() {
            return Err(
                "Base scene upload is pending; canonical input qualification is unavailable".into(),
            );
        }
        if self.instance_refit_pending() {
            return Err(
                "Instance refit is pending; canonical input qualification is unavailable".into(),
            );
        }
        Ok(self.applied_instance_refit().map_or_else(
            || self.scene.render_input_digest(),
            |v| v.render_input_digest(),
        ))
    }
    /// Existing static recipes contain no instance-pose override. Qualification
    /// is cheap and deliberately avoids scanning source bytes on the UI thread.
    pub fn qualify_static_recipe_base(&self, base: &Arc<PreparedScene>) -> Result<(), String> {
        if self.scene.has_solid() {
            return Err(
                "Solid glass refit requires fresh geometry/containment qualification".into(),
            );
        }

        if !Arc::ptr_eq(&self.scene, base) {
            return Err("Recipe base belongs to another prepared scene owner".into());
        }
        if self.instance_refit_pending()
            || self
                .applied_instance_refit()
                .is_some_and(|v| v.statistics().changed_instances != 0)
        {
            return Err(
                "Current recipe format cannot replay this pending or applied instance pose".into(),
            );
        }
        Ok(())
    }
    pub(in crate::pathtrace) fn encode_instance_refit_preparation(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
        work: &mut crate::pathtrace::job_work::EncodedJobWork,
    ) -> Result<(), String> {
        work.unclassified_work_path = true;
        self.reject_static_recipe_operation()?;
        self.pin(pins)?;
        if self.advance_upload(encoder, pins, budget, work)? {
            self.advance_instance_refit(encoder, pins, budget)?;
        }
        Ok(())
    }

    pub(super) fn advance_instance_refit(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
    ) -> Result<bool, String> {
        if let Some(receipt) = &self.instance_refit.receipt {
            let state = receipt.state.load(Ordering::Acquire);
            if state == 0 {
                return Ok(false);
            }
            if state == 1
                && let Some(pending) = &mut self.instance_refit.pending
                && pending.serial == receipt.serial
            {
                pending.uploaded = receipt.end;
            }
            self.instance_refit.receipt = None;
        }
        let Some(pending) = &self.instance_refit.pending else {
            return Ok(true);
        };
        if self.scene_uses.load(Ordering::Acquire) != 0 {
            return Ok(false);
        }
        let total = (pending.candidate.nodes.len()
            * std::mem::size_of::<crate::pathtrace::prepare::GpuBvhNode>()
            + pending.candidate.instances.len()
                * std::mem::size_of::<crate::pathtrace::prepare::GpuInstance>()
            + pending.candidate.lights.len()
                * std::mem::size_of::<crate::pathtrace::prepare::GpuLight>())
            as u64;
        if pending.uploaded == total {
            self.instance_refit.active =
                Some(self.instance_refit.pending.take().unwrap().candidate);
            self.reset();
            // No sample shares the batch that first accepts the new CPU state.
            return Ok(false);
        }
        let mut allowed = budget
            .upload_remaining()
            .min(budget.cpu_prepare_remaining())
            .min(4 * 1024 * 1024)
            & !3;
        if allowed == 0 {
            return Ok(false);
        }
        let candidate = pending.candidate.clone();
        let serial = pending.serial;
        let mut offset = pending.uploaded;
        let mut base = 0;
        let nodes: &[u8] = bytemuck::cast_slice(&candidate.nodes);
        let instances: &[u8] = bytemuck::cast_slice(&candidate.instances);
        let lights: &[u8] = bytemuck::cast_slice(&candidate.lights);
        for (kind, source) in [nodes, instances, lights].into_iter().enumerate() {
            let size = source.len() as u64;
            if offset < base + size && allowed > 0 {
                let local = offset.saturating_sub(base);
                let cpu_scale = if self.interactive_geometry.is_some() && kind != 0 {
                    2
                } else {
                    1
                };
                let count = (size - local)
                    .min(allowed)
                    .min(budget.cpu_prepare_remaining() / cpu_scale)
                    & !3;
                if count == 0 {
                    break;
                }
                // Complete every fallible operation for this span before encoding
                // the copy; a later error retains the earlier span's receipt.
                budget
                    .reserve_dynamic_upload(count)
                    .map_err(|e| e.to_string())?;
                budget
                    .report_cpu_prepared(count * cpu_scale)
                    .map_err(|e| e.to_string())?;
                let allocation = lease(&self.domain, &self.consumer, ResourceClass::Upload, count)?;
                let remapped;
                let contents = &source[local as usize..(local + count) as usize];
                let contents = if let Some(geometry) = &self.interactive_geometry {
                    remapped =
                        geometry.refit_bytes(&self.scene, &candidate, kind, local, contents)?;
                    remapped.as_deref().unwrap_or(contents)
                } else {
                    contents
                };
                let staging =
                    self.domain
                        .device()
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("raytrace frozen instance refit span"),
                            contents,
                            usage: wgpu::BufferUsages::COPY_SRC,
                        });
                pins.retain_resource(&allocation)
                    .map_err(|e| e.to_string())?;
                let (buffer, destination) = match (self.actual_abi, kind) {
                    (TraceAbi::Compact4, 0) => (
                        1,
                        if self.interactive_geometry.is_some() {
                            0
                        } else {
                            self.scene.record_offsets[0] as u64 * 16
                                + self.scene.tlas_root as u64 * 48
                        },
                    ),
                    (TraceAbi::Compact4, 1) => (1, self.record_offsets()[1] as u64 * 16),
                    (TraceAbi::Compact4, 2) => (1, self.record_offsets()[3] as u64 * 16),
                    (TraceAbi::Extended8, 0) => (1, self.scene.tlas_root as u64 * 48),
                    (TraceAbi::Extended8, 1) => (2, 0),
                    (TraceAbi::Extended8, 2) => (4, 0),
                    _ => unreachable!(),
                };
                encoder.copy_buffer_to_buffer(
                    &staging,
                    0,
                    &self.scene_buffers[buffer].buffer,
                    destination + local,
                    count,
                );
                offset += count;
                allowed -= count;
                // Publish a receipt immediately after EACH encoded span. A later
                // allocation failure must not permit sampling over partial data.
                let state = Arc::new(std::sync::atomic::AtomicU8::new(0));
                let guard = UploadGuard(state.clone());
                let keep = candidate.clone();
                encoder.on_submitted_work_done(move || {
                    guard.0.store(1, Ordering::Release);
                    drop(keep);
                });
                self.instance_refit.receipt = Some(Receipt {
                    serial,
                    end: offset,
                    state,
                });
            }
            base += size;
        }
        Ok(false)
    }
}

#[cfg(test)]
mod static_profile_tests {
    use super::*;
    #[test]
    fn pristine_checks_active_pending_receipt_and_history_independently() {
        assert!(InstanceRefitState::default().is_static_pristine());
        for bits in 0u8..8 {
            for serial in [0, 1, u64::MAX] {
                assert_eq!(
                    static_refit_pristine(bits & 1 != 0, bits & 2 != 0, bits & 4 != 0, serial),
                    bits == 0 && serial == 0
                );
            }
        }
        let history = InstanceRefitState {
            serial: 1,
            ..Default::default()
        };
        assert!(!history.is_static_pristine());
    }
}
