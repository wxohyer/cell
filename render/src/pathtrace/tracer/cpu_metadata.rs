//! Typed known ingredients for a later static-job preflight. Per-encoder parts
//! do not bound historical callbacks or concurrent Native actors. No GPU/query.
use super::*;
use crate::core::{
    device_resources::StaticOneServiceRegistryLayout,
    frame_resources::FixedNoWakeFrameQualification, resource_budget::ResourceBudgetError,
};
use crate::pathtrace::job::{RenderJob, StaticRecipeProfile, batch_completion};
use std::{
    alloc::Layout,
    mem::{align_of, size_of},
    sync::atomic::{AtomicBool, AtomicU8, AtomicUsize},
};
type Result<T> = std::result::Result<T, ResourceBudgetError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StaticJobMissingBound {
    /// NoWake/NoRefit/NoPatch/NoDenoise/NoPresentation and fixed dimensions have
    /// not been enforced here; the known static subset is conditional on them.
    StaticProfileNotEnforced,
    NativeActors,
    HistoricalCallbackTails,
    WgpuWrappers,
    FrameSignalAndSubmissionOwners,
    ReadbackErrorStrings,
    PipelineExternalOwnersDropTailsRetirementAndEviction,
}
const MISSING: [StaticJobMissingBound; 7] = [
    StaticJobMissingBound::StaticProfileNotEnforced,
    StaticJobMissingBound::NativeActors,
    StaticJobMissingBound::HistoricalCallbackTails,
    StaticJobMissingBound::WgpuWrappers,
    StaticJobMissingBound::FrameSignalAndSubmissionOwners,
    StaticJobMissingBound::ReadbackErrorStrings,
    StaticJobMissingBound::PipelineExternalOwnersDropTailsRetirementAndEviction,
];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StaticTracerCpuMetadataKnown {
    pub scene_buffer_count: usize,
    pub scene_buffer_heap_bytes: u64,
    pub empty_material_patch_tree_upper_bytes: u64,
    pub scene_use_arc_bytes: u64,
    pub snapshot_lock_arc_bytes: u64,
    /// One encoder can retain all N old span states despite one pending_upload field.
    pub upload_state_arcs_per_encoder_bytes: u64,
    pub upload_callback_boxes_per_encoder_bytes: u64,
    pub upload_scene_use_callback_boxes_per_encoder_bytes: u64,
    pub sampling_scene_use_callback_box_bytes: u64,
    /// Ticket inline is already within RenderJob; this is its distinct result Arc.
    pub readback_result_arc_bytes: u64,
    pub readback_map_callback_box_bytes: u64,
    pub readback_scene_use_callback_box_bytes: u64,
    /// No complete/allowance state. Single-encoder ingredients are not a full lifetime bound.
    pub missing_bounds: [StaticJobMissingBound; 7],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StaticJobCpuMetadataKnown {
    /// Includes PathTracer and all inline Ticket/receipt Options once.
    pub job_inline_bytes: u64,
    pub job_ready_arc_bytes: u64,
    /// Shared restriction record; Job and Tracer alias this one allocation.
    pub static_recipe_profile_arc_bytes: u64,
    /// One actual fixed/no-wake qualifier allocation. Frames/signals alias it;
    /// reserving this known ingredient does not grant the qualification.
    pub fixed_no_wake_qualification_arc_bytes: u64,
    pub refit_request_owner_arc_bytes: u64,
    /// New outcome allocation can coexist with the previous value until assignment.
    /// Further callback-owned history is an explicit missing bound, not covered by 2.
    pub outcome_swap_arc_bytes: u64,
    pub batch_completion_callback_box_bytes: u64,
    pub tracer: StaticTracerCpuMetadataKnown,
    pub pipeline_domain_registry: StaticOneServiceRegistryLayout,
    pub pipeline_trace_registered_heap_upper_bytes: u64,
    pub pipeline_display_registered_heap_upper_bytes: u64,
    pub pipeline_factory_owned_heap_upper_bytes: u64,
    pub missing_bounds: [StaticJobMissingBound; 7],
}
fn add(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b).ok_or(ResourceBudgetError::Overflow)
}
fn bytes(n: usize) -> Result<u64> {
    u64::try_from(n).map_err(|_| ResourceBudgetError::Overflow)
}
fn mul(a: u64, n: usize) -> Result<u64> {
    a.checked_mul(bytes(n)?)
        .ok_or(ResourceBudgetError::Overflow)
}
fn direct<T>() -> Result<u64> {
    bytes(size_of::<T>())
}
fn arc_layout<T>() -> Result<u64> {
    let (layout, _) = Layout::new::<[AtomicUsize; 2]>()
        .extend(Layout::new::<T>())
        .map_err(|_| ResourceBudgetError::Overflow)?;
    bytes(layout.pad_to_align().size())
}
// Same locked-Rust B=6 conservative empty-node policy as Core. Header is inline.
fn empty_tree<K, V>() -> Result<u64> {
    let alignment = bytes(
        align_of::<K>()
            .max(align_of::<V>())
            .max(align_of::<usize>()),
    )?;
    add(
        add(
            mul(add(direct::<K>()?, direct::<V>()?)?, 11)?,
            add(mul(direct::<usize>()?, 13)?, 4)?,
        )?,
        mul(alignment, 8)?,
    )
}
/// A function-type witness only: the factory is never invoked or mirrored.
pub(super) fn factory_layout<A, F>(_: fn(A) -> F) -> Result<u64> {
    bytes(Layout::new::<F>().size())
}
fn upload_states(count: usize) -> Result<u64> {
    mul(arc_layout::<AtomicU8>()?, count)
}
impl PathTracer {
    pub(crate) fn static_known_cpu_metadata(abi: TraceAbi) -> Result<StaticTracerCpuMetadataKnown> {
        let count = scene_buffer_count(abi);
        let scene_callback = instance_refit::scene_use_callback_layout()?;
        Ok(StaticTracerCpuMetadataKnown {
            scene_buffer_count: count,
            scene_buffer_heap_bytes: mul(direct::<ManagedBuffer>()?, count)?,
            empty_material_patch_tree_upper_bytes: empty_tree::<usize, [f32; 4]>()?,
            scene_use_arc_bytes: arc_layout::<AtomicU64>()?,
            snapshot_lock_arc_bytes: arc_layout::<AtomicBool>()?,
            upload_state_arcs_per_encoder_bytes: upload_states(count)?,
            upload_callback_boxes_per_encoder_bytes: mul(
                factory_layout(upload_completion)?,
                count,
            )?,
            upload_scene_use_callback_boxes_per_encoder_bytes: mul(scene_callback, count)?,
            sampling_scene_use_callback_box_bytes: scene_callback,
            readback_result_arc_bytes: arc_layout::<Mutex<Option<ReadbackCompletionResult>>>()?,
            readback_map_callback_box_bytes: factory_layout(map_completion)?,
            readback_scene_use_callback_box_bytes: scene_callback,
            missing_bounds: MISSING,
        })
    }
}
impl RenderJob {
    /// Exact Rust Arc layout of the one shared profile record, including header
    /// and padding. Existing domain/identity referents are aliases, not new heaps.
    pub fn static_recipe_profile_heap_bytes() -> std::result::Result<u64, String> {
        arc_layout::<StaticRecipeProfile>().map_err(|e| e.to_string())
    }

    pub(crate) fn static_known_cpu_metadata(abi: TraceAbi) -> Result<StaticJobCpuMetadataKnown> {
        let pipeline = crate::pathtrace::pipelines::PipelineCache::static_cpu_metadata()?;
        Ok(StaticJobCpuMetadataKnown {
            job_inline_bytes: direct::<Self>()?,
            job_ready_arc_bytes: arc_layout::<AtomicBool>()?,
            static_recipe_profile_arc_bytes: arc_layout::<StaticRecipeProfile>()?,
            fixed_no_wake_qualification_arc_bytes:
                FixedNoWakeFrameQualification::static_arc_layout_bytes()?,
            refit_request_owner_arc_bytes: arc_layout::<()>()?,
            outcome_swap_arc_bytes: mul(arc_layout::<AtomicU8>()?, 2)?,
            batch_completion_callback_box_bytes: factory_layout(batch_completion)?,
            tracer: PathTracer::static_known_cpu_metadata(abi)?,
            pipeline_domain_registry: pipeline.domain_registry,
            pipeline_trace_registered_heap_upper_bytes: pipeline.trace_registered_heap_upper_bytes,
            pipeline_display_registered_heap_upper_bytes: pipeline
                .display_registered_heap_upper_bytes,
            pipeline_factory_owned_heap_upper_bytes: pipeline.factory_owned_heap_upper_bytes,
            missing_bounds: MISSING,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of_val;
    #[test]
    fn static_known_parts_keep_three_seven_span_callbacks_and_explicit_missing_lifetimes() {
        let compact = RenderJob::static_known_cpu_metadata(TraceAbi::Compact4).unwrap();
        let extended = RenderJob::static_known_cpu_metadata(TraceAbi::Extended8).unwrap();
        for (plan, n) in [(compact, 3), (extended, 7)] {
            assert_eq!(plan.job_inline_bytes, size_of::<RenderJob>() as u64);
            assert_eq!(
                plan.static_recipe_profile_arc_bytes,
                RenderJob::static_recipe_profile_heap_bytes().unwrap()
            );
            assert_eq!(
                plan.static_recipe_profile_arc_bytes,
                arc_layout::<StaticRecipeProfile>().unwrap()
            );
            assert!(
                plan.static_recipe_profile_arc_bytes
                    >= size_of::<StaticRecipeProfile>() as u64
                        + 2 * size_of::<AtomicUsize>() as u64
            );
            assert_eq!(
                plan.fixed_no_wake_qualification_arc_bytes,
                arc_layout::<FixedNoWakeFrameQualification>().unwrap()
            );
            assert_eq!(plan.tracer.scene_buffer_count, n);
            assert_eq!(
                plan.tracer.snapshot_lock_arc_bytes,
                arc_layout::<AtomicBool>().unwrap()
            );
            assert!(size_of::<PathTracer>() >= size_of::<AccumulationPages>());
            assert_eq!(
                plan.tracer.scene_buffer_heap_bytes,
                n as u64 * size_of::<ManagedBuffer>() as u64
            );
            assert_eq!(
                plan.tracer.upload_state_arcs_per_encoder_bytes,
                n as u64 * arc_layout::<AtomicU8>().unwrap()
            );
            assert_eq!(
                plan.tracer.upload_callback_boxes_per_encoder_bytes,
                n as u64 * factory_layout(upload_completion).unwrap()
            );
            assert_eq!(
                plan.tracer
                    .upload_scene_use_callback_boxes_per_encoder_bytes,
                n as u64 * instance_refit::scene_use_callback_layout().unwrap()
            );
            assert_eq!(
                plan.outcome_swap_arc_bytes,
                2 * arc_layout::<AtomicU8>().unwrap()
            );
            assert_eq!(plan.missing_bounds, MISSING);
            assert_eq!(plan.tracer.missing_bounds, MISSING);
            assert!(plan.tracer.empty_material_patch_tree_upper_bytes > 0);
            assert_eq!(
                plan.pipeline_domain_registry.service_value_inline_bytes,
                size_of::<crate::pathtrace::pipelines::PipelineCache>() as u64
            );
        }
        assert_eq!(
            compact.pipeline_trace_registered_heap_upper_bytes,
            extended.pipeline_trace_registered_heap_upper_bytes
        );
        assert_eq!(
            upload_states(usize::MAX),
            Err(ResourceBudgetError::Overflow)
        );
        #[repr(align(64))]
        struct Aligned([u8; 64]);
        assert_eq!(Aligned([2; 64]).0[0], 2);
        assert_eq!(arc_layout::<Aligned>().unwrap(), 128);
    }
    #[test]
    fn exact_scene_capacity_and_dispatch_sources_are_shared_with_production() {
        for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
            let count = scene_buffer_count(abi);
            let buffers = reserve_scene_buffers(count).unwrap();
            assert!(buffers.is_empty());
            assert_eq!(buffers.capacity(), count);
            assert_eq!(dispatch_source(count, 0), DispatchSource::Uniform);
            for slot in 1..=count {
                assert_eq!(
                    dispatch_source(count, slot),
                    DispatchSource::Scene(slot - 1)
                );
            }
            assert_eq!(
                dispatch_source(count, count + 1),
                DispatchSource::Accumulation
            );
            for slot in count + 2..9 {
                assert_eq!(dispatch_source(count, slot), DispatchSource::Uniform);
            }
        }
        assert!(reserve_scene_buffers(usize::MAX).is_err());
    }
    #[test]
    fn upload_factory_layout_and_completion_or_abandon_keep_the_original_guard() {
        for complete in [false, true] {
            let state = Arc::new(AtomicU8::new(0));
            let weak = Arc::downgrade(&state);
            let callback = upload_completion(UploadGuard(state.clone()));
            assert_eq!(
                factory_layout(upload_completion).unwrap(),
                size_of_val(&callback) as u64
            );
            assert_eq!(Arc::strong_count(&state), 2);
            if complete {
                callback();
            } else {
                drop(callback);
            }
            assert_eq!(state.load(Ordering::Acquire), if complete { 1 } else { 2 });
            assert_eq!(Arc::strong_count(&state), 1);
            drop(state);
            assert!(weak.upgrade().is_none());
        }
    }
    #[test]
    fn map_factory_layout_and_success_error_abandon_preserve_result_before_signal() {
        for outcome in 0..3 {
            let result = Arc::new(Mutex::new(None));
            let signal = GpuReadbackSignal::new();
            let callback = map_completion(MapGuard {
                result: result.clone(),
                signal: signal.clone(),
                finished: false,
            });
            assert_eq!(
                factory_layout(map_completion).unwrap(),
                size_of_val(&callback) as u64
            );
            assert!(!signal.is_complete());
            assert_eq!(Arc::strong_count(&result), 2);
            match outcome {
                0 => callback(Ok(())),
                1 => callback(Err(wgpu::BufferAsyncError)),
                _ => drop(callback),
            }
            assert!(signal.is_complete());
            // The concrete retained value and Arc layout contain the fixed
            // original BufferAsyncError, not a guessed string allocation.
            assert_eq!(size_of::<wgpu::BufferAsyncError>(), 0);
            assert!(!std::mem::needs_drop::<ReadbackCompletionResult>());
            assert_eq!(
                PathTracer::static_known_cpu_metadata(TraceAbi::Compact4)
                    .unwrap()
                    .readback_result_arc_bytes,
                arc_layout::<Mutex<Option<ReadbackCompletionResult>>>().unwrap()
            );
            let value = result.lock().unwrap().take().unwrap();
            if let Err(ReadbackCompletionError::Map(error)) = &value {
                assert_eq!(error, &wgpu::BufferAsyncError);
                assert!(std::error::Error::source(value.as_ref().unwrap_err()).is_some());
            }
            match outcome {
                0 => assert!(value.is_ok()),
                1 => assert_eq!(
                    value.unwrap_err().to_string(),
                    "Error occurred when trying to async map a buffer"
                ),
                _ => assert_eq!(
                    value.unwrap_err().to_string(),
                    "Readback encoder was discarded before submission"
                ),
            }
            assert_eq!(Arc::strong_count(&result), 1);
            assert_eq!(Arc::strong_count(&signal), 1);
        }
    }
}
