use super::*;

fn limits() -> DeviceBudgetLimits {
    DeviceBudgetLimits {
        max_physical_bytes: 512 * 1024 * 1024,
        max_resources: 1024,
        max_consumers: 8,
        max_inflight_frames: 1,
        max_frame_pins: 1024,
    }
}

#[test]
fn prospective_plan_is_incomplete_with_fixed_capacity_and_explicit_managed_gaps() {
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let plan = RendererManagedPlan::static_recipe(abi, limits()).unwrap();
        let RendererManagedPlan::Incomplete(known) = plan;
        assert_eq!(known.abi(), abi);
        assert_eq!(known.readback_capacity(), 1);
        assert_eq!(known.device_limits().max_resources, 1024);
        assert_eq!(known.device_limits().max_consumers, 8);
        assert_eq!(known.device_limits().max_inflight_frames, 1);
        assert_eq!(known.device_limits().max_frame_pins, 1024);
        assert_eq!(known.device_limits().max_physical_bytes, 512 * 1024 * 1024);
        assert_eq!(
            plan.profile_evidence(),
            StaticRecipeProfileEvidence::Prospective
        );
        assert_eq!(plan.missing().iter().count(), 13);
        for missing in MISSING {
            assert!(plan.missing().contains(missing));
        }
        assert_eq!(plan.exclusions(), &EXCLUSIONS);
        assert!(
            plan.missing()
                .contains(RendererManagedMissingBound::WgpuOwnedWrapperAndCallbackStorage)
        );
        assert!(
            plan.missing()
                .contains(RendererManagedMissingBound::HostCallbacksReportsAndFailureStorage)
        );
        assert!(plan.known_heap_reserve_bytes() > 0);
    }
}

#[test]
fn resident_heap_counts_profile_once_and_omits_already_embedded_inline_values() {
    let plan = RendererManagedPlan::static_recipe(TraceAbi::Compact4, limits()).unwrap();
    let job = RenderJob::static_known_cpu_metadata(TraceAbi::Compact4).unwrap();
    let t = job.tracer;
    let r = job.pipeline_domain_registry;
    let ledger = DeviceBudget::static_registered_cpu_metadata(limits()).unwrap();
    let without_profile = sum([
        job.job_ready_arc_bytes,
        job.refit_request_owner_arc_bytes,
        job.fixed_no_wake_qualification_arc_bytes,
        t.scene_buffer_heap_bytes,
        t.empty_material_patch_tree_upper_bytes,
        t.scene_use_arc_bytes,
        t.snapshot_lock_arc_bytes,
        r.domain_arc_allocation_bytes,
        r.instance_arc_allocation_bytes,
        r.device_arc_allocation_bytes,
        r.queue_arc_allocation_bytes,
        r.budget_arc_allocation_bytes,
        r.service_registry_heap_upper_bytes,
        r.empty_scope_registry_heap_upper_bytes,
        r.device_lost_callback_box_bytes,
        job.pipeline_trace_registered_heap_upper_bytes,
        job.pipeline_display_registered_heap_upper_bytes,
        job.pipeline_factory_owned_heap_upper_bytes,
        ledger.owned_heap_upper_bytes,
    ])
    .unwrap();
    assert_eq!(
        plan.known().registered_resident_heap_bytes() - without_profile,
        RenderJob::static_recipe_profile_heap_bytes().unwrap()
    );
    assert_eq!(ledger.inline_bytes, r.budget_value_inline_bytes);
    assert!(r.service_value_inline_bytes > 0);
    assert_eq!(
        plan.known().inline_layouts().job_bytes(),
        job.job_inline_bytes
    );
    // Neither the DeviceBudget inline nor PipelineCache/pool headers nor Job
    // direct value is an extra heap term in the checked equality above.
    assert_eq!(
        plan.known_heap_reserve_bytes(),
        plan.known().registered_resident_heap_bytes()
            + plan.known().one_encoder_heap_bytes()
            + plan.known().one_stats_call_heap_bytes()
    );
}

#[test]
fn one_encoder_counts_real_captures_signal_vec_move_and_one_stats_call() {
    let plan = RendererManagedPlan::static_recipe(TraceAbi::Extended8, limits()).unwrap();
    let job = RenderJob::static_known_cpu_metadata(TraceAbi::Extended8).unwrap();
    let t = job.tracer;
    let frame = FrameResourceBudget::static_readback_cpu_layout(1).unwrap();
    let submit = DeviceResources::static_frame_submission_callback_layout().unwrap();
    let pin_r = FramePins::forecast_cpu_metadata(1024, 0).unwrap();
    let pin_p = FramePins::forecast_cpu_metadata(0, 1024).unwrap();
    let expected = sum([
        job.outcome_swap_arc_bytes,
        job.batch_completion_callback_box_bytes,
        t.upload_state_arcs_per_encoder_bytes,
        t.upload_callback_boxes_per_encoder_bytes,
        t.upload_scene_use_callback_boxes_per_encoder_bytes,
        t.sampling_scene_use_callback_box_bytes,
        t.readback_result_arc_bytes,
        t.readback_map_callback_box_bytes,
        t.readback_scene_use_callback_box_bytes,
        frame.readback_vec_heap_bytes,
        frame.registered_signal_arc_bytes,
        frame.registered_signal_arc_bytes,
        submit.callback_box_bytes,
        pin_r
            .owned_heap_upper_bytes
            .max(pin_p.owned_heap_upper_bytes),
    ])
    .unwrap();
    assert_eq!(plan.known().one_encoder_heap_bytes(), expected);
    assert!(submit.callback_box_bytes >= submit.receipt_inline_bytes_included);
    assert_eq!(
        plan.known().inline_layouts().frame_budget_bytes(),
        frame.frame_inline_bytes
    );
    assert_eq!(
        plan.known().inline_layouts().frame_pins_bytes(),
        pin_r.inline_bytes
    );
    let stats = DeviceBudget::static_stats_cpu_metadata(limits()).unwrap();
    assert_eq!(
        plan.known().one_stats_call_heap_bytes(),
        stats.returned_by_class_heap_upper_bytes + stats.temporary_keys_heap_upper_bytes
    );
    assert_eq!(
        plan.known().inline_layouts().returned_stats_bytes(),
        stats.returned_stats_inline_bytes
    );
    assert!(
        plan.missing()
            .contains(RendererManagedMissingBound::HistoricalCallbackAndSignalTails)
    );
    assert!(
        plan.missing()
            .contains(RendererManagedMissingBound::StatsResultCountAndRetainedLifetime)
    );
}

#[test]
fn compact_extended_difference_comes_only_from_real_three_seven_span_owners() {
    let compact = RendererManagedPlan::static_recipe(TraceAbi::Compact4, limits()).unwrap();
    let extended = RendererManagedPlan::static_recipe(TraceAbi::Extended8, limits()).unwrap();
    let c = RenderJob::static_known_cpu_metadata(TraceAbi::Compact4)
        .unwrap()
        .tracer;
    let e = RenderJob::static_known_cpu_metadata(TraceAbi::Extended8)
        .unwrap()
        .tracer;
    assert_eq!((c.scene_buffer_count, e.scene_buffer_count), (3, 7));
    assert_eq!(
        extended.known().registered_resident_heap_bytes()
            - compact.known().registered_resident_heap_bytes(),
        e.scene_buffer_heap_bytes - c.scene_buffer_heap_bytes
    );
    let extra_callbacks = e.upload_state_arcs_per_encoder_bytes
        - c.upload_state_arcs_per_encoder_bytes
        + e.upload_callback_boxes_per_encoder_bytes
        - c.upload_callback_boxes_per_encoder_bytes
        + e.upload_scene_use_callback_boxes_per_encoder_bytes
        - c.upload_scene_use_callback_boxes_per_encoder_bytes;
    assert_eq!(
        extended.known().one_encoder_heap_bytes() - compact.known().one_encoder_heap_bytes(),
        extra_callbacks
    );
    assert_eq!(
        extended.known().one_stats_call_heap_bytes(),
        compact.known().one_stats_call_heap_bytes()
    );
    assert_eq!(extended.missing(), compact.missing());
}

#[test]
fn legacy_profile_keeps_frame_gap_and_prospective_layout_grants_no_qualification() {
    // Pure missing-policy test; does not pretend that a GPU Job was qualified.
    let prospective = RendererManagedMissingBounds {
        profile_required: true,
        fixed_frame_required: true,
    };
    let job_checked = RendererManagedMissingBounds {
        profile_required: false,
        fixed_frame_required: true,
    };
    assert_eq!(job_checked.iter().count(), 12);
    for missing in MISSING {
        assert_eq!(
            job_checked.contains(missing),
            missing != RendererManagedMissingBound::StaticJobProfileNotEnforced
        );
        assert!(prospective.contains(missing));
    }
    let _: fn(&mut RenderJob) -> std::result::Result<RendererManagedPlan, String> =
        RenderJob::qualified_renderer_managed_plan;
    assert!(job_checked.contains(RendererManagedMissingBound::FixedFrameAndSignalNoWakeNotProven));
    assert!(job_checked.contains(RendererManagedMissingBound::NativeDriverAndExternalActors));
    assert!(
        job_checked.contains(
            RendererManagedMissingBound::RegisteredLedgerExternalWeakAndOrdinaryDropTails
        )
    );
}

#[test]
fn invalid_frame_profile_and_all_checked_overflow_paths_fail_without_gpu() {
    for frames in [0, 2, usize::MAX] {
        assert!(
            RendererManagedPlan::static_recipe(
                TraceAbi::Compact4,
                DeviceBudgetLimits {
                    max_inflight_frames: frames,
                    ..limits()
                }
            )
            .is_err()
        );
    }
    assert_eq!(sum([u64::MAX, 1]), Err(ResourceBudgetError::Overflow));
    for next in [
        DeviceBudgetLimits {
            max_resources: usize::MAX,
            ..limits()
        },
        DeviceBudgetLimits {
            max_consumers: usize::MAX,
            ..limits()
        },
        DeviceBudgetLimits {
            max_frame_pins: usize::MAX,
            ..limits()
        },
    ] {
        assert!(matches!(
            RendererManagedPlan::static_recipe(TraceAbi::Compact4, next),
            Err(ResourceBudgetError::Overflow)
        ));
    }
}

#[test]
fn strict_frame_policy_closes_only_its_own_missing_condition() {
    // Private policy matrix only; actual Core factory tests and GPU Job tests
    // establish enforcement. This is not a pretend runtime qualification.
    let strict = RendererManagedMissingBounds {
        profile_required: false,
        fixed_frame_required: false,
    };
    assert_eq!(strict.iter().count(), 11);
    for missing in MISSING {
        assert_eq!(
            strict.contains(missing),
            !matches!(
                missing,
                RendererManagedMissingBound::StaticJobProfileNotEnforced
                    | RendererManagedMissingBound::FixedFrameAndSignalNoWakeNotProven
            )
        );
    }
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let prospective = RendererManagedPlan::static_recipe(abi, limits()).unwrap();
        assert_eq!(prospective.known().fixed_no_wake_frame_limits(), None);
        assert!(
            prospective
                .missing()
                .contains(RendererManagedMissingBound::FixedFrameAndSignalNoWakeNotProven)
        );
        assert!(
            RenderJob::static_known_cpu_metadata(abi)
                .unwrap()
                .fixed_no_wake_qualification_arc_bytes
                > 0
        );
    }
}
