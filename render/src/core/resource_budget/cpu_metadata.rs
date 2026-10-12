//! CPU layouts owned by the existing resource ledger, not a second admission budget.
//! Tree nodes are conservative locked-Rust B=6 bounds; opaque backend, platform
//! synchronization/runtime and allocator internals, and resource payloads are excluded.
//! Queries create no containers/payloads; a cold platform mutex may allocate internally.
use super::*;
use std::{
    alloc::Layout,
    mem::{align_of, size_of},
    sync::atomic::AtomicUsize,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuMetadataFootprint {
    /// Direct value layout; omit when already included in a parent value.
    pub inline_bytes: u64,
    pub owned_heap_upper_bytes: u64,
    /// Real retiring owners, or the forecast's bounded transient coexistence.
    pub transient_upper_bytes: u64,
}
/// Known layout for one stats() construction and one returned result. The two
/// trees coexist during construction; retaining old results or concurrent calls
/// needs an independent caller bound. Not a CPU allowance or ledger re-count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(any(feature = "pathtrace", test))]
pub(crate) struct StatsCpuMetadataLayout {
    pub returned_stats_inline_bytes: u64,
    pub returned_by_class_heap_upper_bytes: u64,
    pub temporary_keys_inline_bytes: u64,
    pub temporary_keys_heap_upper_bytes: u64,
    pub simultaneous_heap_upper_bytes: u64,
    pub missing_result_lifetime_bound: bool,
}
// No wildcard: adding a ResourceClass requires reviewing this bound.
#[cfg(any(feature = "pathtrace", test))]
fn resource_class_ordinal(class: ResourceClass) -> usize {
    match class {
        ResourceClass::Geometry => 0,
        ResourceClass::Texture => 1,
        ResourceClass::Material => 2,
        ResourceClass::Instance => 3,
        ResourceClass::Effect => 4,
        ResourceClass::Gaussian => 5,
        ResourceClass::ViewTarget => 6,
        ResourceClass::Upload => 7,
        ResourceClass::Readback => 8,
        ResourceClass::PipelineAuxiliary => 9,
        ResourceClass::Other => 10,
    }
}
impl DeviceBudget {
    /// Typed scratch for stats(), using the same limits the actual ledger
    /// enforces. This computes no stats and creates no temporary collection.
    #[cfg(any(feature = "pathtrace", test))]
    pub(crate) fn static_stats_cpu_metadata(
        limits: DeviceBudgetLimits,
    ) -> Result<StatsCpuMetadataLayout> {
        let classes = limits
            .max_resources
            .min(count_add(resource_class_ordinal(ResourceClass::Other), 1)?);
        let pins = limits
            .max_inflight_frames
            .checked_mul(limits.max_frame_pins)
            .ok_or(ResourceBudgetError::Overflow)?;
        // Submitted strong leases retain their physical records; distinct keys
        // cannot exceed either the physical cap or aggregate per-frame pin cap.
        let keys = limits.max_resources.min(pins);
        let returned_by_class_heap_upper_bytes = tree::<ResourceClass, u64>(classes)?;
        let temporary_keys_heap_upper_bytes = tree::<PhysicalKey, u64>(keys)?;
        let simultaneous_heap_upper_bytes = add(
            returned_by_class_heap_upper_bytes,
            temporary_keys_heap_upper_bytes,
        )?;
        let returned_stats_inline_bytes = direct::<DeviceBudgetStats>();
        let temporary_keys_inline_bytes = direct::<BTreeMap<PhysicalKey, u64>>();
        add(
            simultaneous_heap_upper_bytes,
            add(returned_stats_inline_bytes, temporary_keys_inline_bytes)?,
        )?;
        Ok(StatsCpuMetadataLayout {
            returned_stats_inline_bytes,
            returned_by_class_heap_upper_bytes,
            temporary_keys_inline_bytes,
            temporary_keys_heap_upper_bytes,
            simultaneous_heap_upper_bytes,
            missing_result_lifetime_bound: true,
        })
    }
}
impl CpuMetadataFootprint {
    pub fn total_upper_bytes(self) -> Result<u64> {
        add(
            add(self.inline_bytes, self.owned_heap_upper_bytes)?,
            self.transient_upper_bytes,
        )
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RetiringFrameCpuMetadata {
    pub batches: usize,
    pub frames: usize,
    pub resource_pins: usize,
    pub physical_pins: usize,
    /// Includes actual guard value, moved trees and conservative referent Arc layouts.
    pub upper_bytes: u64,
}
impl RetiringFrameCpuMetadata {
    pub(super) fn checked_add(self, rhs: Self) -> Option<Self> {
        Some(Self {
            batches: self.batches.checked_add(rhs.batches)?,
            frames: self.frames.checked_add(rhs.frames)?,
            resource_pins: self.resource_pins.checked_add(rhs.resource_pins)?,
            physical_pins: self.physical_pins.checked_add(rhs.physical_pins)?,
            upper_bytes: self.upper_bytes.checked_add(rhs.upper_bytes)?,
        })
    }
    pub(super) fn checked_sub(self, rhs: Self) -> Option<Self> {
        Some(Self {
            batches: self.batches.checked_sub(rhs.batches)?,
            frames: self.frames.checked_sub(rhs.frames)?,
            resource_pins: self.resource_pins.checked_sub(rhs.resource_pins)?,
            physical_pins: self.physical_pins.checked_sub(rhs.physical_pins)?,
            upper_bytes: self.upper_bytes.checked_sub(rhs.upper_bytes)?,
        })
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuMetadataCoverageGaps {
    pub unsubmitted_frames: bool,
    pub external_weak_consumer_owners: bool,
    pub ordinary_owner_drop_chains: bool,
    pub retiring_frames: bool,
    pub retiring_batches: bool,
}
impl CpuMetadataCoverageGaps {
    pub fn any(self) -> bool {
        self.unsubmitted_frames
            || self.external_weak_consumer_owners
            || self.ordinary_owner_drop_chains
            || self.retiring_frames
            || self.retiring_batches
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceBudgetCpuMetadata {
    pub generation: u64,
    pub valid: bool,
    pub physical_records: usize,
    pub consumers: usize,
    pub consumer_members: usize,
    pub submitted_frames: usize,
    pub submitted_resource_pins: usize,
    pub submitted_physical_pins: usize,
    pub retiring: RetiringFrameCpuMetadata,
    pub footprint: CpuMetadataFootprint,
    /// Registered live owners plus explicit retiring frames only. Caller pins,
    /// external weak-only owners and concurrent ordinary destructor tails are gaps.
    pub coverage_gaps: CpuMetadataCoverageGaps,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FramePinsCpuMetadata {
    pub generation: u64,
    pub resource_pins: usize,
    pub physical_pins: usize,
    /// The two trees and this value only; referenced allocations belong to the ledger.
    pub footprint: CpuMetadataFootprint,
}
/// Prospective maxima, not a snapshot of current resource counts. The caller
/// must enforce every declared limit before allocating. Existing GPU admission
/// does not enforce the optional open/retiring/weak-owner lifetime bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuMetadataWorkloadLimits {
    pub max_physical_records: usize,
    pub max_consumers: usize,
    pub max_members_per_consumer: usize,
    pub max_submitted_frames: usize,
    pub max_resource_pins_per_frame: usize,
    pub max_physical_pins_per_frame: usize,
    pub max_unsubmitted_frames: Option<usize>,
    pub max_external_weak_consumer_owners: Option<usize>,
    /// Concurrent ordinary owner-drop chains, through the Arc deallocation tail.
    pub max_ordinary_owner_drop_chains: Option<usize>,
    pub max_retiring_frames: Option<usize>,
    pub max_retiring_batches: Option<usize>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CpuMetadataForecastCoverage {
    MissingBounds(CpuMetadataCoverageGaps),
    /// Conditional layout bound for the declared workload, not an admission lease
    /// and not coverage of pools, registry, PathTracer, payloads, platform
    /// synchronization/runtime internals or opaque backend.
    CallerBounded,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuMetadataForecast {
    /// None whenever a required lifetime/concurrency bound is missing.
    pub footprint: Option<CpuMetadataFootprint>,
    pub coverage: CpuMetadataForecastCoverage,
}
fn add(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b).ok_or(ResourceBudgetError::Overflow)
}
fn mul(a: u64, b: usize) -> Result<u64> {
    a.checked_mul(u64::try_from(b).map_err(|_| ResourceBudgetError::Overflow)?)
        .ok_or(ResourceBudgetError::Overflow)
}
fn count_add(a: usize, b: usize) -> Result<usize> {
    a.checked_add(b).ok_or(ResourceBudgetError::Overflow)
}
fn direct<T>() -> u64 {
    size_of::<T>() as u64
}
fn arc_layout<T>() -> Result<u64> {
    let (layout, _) = Layout::new::<[AtomicUsize; 2]>()
        .extend(Layout::new::<T>())
        .map_err(|_| ResourceBudgetError::Overflow)?;
    Ok(layout.pad_to_align().size() as u64)
}
// Same conservative locked-Rust B=6 node envelope as the tracing input model;
// kept private here, without an optional core -> pathtrace dependency.
fn tree_node<K, V>() -> Result<u64> {
    let alignment = align_of::<K>()
        .max(align_of::<V>())
        .max(align_of::<usize>()) as u64;
    let slots = mul(add(direct::<K>(), direct::<V>())?, 11)?;
    add(
        add(slots, add(mul(direct::<usize>(), 13)?, 4)?)?,
        mul(alignment, 8)?,
    )
}
fn tree<K, V>(entries: usize) -> Result<u64> {
    mul(tree_node::<K, V>()?, count_add(entries, 1)?)
}
fn pin_trees(resources: usize, physical: usize) -> Result<u64> {
    add(
        tree::<(ConsumerId, PhysicalKey), ResourceLease>(resources)?,
        tree::<PhysicalKey, PhysicalLease>(physical)?,
    )
}
fn retired_referents(resources: usize, physical: usize) -> Result<u64> {
    let per_resource = add(
        add(
            arc_layout::<ConsumerBinding>()?,
            arc_layout::<ConsumerOwner>()?,
        )?,
        arc_layout::<PhysicalAllocation>()?,
    )?;
    add(
        mul(per_resource, resources)?,
        mul(arc_layout::<PhysicalAllocation>()?, physical)?,
    )
}
fn live_ledger_heap(
    physical: usize,
    consumers: usize,
    members: usize,
    frames: usize,
    member_trees: u64,
    frame_trees: u64,
) -> Result<u64> {
    let values = [
        arc_layout::<Ledger>()?,
        tree::<PhysicalKey, PhysicalRecord>(physical)?,
        tree::<ConsumerId, ConsumerRecord>(consumers)?,
        tree::<SubmissionId, FrameRecord>(frames)?,
        member_trees,
        frame_trees,
        mul(arc_layout::<PhysicalAllocation>()?, physical)?,
        mul(arc_layout::<ConsumerOwner>()?, consumers)?,
        mul(arc_layout::<ConsumerBinding>()?, members)?,
    ];
    values.into_iter().try_fold(0, add)
}
/// The two tree envelopes are affine in their entry counts. Every allowed
/// split r+p<=limit is bounded by one of the endpoints, including both roots.
#[cfg(any(feature = "pathtrace", test))]
fn combined_pin_tree_upper(limit: usize) -> Result<u64> {
    Ok(pin_trees(limit, 0)?.max(pin_trees(0, limit)?))
}
impl DeviceBudget {
    /// Registered ledger owners only, computed from the actual enforced caps.
    /// No query, allocation, or caller promise about external lifetimes. A zero
    /// transient field means unmodelled, not that open/retiring/drop tails vanish.
    /// Its inline bytes are already included when the parent counts Arc<Self>.
    #[cfg(any(feature = "pathtrace", test))]
    pub(crate) fn static_registered_cpu_metadata(
        limits: DeviceBudgetLimits,
    ) -> Result<CpuMetadataFootprint> {
        let members = limits
            .max_consumers
            .checked_mul(limits.max_resources)
            .ok_or(ResourceBudgetError::Overflow)?;
        let member_trees = mul(
            tree::<PhysicalKey, Weak<ConsumerBinding>>(limits.max_resources)?,
            limits.max_consumers,
        )?;
        // FramePins::retain enforces the combined resource+physical count.
        let frame_trees = mul(
            combined_pin_tree_upper(limits.max_frame_pins)?,
            limits.max_inflight_frames,
        )?;
        let footprint = CpuMetadataFootprint {
            inline_bytes: direct::<Self>(),
            owned_heap_upper_bytes: live_ledger_heap(
                limits.max_resources,
                limits.max_consumers,
                members,
                limits.max_inflight_frames,
                member_trees,
                frame_trees,
            )?,
            transient_upper_bytes: 0,
        };
        footprint.total_upper_bytes()?;
        Ok(footprint)
    }
}

impl DeviceBudget {
    /// No temporary trees, Vecs, Arc upgrades or GPU/driver queries. This is an
    /// accounting-owner observation, never future free CPU allowance. Platform
    /// synchronization may initialize private storage on the first lock; that
    /// runtime allocation is outside the managed layout scope.
    pub fn cpu_metadata(&self) -> Result<DeviceBudgetCpuMetadata> {
        let state = lock(&self.inner.state);
        if state.cpu_metadata_overflow {
            return Err(ResourceBudgetError::Overflow);
        }
        let mut members = 0;
        let mut member_trees = 0;
        for c in state.consumers.values() {
            members = count_add(members, c.members.len())?;
            member_trees = add(
                member_trees,
                tree::<PhysicalKey, Weak<ConsumerBinding>>(c.members.len())?,
            )?;
        }
        let mut resources = 0;
        let mut physical = 0;
        let mut frame_trees = 0;
        for f in state.frames.values() {
            resources = count_add(resources, f.resources.len())?;
            physical = count_add(physical, f.physical.len())?;
            frame_trees = add(frame_trees, pin_trees(f.resources.len(), f.physical.len())?)?;
        }
        let footprint = CpuMetadataFootprint {
            inline_bytes: direct::<DeviceBudget>(),
            owned_heap_upper_bytes: live_ledger_heap(
                state.physical.len(),
                state.consumers.len(),
                members,
                state.frames.len(),
                member_trees,
                frame_trees,
            )?,
            transient_upper_bytes: state.cpu_retiring.upper_bytes,
        };
        footprint.total_upper_bytes()?;
        Ok(DeviceBudgetCpuMetadata {
            generation: self.generation(),
            valid: state.valid,
            physical_records: state.physical.len(),
            consumers: state.consumers.len(),
            consumer_members: members,
            submitted_frames: state.frames.len(),
            submitted_resource_pins: resources,
            submitted_physical_pins: physical,
            retiring: state.cpu_retiring,
            footprint,
            coverage_gaps: CpuMetadataCoverageGaps {
                unsubmitted_frames: true,
                external_weak_consumer_owners: true,
                ordinary_owner_drop_chains: true,
                ..Default::default()
            },
        })
    }
    /// Pure prospective layout for this ledger plus explicitly bounded caller
    /// frame/weak lifetimes. Bounds are promises the caller must enforce; this
    /// method neither reserves CPU bytes nor changes GPU admission limits.
    pub fn forecast_cpu_metadata(
        limits: DeviceBudgetLimits,
        w: CpuMetadataWorkloadLimits,
    ) -> Result<CpuMetadataForecast> {
        if w.max_physical_records > limits.max_resources
            || w.max_consumers > limits.max_consumers
            || w.max_members_per_consumer > w.max_physical_records
            || w.max_submitted_frames > limits.max_inflight_frames
            || count_add(w.max_resource_pins_per_frame, w.max_physical_pins_per_frame)?
                > limits.max_frame_pins
        {
            return Err(ResourceBudgetError::LimitExceeded(
                "CPU metadata workload exceeds declared device bounds",
            ));
        }
        if (w.max_resource_pins_per_frame > 0
            && (w.max_consumers == 0 || w.max_members_per_consumer == 0))
            || (w.max_physical_pins_per_frame > 0 && w.max_physical_records == 0)
        {
            return Err(ResourceBudgetError::LimitExceeded(
                "CPU metadata pin bounds lack referenced owners",
            ));
        }
        let gaps = CpuMetadataCoverageGaps {
            unsubmitted_frames: w.max_unsubmitted_frames.is_none(),
            external_weak_consumer_owners: w.max_external_weak_consumer_owners.is_none(),
            ordinary_owner_drop_chains: w.max_ordinary_owner_drop_chains.is_none(),
            retiring_frames: w.max_retiring_frames.is_none(),
            retiring_batches: w.max_retiring_batches.is_none(),
        };
        if gaps.any() {
            return Ok(CpuMetadataForecast {
                footprint: None,
                coverage: CpuMetadataForecastCoverage::MissingBounds(gaps),
            });
        }
        let (open, weak, drop_chains, retired, batches) = (
            w.max_unsubmitted_frames.unwrap(),
            w.max_external_weak_consumer_owners.unwrap(),
            w.max_ordinary_owner_drop_chains.unwrap(),
            w.max_retiring_frames.unwrap(),
            w.max_retiring_batches.unwrap(),
        );
        if retired > 0 && batches == 0 {
            return Err(ResourceBudgetError::LimitExceeded(
                "CPU metadata retiring frames require an owner batch",
            ));
        }
        let members = w
            .max_consumers
            .checked_mul(w.max_members_per_consumer)
            .ok_or(ResourceBudgetError::Overflow)?;
        let each_pin_tree =
            pin_trees(w.max_resource_pins_per_frame, w.max_physical_pins_per_frame)?;
        let owned = live_ledger_heap(
            w.max_physical_records,
            w.max_consumers,
            members,
            w.max_submitted_frames,
            mul(
                tree::<PhysicalKey, Weak<ConsumerBinding>>(w.max_members_per_consumer)?,
                w.max_consumers,
            )?,
            mul(each_pin_tree, w.max_submitted_frames)?,
        )?;
        let open_upper = mul(add(direct::<FramePins>(), each_pin_tree)?, open)?;
        // Each batch may be an invalidation map; summing (n+1) roots across
        // batches equals a conservative single tree(retired)+extra empty roots.
        let retired_outer = if batches == 0 {
            0
        } else {
            mul(
                tree_node::<SubmissionId, FrameRecord>()?,
                count_add(retired, batches)?,
            )?
        };
        let retired_upper = add(
            add(mul(direct::<RetiredFramePins>(), batches)?, retired_outer)?,
            mul(
                add(
                    each_pin_tree,
                    retired_referents(
                        w.max_resource_pins_per_frame,
                        w.max_physical_pins_per_frame,
                    )?,
                )?,
                retired,
            )?,
        )?;
        let footprint = CpuMetadataFootprint {
            inline_bytes: direct::<DeviceBudget>(),
            owned_heap_upper_bytes: add(owned, mul(arc_layout::<ConsumerOwner>()?, weak)?)?,
            transient_upper_bytes: add(
                add(open_upper, retired_upper)?,
                mul(retired_referents(1, 0)?, drop_chains)?,
            )?,
        };
        footprint.total_upper_bytes()?;
        Ok(CpuMetadataForecast {
            footprint: Some(footprint),
            coverage: CpuMetadataForecastCoverage::CallerBounded,
        })
    }
}
impl FramePins {
    /// Direct owner only. The shared ledger allocation and referenced resources
    /// are excluded; after submit the moved trees belong to the ledger query.
    pub fn cpu_metadata(&self) -> Result<FramePinsCpuMetadata> {
        Ok(FramePinsCpuMetadata {
            generation: self.generation(),
            resource_pins: self.resources.len(),
            physical_pins: self.physical.len(),
            footprint: Self::forecast_cpu_metadata(self.resources.len(), self.physical.len())?,
        })
    }
    pub fn forecast_cpu_metadata(
        resource_pins: usize,
        physical_pins: usize,
    ) -> Result<CpuMetadataFootprint> {
        count_add(resource_pins, physical_pins)?;
        let footprint = CpuMetadataFootprint {
            inline_bytes: direct::<FramePins>(),
            owned_heap_upper_bytes: pin_trees(resource_pins, physical_pins)?,
            transient_upper_bytes: 0,
        };
        footprint.total_upper_bytes()?;
        Ok(footprint)
    }
}
pub(super) fn retirement_charge(payload: &RetiredFramePayload) -> Result<RetiringFrameCpuMetadata> {
    let mut result = RetiringFrameCpuMetadata {
        batches: 1,
        upper_bytes: direct::<RetiredFramePins>(),
        ..Default::default()
    };
    let mut add_frame = |f: &FrameRecord| -> Result<()> {
        result.frames = count_add(result.frames, 1)?;
        result.resource_pins = count_add(result.resource_pins, f.resources.len())?;
        result.physical_pins = count_add(result.physical_pins, f.physical.len())?;
        result.upper_bytes = add(
            result.upper_bytes,
            add(
                pin_trees(f.resources.len(), f.physical.len())?,
                retired_referents(f.resources.len(), f.physical.len())?,
            )?,
        )?;
        Ok(())
    };
    match payload {
        RetiredFramePayload::One(frame) => add_frame(frame)?,
        RetiredFramePayload::Many(frames) => {
            for frame in frames.values() {
                add_frame(frame)?;
            }
            result.upper_bytes = add(
                result.upper_bytes,
                tree::<SubmissionId, FrameRecord>(frames.len())?,
            )?;
        }
    }
    Ok(result)
}

#[cfg(test)]
#[path = "cpu_metadata_tests.rs"]
mod tests;

#[cfg(test)]
mod stats_layout_tests {
    use super::*;
    #[test]
    fn one_stats_result_and_temporary_unique_keys_have_a_simultaneous_sum() {
        let limits = DeviceBudgetLimits {
            max_resources: 2,
            max_consumers: 1,
            max_inflight_frames: 2,
            max_frame_pins: 3,
            ..DeviceBudgetLimits::default()
        };
        let budget = DeviceBudget::new(139, limits);
        let consumer = budget
            .register_consumer(ConsumerKind::Other, ConsumerBudgetLimits::default())
            .unwrap();
        let resource = |n, class, bytes| {
            budget
                .reserve(
                    &consumer,
                    PhysicalKey {
                        digest: [n; 32],
                        representation: [0; 32],
                    },
                    ResourceInfo { class, bytes },
                )
                .unwrap()
                .commit()
                .unwrap()
        };
        let a = resource(1, ResourceClass::Texture, 4);
        let b = resource(2, ResourceClass::Upload, 8);
        let mut first = FramePins::new(&budget).unwrap();
        first.retain_resource(&a).unwrap();
        first.retain_resource(&b).unwrap();
        let mut second = FramePins::new(&budget).unwrap();
        second.retain_resource(&a).unwrap();
        let first = first.submit().unwrap();
        let second = second.submit().unwrap();
        let stats = budget.stats();
        assert_eq!(stats.by_class.len(), 2);
        assert_eq!(stats.inflight_physical_bytes, 12);
        let plan = DeviceBudget::static_stats_cpu_metadata(limits).unwrap();
        assert_eq!(
            plan.returned_by_class_heap_upper_bytes,
            tree::<ResourceClass, u64>(2).unwrap()
        );
        assert_eq!(
            plan.temporary_keys_heap_upper_bytes,
            tree::<PhysicalKey, u64>(2).unwrap()
        );
        assert_eq!(
            plan.simultaneous_heap_upper_bytes,
            plan.returned_by_class_heap_upper_bytes + plan.temporary_keys_heap_upper_bytes
        );
        assert!(plan.simultaneous_heap_upper_bytes > plan.returned_by_class_heap_upper_bytes);
        assert_eq!(
            plan.returned_stats_inline_bytes,
            size_of::<DeviceBudgetStats>() as u64
        );
        assert!(plan.missing_result_lifetime_bound);
        first.complete();
        second.complete();
        assert_eq!(stats.by_class.len(), 2); // returned tree remains alive after input frames retire
    }
    #[test]
    fn stats_layout_keeps_empty_roots_and_checks_pin_count_overflow() {
        let limits = DeviceBudgetLimits {
            max_resources: 0,
            max_inflight_frames: 0,
            max_frame_pins: 0,
            ..DeviceBudgetLimits::default()
        };
        let layout = DeviceBudget::static_stats_cpu_metadata(limits).unwrap();
        assert_eq!(
            layout.returned_by_class_heap_upper_bytes,
            tree::<ResourceClass, u64>(0).unwrap()
        );
        assert_eq!(
            layout.temporary_keys_heap_upper_bytes,
            tree::<PhysicalKey, u64>(0).unwrap()
        );
        assert!(
            layout.returned_by_class_heap_upper_bytes > 0
                && layout.temporary_keys_heap_upper_bytes > 0
        );
        assert_eq!(
            DeviceBudget::static_stats_cpu_metadata(DeviceBudgetLimits {
                max_inflight_frames: usize::MAX,
                max_frame_pins: 2,
                ..DeviceBudgetLimits::default()
            }),
            Err(ResourceBudgetError::Overflow)
        );
    }
    #[test]
    fn every_current_class_is_in_the_exhaustive_ordinal_bound() {
        let classes = [
            ResourceClass::Geometry,
            ResourceClass::Texture,
            ResourceClass::Material,
            ResourceClass::Instance,
            ResourceClass::Effect,
            ResourceClass::Gaussian,
            ResourceClass::ViewTarget,
            ResourceClass::Upload,
            ResourceClass::Readback,
            ResourceClass::PipelineAuxiliary,
            ResourceClass::Other,
        ];
        for (ordinal, class) in classes.into_iter().enumerate() {
            assert_eq!(resource_class_ordinal(class), ordinal);
        }
        let plan = DeviceBudget::static_stats_cpu_metadata(DeviceBudgetLimits::default()).unwrap();
        assert_eq!(
            plan.returned_by_class_heap_upper_bytes,
            tree::<ResourceClass, u64>(classes.len()).unwrap()
        );
        assert!(plan.missing_result_lifetime_bound);
    }
}

#[cfg(test)]
mod static_registered_layout_tests {
    use super::*;
    #[test]
    fn endpoint_bound_covers_every_allowed_combined_pin_split() {
        for cap in 0..32 {
            let upper = combined_pin_tree_upper(cap).unwrap();
            for resources in 0..=cap {
                for physical in 0..=cap - resources {
                    assert!(pin_trees(resources, physical).unwrap() <= upper);
                }
            }
            assert_eq!(
                upper,
                pin_trees(cap, 0).unwrap().max(pin_trees(0, cap).unwrap())
            );
        }
    }
    #[test]
    fn registered_subset_covers_real_cpu_ledger_without_claiming_open_or_retired_owners() {
        let limits = DeviceBudgetLimits {
            max_resources: 2,
            max_consumers: 2,
            max_inflight_frames: 1,
            max_frame_pins: 3,
            ..Default::default()
        };
        let budget = DeviceBudget::new(173, limits);
        let first = budget
            .register_consumer(ConsumerKind::Other, ConsumerBudgetLimits::default())
            .unwrap();
        let second = budget
            .register_consumer(ConsumerKind::Other, ConsumerBudgetLimits::default())
            .unwrap();
        let make = |consumer: &ConsumerLease, id| {
            budget
                .reserve(
                    consumer,
                    PhysicalKey {
                        digest: [id; 32],
                        representation: [0; 32],
                    },
                    ResourceInfo {
                        class: ResourceClass::Geometry,
                        bytes: 4,
                    },
                )
                .unwrap()
                .commit()
                .unwrap()
        };
        let a = make(&first, 1);
        let b = make(&second, 2);
        let mut pins = FramePins::new(&budget).unwrap();
        pins.retain_resource(&a).unwrap();
        pins.retain_resource(&b).unwrap();
        let submitted = pins.submit().unwrap();
        let actual = budget.cpu_metadata().unwrap();
        let known = DeviceBudget::static_registered_cpu_metadata(limits).unwrap();
        assert!(known.owned_heap_upper_bytes >= actual.footprint.owned_heap_upper_bytes);
        assert_eq!(known.inline_bytes, actual.footprint.inline_bytes);
        assert_eq!(known.transient_upper_bytes, 0); // absent from this subset, not a lifetime promise
        assert!(actual.coverage_gaps.unsubmitted_frames);
        assert!(actual.coverage_gaps.external_weak_consumer_owners);
        assert!(actual.coverage_gaps.ordinary_owner_drop_chains);
        submitted.complete();
    }
    #[test]
    fn registered_empty_roots_monotonic_caps_and_checked_overflow() {
        let empty = DeviceBudgetLimits {
            max_resources: 0,
            max_consumers: 0,
            max_inflight_frames: 0,
            max_frame_pins: 0,
            ..Default::default()
        };
        let baseline = DeviceBudget::static_registered_cpu_metadata(empty).unwrap();
        assert!(baseline.owned_heap_upper_bytes > 0);
        let one = DeviceBudget::static_registered_cpu_metadata(DeviceBudgetLimits {
            max_resources: 1,
            max_consumers: 1,
            max_inflight_frames: 1,
            max_frame_pins: 1,
            ..empty
        })
        .unwrap();
        assert!(one.owned_heap_upper_bytes > baseline.owned_heap_upper_bytes);
        for limits in [
            DeviceBudgetLimits {
                max_resources: usize::MAX,
                max_consumers: 2,
                ..empty
            },
            DeviceBudgetLimits {
                max_resources: 2,
                max_consumers: usize::MAX,
                ..empty
            },
            DeviceBudgetLimits {
                max_inflight_frames: usize::MAX,
                max_frame_pins: 2,
                ..empty
            },
            DeviceBudgetLimits {
                max_frame_pins: usize::MAX,
                ..empty
            },
        ] {
            assert_eq!(
                DeviceBudget::static_registered_cpu_metadata(limits),
                Err(ResourceBudgetError::Overflow)
            );
        }
    }
}
