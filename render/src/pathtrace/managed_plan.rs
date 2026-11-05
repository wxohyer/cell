//! Known renderer metadata ingredients, not a complete CPU admission permit.
//! Every result remains Incomplete. Counts describe registered owners and one
//! encoder/stats call, never unproven Native actors or historical callback tails.
use super::{TraceAbi, job::RenderJob};
use crate::core::{
    device_resources::DeviceResources,
    frame_resources::{FrameResourceBudget, FrameResourceLimits},
    resource_budget::{DeviceBudget, DeviceBudgetLimits, FramePins, ResourceBudgetError},
};

type Result<T> = std::result::Result<T, ResourceBudgetError>;

/// Output evidence only; callers cannot use it as an input to grant coverage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StaticRecipeProfileEvidence {
    Prospective,
    QualifiedActiveJob,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RendererManagedMissingBound {
    StaticJobProfileNotEnforced,
    FixedFrameAndSignalNoWakeNotProven,
    NativeDriverAndExternalActors,
    HistoricalCallbackAndSignalTails,
    RegisteredLedgerExternalWeakAndOrdinaryDropTails,
    LedgerOpenAndRetiringFrameLifetimes,
    PipelineExternalOwnersRetirementAndEviction,
    AdditionalDomainServicesAndScopedRegistryOwners,
    WgpuOwnedWrapperAndCallbackStorage,
    ReadbackNativeErrorStorage,
    StatsResultCountAndRetainedLifetime,
    HostCallbacksReportsAndFailureStorage,
    SourceLoaderPhaseBeforeFactoryAdmission,
}
const MISSING: [RendererManagedMissingBound; 13] = [
    RendererManagedMissingBound::StaticJobProfileNotEnforced,
    RendererManagedMissingBound::FixedFrameAndSignalNoWakeNotProven,
    RendererManagedMissingBound::NativeDriverAndExternalActors,
    RendererManagedMissingBound::HistoricalCallbackAndSignalTails,
    RendererManagedMissingBound::RegisteredLedgerExternalWeakAndOrdinaryDropTails,
    RendererManagedMissingBound::LedgerOpenAndRetiringFrameLifetimes,
    RendererManagedMissingBound::PipelineExternalOwnersRetirementAndEviction,
    RendererManagedMissingBound::AdditionalDomainServicesAndScopedRegistryOwners,
    RendererManagedMissingBound::WgpuOwnedWrapperAndCallbackStorage,
    RendererManagedMissingBound::ReadbackNativeErrorStorage,
    RendererManagedMissingBound::StatsResultCountAndRetainedLifetime,
    RendererManagedMissingBound::HostCallbacksReportsAndFailureStorage,
    RendererManagedMissingBound::SourceLoaderPhaseBeforeFactoryAdmission,
];
/// Fixed missing conditions. Actual Job/profile constructors can discharge
/// only the restrictions they enforce; a prospective size does not grant them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RendererManagedMissingBounds {
    profile_required: bool,
    fixed_frame_required: bool,
}
impl RendererManagedMissingBounds {
    pub fn contains(self, bound: RendererManagedMissingBound) -> bool {
        match bound {
            RendererManagedMissingBound::StaticJobProfileNotEnforced => self.profile_required,
            RendererManagedMissingBound::FixedFrameAndSignalNoWakeNotProven => {
                self.fixed_frame_required
            }
            _ => true,
        }
    }
    pub fn iter(self) -> impl Iterator<Item = RendererManagedMissingBound> {
        MISSING
            .into_iter()
            .filter(move |bound| self.contains(*bound))
    }
}
/// Scope exclusions. Unknown managed owners stay in MissingBound instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RendererManagedExclusion {
    ExecutionStack,
    AllocatorBookkeepingAndFragmentation,
    PlatformSynchronizationRuntime,
    OpaqueBackendDriverCompiler,
    GpuPhysicalPayload,
}
const EXCLUSIONS: [RendererManagedExclusion; 5] = [
    RendererManagedExclusion::ExecutionStack,
    RendererManagedExclusion::AllocatorBookkeepingAndFragmentation,
    RendererManagedExclusion::PlatformSynchronizationRuntime,
    RendererManagedExclusion::OpaqueBackendDriverCompiler,
    RendererManagedExclusion::GpuPhysicalPayload,
];
/// Informational value layouts. These are not added to the heap reserve: the
/// caller may already own them inline, and execution-stack storage is excluded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RendererManagedInlineLayouts {
    job_bytes: u64,
    frame_budget_bytes: u64,
    frame_pins_bytes: u64,
    returned_stats_bytes: u64,
}
impl RendererManagedInlineLayouts {
    pub fn job_bytes(self) -> u64 {
        self.job_bytes
    }
    pub fn frame_budget_bytes(self) -> u64 {
        self.frame_budget_bytes
    }
    pub fn frame_pins_bytes(self) -> u64 {
        self.frame_pins_bytes
    }
    pub fn returned_stats_bytes(self) -> u64 {
        self.returned_stats_bytes
    }
}
/// Conditional ingredients for one static Job and its named owner subset. This
/// does not bound all allocations reachable from a public/shared DeviceResources.
#[derive(Clone, Copy, Debug)]
pub struct RendererManagedKnownSubset {
    abi: TraceAbi,
    limits: DeviceBudgetLimits,
    registered_resident_heap_bytes: u64,
    one_encoder_heap_bytes: u64,
    one_stats_call_heap_bytes: u64,
    known_heap_reserve_bytes: u64,
    inline: RendererManagedInlineLayouts,
    readback_capacity: usize,
    evidence: StaticRecipeProfileEvidence,
    fixed_no_wake_frame_limits: Option<FrameResourceLimits>,
    missing: RendererManagedMissingBounds,
}
impl RendererManagedKnownSubset {
    pub fn abi(&self) -> TraceAbi {
        self.abi
    }
    pub fn device_limits(&self) -> DeviceBudgetLimits {
        self.limits
    }
    pub fn registered_resident_heap_bytes(&self) -> u64 {
        self.registered_resident_heap_bytes
    }
    pub fn one_encoder_heap_bytes(&self) -> u64 {
        self.one_encoder_heap_bytes
    }
    pub fn one_stats_call_heap_bytes(&self) -> u64 {
        self.one_stats_call_heap_bytes
    }
    pub fn inline_layouts(&self) -> RendererManagedInlineLayouts {
        self.inline
    }
    pub fn readback_capacity(&self) -> usize {
        self.readback_capacity
    }
    /// Output evidence from the actual strict Job profile, never an input permit.
    pub fn fixed_no_wake_frame_limits(&self) -> Option<FrameResourceLimits> {
        self.fixed_no_wake_frame_limits
    }
}
/// No Complete variant: reserving known ingredients never grants a full 512 MiB
/// CPU budget or a lifetime/concurrency guarantee. Missing is not zero bytes.
#[derive(Clone, Copy, Debug)]
pub enum RendererManagedPlan {
    Incomplete(RendererManagedKnownSubset),
}
fn sum(parts: impl IntoIterator<Item = u64>) -> Result<u64> {
    parts.into_iter().try_fold(0u64, |total, part| {
        total.checked_add(part).ok_or(ResourceBudgetError::Overflow)
    })
}
impl RendererManagedPlan {
    /// Pure prospective layout. `limits` must be the same value later passed to
    /// DeviceResources::new; this method allocates no owner and queries no device.
    pub fn static_recipe(abi: TraceAbi, limits: DeviceBudgetLimits) -> Result<Self> {
        if limits.max_inflight_frames != 1 {
            return Err(ResourceBudgetError::LimitExceeded(
                "static recipe plan requires one inflight frame",
            ));
        }
        let job = RenderJob::static_known_cpu_metadata(abi)?;
        let tracer = job.tracer;
        let registry = job.pipeline_domain_registry;
        let ledger = DeviceBudget::static_registered_cpu_metadata(limits)?;
        let frame = FrameResourceBudget::static_readback_cpu_layout(1)?;
        let submission = DeviceResources::static_frame_submission_callback_layout()?;
        let stats = DeviceBudget::static_stats_cpu_metadata(limits)?;
        // Combined pins <= P. Both tree formulas are affine, so an endpoint
        // covers every legal resource/physical split without promising two P's.
        let resource_pins = FramePins::forecast_cpu_metadata(limits.max_frame_pins, 0)?;
        let physical_pins = FramePins::forecast_cpu_metadata(0, limits.max_frame_pins)?;
        let open_pins_heap = resource_pins
            .owned_heap_upper_bytes
            .max(physical_pins.owned_heap_upper_bytes);
        let registered_resident_heap_bytes = sum([
            job.job_ready_arc_bytes,
            job.refit_request_owner_arc_bytes,
            job.static_recipe_profile_arc_bytes,
            job.fixed_no_wake_qualification_arc_bytes,
            tracer.scene_buffer_heap_bytes,
            tracer.empty_material_patch_tree_upper_bytes,
            tracer.scene_use_arc_bytes,
            tracer.snapshot_lock_arc_bytes,
            registry.domain_arc_allocation_bytes,
            registry.instance_arc_allocation_bytes,
            registry.device_arc_allocation_bytes,
            registry.queue_arc_allocation_bytes,
            registry.budget_arc_allocation_bytes,
            registry.service_registry_heap_upper_bytes,
            registry.empty_scope_registry_heap_upper_bytes,
            registry.device_lost_callback_box_bytes,
            job.pipeline_trace_registered_heap_upper_bytes,
            job.pipeline_display_registered_heap_upper_bytes,
            job.pipeline_factory_owned_heap_upper_bytes,
            // Arc<DeviceBudget> above already includes its inline, and the
            // service Arc already includes PipelineCache and pool headers.
            ledger.owned_heap_upper_bytes,
        ])?;
        let one_encoder_heap_bytes = sum([
            job.outcome_swap_arc_bytes,
            job.batch_completion_callback_box_bytes,
            tracer.upload_state_arcs_per_encoder_bytes,
            tracer.upload_callback_boxes_per_encoder_bytes,
            tracer.upload_scene_use_callback_boxes_per_encoder_bytes,
            tracer.sampling_scene_use_callback_box_bytes,
            tracer.readback_result_arc_bytes,
            tracer.readback_map_callback_box_bytes,
            tracer.readback_scene_use_callback_box_bytes,
            frame.readback_vec_heap_bytes,
            frame.registered_signal_arc_bytes,
            // 续块创建新帧 signal 时，ticket 尚持有上一块已完成的 signal。
            frame.registered_signal_arc_bytes,
            // Includes FrameSubmission inline. Ledger Arc referent is already
            // in the ledger subtotal. Moving signals Vec creates no second heap.
            submission.callback_box_bytes,
            open_pins_heap,
        ])?;
        let one_stats_call_heap_bytes = stats.simultaneous_heap_upper_bytes;
        let known_heap_reserve_bytes = sum([
            registered_resident_heap_bytes,
            one_encoder_heap_bytes,
            one_stats_call_heap_bytes,
        ])?;
        Ok(Self::Incomplete(RendererManagedKnownSubset {
            abi,
            limits,
            registered_resident_heap_bytes,
            one_encoder_heap_bytes,
            one_stats_call_heap_bytes,
            known_heap_reserve_bytes,
            inline: RendererManagedInlineLayouts {
                job_bytes: job.job_inline_bytes,
                frame_budget_bytes: frame.frame_inline_bytes,
                frame_pins_bytes: resource_pins.inline_bytes,
                returned_stats_bytes: stats.returned_stats_inline_bytes,
            },
            readback_capacity: frame.readback_capacity,
            evidence: StaticRecipeProfileEvidence::Prospective,
            fixed_no_wake_frame_limits: None,
            missing: RendererManagedMissingBounds {
                profile_required: true,
                fixed_frame_required: true,
            },
        }))
    }
    pub fn known(&self) -> &RendererManagedKnownSubset {
        let Self::Incomplete(known) = self;
        known
    }
    /// A known-subset pre-reservation, never a complete CPU allocation permit.
    pub fn known_heap_reserve_bytes(&self) -> u64 {
        self.known().known_heap_reserve_bytes
    }
    pub fn missing(&self) -> RendererManagedMissingBounds {
        self.known().missing
    }
    pub fn profile_evidence(&self) -> StaticRecipeProfileEvidence {
        self.known().evidence
    }
    pub fn exclusions(&self) -> &'static [RendererManagedExclusion] {
        &EXCLUSIONS
    }
}
impl RenderJob {
    /// The actual private runtime profile authenticates this Job's restrictions
    /// and, only for the strict factory, fixed/no-wake frame creation/validation.
    /// All external actor/signal/wrapper/lifetime gaps survive.
    pub fn qualified_renderer_managed_plan(
        &mut self,
    ) -> std::result::Result<RendererManagedPlan, String> {
        self.validate_static_recipe_for_export()?;
        let mut plan = RendererManagedPlan::static_recipe(
            self.actual_abi(),
            self.cleanup_device_resources().budget().limits(),
        )
        .map_err(|e| e.to_string())?;
        let RendererManagedPlan::Incomplete(known) = &mut plan;
        known.evidence = StaticRecipeProfileEvidence::QualifiedActiveJob;
        known.missing.profile_required = false;
        known.fixed_no_wake_frame_limits = self.fixed_no_wake_frame_limits();
        known.missing.fixed_frame_required = known.fixed_no_wake_frame_limits.is_none();
        Ok(plan)
    }
}

#[cfg(test)]
#[path = "managed_plan_tests.rs"]
mod tests;
