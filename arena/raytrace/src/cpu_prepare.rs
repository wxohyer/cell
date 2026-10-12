//! Host admission for the portable tracing preparation algorithm.
use crate::{
    cpu_budget::CpuBudget,
    input::{Matrix4, TraceResult, TraceScene},
    prepare::{self, PreparedScene},
};
use std::{mem::size_of, sync::Arc};

/// Admit only the new dynamic candidate. The immutable base must already be
/// registered in this ledger; its existing charge follows the candidate's Arc.
pub fn prepare_instance_refit_with_budget(
    base: &Arc<PreparedScene>,
    worlds: &[Matrix4],
    budget: &CpuBudget,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<Arc<prepare::InstanceRefitCandidate>> {
    let header = 2 * size_of::<usize>();
    let base_bytes = base
        .retained_cpu_bytes()?
        .checked_add(header)
        .ok_or("CPU refit base layout overflow")?;
    // An independent zero reservation proves registration without accidentally
    // charging a foreign/unregistered base from the candidate's allowance.
    budget
        .reserve(0)
        .map_err(|e| e.to_string())?
        .bind_arc(base, base_bytes)
        .map_err(|e| e.to_string())?;
    let estimate = base.estimate_instance_refit_candidate()?;
    let mut reservation = budget
        .reserve(
            estimate
                .managed_peak_bytes
                .checked_add(header)
                .ok_or("CPU refit candidate layout overflow")?,
        )
        .map_err(|e| e.to_string())?;
    let candidate = Arc::new(PreparedScene::prepare_instance_refit(
        base,
        worlds,
        estimate.managed_peak_bytes,
        cancelled,
    )?);
    if cancelled() {
        return Err("instance refit cancelled".into());
    }
    let retained = candidate
        .retained_cpu_bytes()?
        .checked_add(header)
        .ok_or("CPU refit candidate layout overflow")?;
    reservation
        .bind_arc(&candidate, retained)
        .map_err(|e| e.to_string())?;
    Ok(candidate)
}

pub fn prepare_with_budget(
    scene: &TraceScene,
    budget: &CpuBudget,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<Arc<PreparedScene>> {
    prepare_with_budget_and_observer(scene, budget, cancelled, None)
}

/// Borrowed synchronous observer; the owner never escapes into the prepared Arc.
pub fn prepare_with_budget_and_observer(
    scene: &TraceScene,
    budget: &CpuBudget,
    cancelled: &dyn Fn() -> bool,
    observer: Option<&dyn Fn(prepare::PreparationEvent)>,
) -> TraceResult<Arc<PreparedScene>> {
    // The same two temporary arrays as the formal counting pass; no scan
    // allocation happens before this reservation. The core validates its limits.
    let counting_bytes = scene
        .meshes
        .len()
        .checked_mul(size_of::<usize>())
        .and_then(|v| {
            scene
                .materials
                .len()
                .checked_mul(4 * size_of::<(usize, u8, bool)>())
                .and_then(|k| v.checked_add(k))
        })
        .ok_or("CPU counting layout overflow")?;
    let counting = budget.reserve(counting_bytes).map_err(|e| e.to_string())?;
    let estimate = prepare::estimate_preparation_with_cancel(scene, cancelled)?;
    drop(counting);
    let arc_header = 2 * size_of::<usize>();
    let peak = estimate
        .managed_peak_bytes
        .checked_add(arc_header)
        .ok_or("CPU preparation layout overflow")?;
    let mut reservation = budget.reserve(peak).map_err(|e| e.to_string())?;
    let prepared = Arc::new(prepare::prepare_with_cancel_and_observer(
        scene, cancelled, observer,
    )?);
    if cancelled() {
        return Err("preparation cancelled".into());
    }
    let retained = prepared
        .retained_cpu_bytes()?
        .checked_add(arc_header)
        .ok_or("CPU preparation layout overflow")?;
    reservation
        .bind_arc(&prepared, retained)
        .map_err(|e| e.to_string())?;
    Ok(prepared)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "M47 actual GPU refit encoder must keep CPU candidate/base leases alive"]
    fn refit_encoder_keeps_cpu_candidate_and_base_after_host_and_job_drop() {
        use render::{
            core::{
                device_resources::DeviceResources, frame_resources::FrameResourceBudget,
                resource_budget::DeviceBudgetLimits,
            },
            pathtrace::{job::RenderJob, tracer::TraceTile},
        };
        let domain = pollster::block_on(async {
            let instance = Arc::new(wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle(),
            ));
            let adapter = instance.request_adapter(&Default::default()).await.unwrap();
            eprintln!("M47 refit keeper adapter: {:?}", adapter.get_info());
            let (device, queue) = adapter.request_device(&Default::default()).await.unwrap();
            DeviceResources::new(instance, device, queue, DeviceBudgetLimits::default())
        });
        let errors = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let source = crate::samples::cornell_box();
        let budget = CpuBudget::new(64 * 1024 * 1024);
        let base = prepare_with_budget(&source, &budget, &|| false).unwrap();
        let mut worlds: Vec<_> = source.instances.iter().map(|v| v.world).collect();
        worlds[0][3][0] += 0.25;
        let candidate =
            prepare_instance_refit_with_budget(&base, &worlds, &budget, &|| false).unwrap();
        let weak = Arc::downgrade(&candidate);
        let charged = base.retained_cpu_bytes().unwrap()
            + candidate.retained_cpu_bytes().unwrap()
            + 4 * size_of::<usize>();
        let mut job = RenderJob::new(
            domain.clone(),
            base.clone(),
            base.default_camera(),
            16,
            16,
            4,
        )
        .unwrap();
        // Complete the original upload and one actual sample, without a fake
        // completion receipt. No Host Job guard is abandoned in this fixture.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            assert!(
                std::time::Instant::now() < deadline,
                "initial upload/sample watchdog; not a performance gate"
            );
            let mut encoder = domain.device().create_command_encoder(&Default::default());
            let mut pins = domain.new_frame().unwrap();
            let mut frame_budget = FrameResourceBudget::default();
            let sampled = job
                .tracer
                .encode_batch(
                    &mut encoder,
                    &mut pins,
                    &mut frame_budget,
                    job.camera,
                    job.settings,
                    TraceTile {
                        start: 0,
                        count: 256,
                    },
                )
                .unwrap();
            domain.submit_tracked(encoder.finish(), pins).unwrap();
            domain
                .device()
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(std::time::Duration::from_secs(30)),
                })
                .unwrap();
            if sampled {
                break;
            }
        }
        assert!(job.set_instance_refit(candidate.clone()).unwrap());
        let mut encoder = domain.device().create_command_encoder(&Default::default());
        let mut pins = domain.new_frame().unwrap();
        let mut frame_budget = FrameResourceBudget::default();
        assert!(
            !job.tracer
                .encode_batch(
                    &mut encoder,
                    &mut pins,
                    &mut frame_budget,
                    job.camera,
                    job.settings,
                    TraceTile {
                        start: 0,
                        count: 256
                    }
                )
                .unwrap()
        );
        assert!(frame_budget.stats().dynamic_upload_reserved_bytes > 0);
        let commands = encoder.finish();
        drop(job);
        drop(base);
        drop(candidate);
        assert!(weak.upgrade().is_some());
        assert_eq!(budget.stats().unwrap().used, charged);
        // The only non-ledger candidate owner is now the encoded callback. It
        // must drop before the ledger can reclaim candidate then shared base.
        drop(commands);
        drop(pins);
        assert_eq!(budget.stats().unwrap().used, 0);
        assert_eq!(budget.stats().unwrap().tracked_allocations, 0);
        assert!(weak.upgrade().is_none());
        assert!(pollster::block_on(errors.pop()).is_none());
    }
    #[test]
    fn refit_candidate_requires_registered_base_and_refunds_foreign_or_cancelled_work() {
        let source = crate::samples::cornell_box();
        let budget = CpuBudget::new(64 * 1024 * 1024);
        let worlds: Vec<_> = source.instances.iter().map(|v| v.world).collect();
        let bare = Arc::new(prepare::prepare(&source).unwrap());
        assert!(prepare_instance_refit_with_budget(&bare, &worlds, &budget, &|| false).is_err());
        assert_eq!(budget.stats().unwrap().used, 0);
        let base = prepare_with_budget(&source, &budget, &|| false).unwrap();
        let before = budget.stats().unwrap();
        let other = CpuBudget::new(64 * 1024 * 1024);
        assert!(prepare_instance_refit_with_budget(&base, &worlds, &other, &|| false).is_err());
        assert_eq!(other.stats().unwrap().used, 0);
        assert!(prepare_instance_refit_with_budget(&base, &worlds, &budget, &|| true).is_err());
        assert_eq!(budget.stats().unwrap().used, before.used);
        assert_eq!(
            budget.stats().unwrap().tracked_allocations,
            before.tracked_allocations
        );
        assert_eq!(base.render_input_digest(), bare.render_input_digest());
    }
    #[test]
    fn refit_candidate_peak_boundary_and_aliases_keep_base_charged_until_final_owner_drops() {
        let source = crate::samples::cornell_box();
        let probe = prepare::prepare(&source).unwrap();
        let base_bytes = probe.retained_cpu_bytes().unwrap() + 2 * size_of::<usize>();
        let estimate = probe.estimate_instance_refit_candidate().unwrap();
        let peak = estimate.managed_peak_bytes + 2 * size_of::<usize>();
        // Prepare needs a larger temporary phase than its eventual retained layout.
        let budget = CpuBudget::new(64 * 1024 * 1024);
        let base = prepare_with_budget(&source, &budget, &|| false).unwrap();
        let remaining = budget.stats().unwrap().limit - base_bytes;
        let blocker = budget.reserve(remaining - peak + 1).unwrap();
        let mut worlds: Vec<_> = source.instances.iter().map(|v| v.world).collect();
        worlds[0][3][0] += 0.25;
        assert!(prepare_instance_refit_with_budget(&base, &worlds, &budget, &|| false).is_err());
        drop(blocker);
        let blocker = budget.reserve(remaining - peak).unwrap();
        let candidate =
            prepare_instance_refit_with_budget(&base, &worlds, &budget, &|| false).unwrap();
        assert!(Arc::ptr_eq(&base, candidate.base_scene()));
        let weak_base = Arc::downgrade(&base);
        let bytes = candidate.retained_cpu_bytes().unwrap() + 2 * size_of::<usize>();
        assert_eq!(
            budget.stats().unwrap().used,
            base_bytes + bytes + remaining - peak
        );
        let alias = candidate.clone();
        drop(blocker);
        drop(candidate);
        drop(base);
        assert_eq!(budget.stats().unwrap().used, base_bytes + bytes);
        assert!(weak_base.upgrade().is_some());
        drop(alias);
        assert_eq!(budget.stats().unwrap().used, 0);
        assert_eq!(budget.stats().unwrap().tracked_allocations, 0);
        assert!(weak_base.upgrade().is_none());
    }
    #[test]
    fn every_refit_candidate_cancellation_checkpoint_refunds_incremental_reservation() {
        use std::cell::Cell;
        let source = crate::samples::cornell_box();
        let budget = CpuBudget::new(64 * 1024 * 1024);
        let base = prepare_with_budget(&source, &budget, &|| false).unwrap();
        let before = budget.stats().unwrap();
        let digest = base.render_input_digest();
        let mut worlds: Vec<_> = source.instances.iter().map(|v| v.world).collect();
        worlds[0][3][0] += 0.25;
        let count = Cell::new(0);
        let candidate = prepare_instance_refit_with_budget(&base, &worlds, &budget, &|| {
            count.set(count.get() + 1);
            false
        })
        .unwrap();
        drop(candidate);
        assert_eq!(budget.stats().unwrap().used, before.used);
        for stop in 1..=count.get() {
            let seen = Cell::new(0);
            assert!(
                prepare_instance_refit_with_budget(&base, &worlds, &budget, &|| {
                    seen.set(seen.get() + 1);
                    seen.get() == stop
                })
                .is_err()
            );
            assert_eq!(budget.stats().unwrap().used, before.used);
            assert_eq!(
                budget.stats().unwrap().tracked_allocations,
                before.tracked_allocations
            );
            assert_eq!(base.render_input_digest(), digest);
        }
    }
    #[test]
    fn old_prepared_arc_blocks_new_admission_until_every_owner_drops() {
        let scene = crate::samples::cornell_box();
        let estimate = prepare::estimate_preparation(&scene).unwrap();
        let budget = CpuBudget::new(estimate.managed_peak_bytes + 2 * size_of::<usize>());
        let prepared = prepare_with_budget(&scene, &budget, &|| false).unwrap();
        let retained = prepared.retained_cpu_bytes().unwrap() + 2 * size_of::<usize>();
        assert_eq!(budget.stats().unwrap().used, retained);
        let consumer = prepared.clone();
        drop(prepared);
        assert!(prepare_with_budget(&scene, &budget, &|| false).is_err());
        assert_eq!(budget.stats().unwrap().used, retained);
        assert_eq!(consumer.triangle_count(), estimate.triangles);
        drop(consumer);
        assert_eq!(budget.stats().unwrap().used, 0);
        let replacement = prepare_with_budget(&scene, &budget, &|| false).unwrap();
        drop(replacement);
        assert_eq!(budget.stats().unwrap().used, 0);
    }
    #[test]
    fn cancelled_preparation_and_invalid_source_refund_reservations() {
        let mut scene = crate::samples::cornell_box();
        let budget = CpuBudget::new(16 * 1024 * 1024);
        assert!(prepare_with_budget(&scene, &budget, &|| true).is_err());
        assert_eq!(budget.stats().unwrap().used, 0);
        scene.meshes[0].geometry.positions[0][0] = f32::NAN;
        assert!(prepare_with_budget(&scene, &budget, &|| false).is_err());
        assert_eq!(budget.stats().unwrap().used, 0);
        assert_eq!(budget.stats().unwrap().tracked_allocations, 0);
    }

    #[test]
    fn late_compaction_cancellation_refunds_candidate_and_keeps_old_owner() {
        use std::cell::Cell;
        let source = crate::samples::cornell_box();
        let budget = CpuBudget::new(64 * 1024 * 1024);
        let old = prepare_with_budget(&source, &budget, &|| false).unwrap();
        let before = budget.stats().unwrap();
        let old_digest = old.render_input_digest();
        let calls = Cell::new(0usize);
        let candidate = prepare_with_budget(&source, &budget, &|| {
            calls.set(calls.get() + 1);
            false
        })
        .unwrap();
        let forecast = prepare::estimate_preparation(&source).unwrap();
        let nodes = candidate.bvh_statistics().nodes;
        assert!(
            nodes < forecast.bvh_nodes,
            "fixture must exercise compaction"
        );
        // Current Compact4 wire widths in vec4 records: node3/instance10/
        // material30/light5. Each group checks once per 16,384-row block.
        // Host checks once more after prepare returns. Count back from this
        // deterministic successful pass to the first compact-copy check.
        let packed_checks = (nodes * 3).div_ceil(16_384)
            + (forecast.instances * 10).div_ceil(16_384)
            + (forecast.materials * render::pathtrace::prepare::MATERIAL_RECORDS).div_ceil(16_384)
            + (forecast.lights * 5).div_ceil(16_384);
        let compact_checks = nodes.div_ceil(16_384);
        let cancel_at = calls.get() - packed_checks - compact_checks;
        assert!(cancel_at > 0);
        drop(candidate);
        assert_eq!(budget.stats().unwrap().used, before.used);
        calls.set(0);
        let error = prepare_with_budget(&source, &budget, &|| {
            calls.set(calls.get() + 1);
            calls.get() == cancel_at
        })
        .unwrap_err();
        assert_eq!(error, "preparation cancelled");
        assert_eq!(calls.get(), cancel_at);
        assert_eq!(budget.stats().unwrap().used, before.used);
        assert_eq!(
            budget.stats().unwrap().tracked_allocations,
            before.tracked_allocations
        );
        assert_eq!(old.render_input_digest(), old_digest);
        drop(old);
        assert_eq!(budget.stats().unwrap().used, 0);
    }
}
