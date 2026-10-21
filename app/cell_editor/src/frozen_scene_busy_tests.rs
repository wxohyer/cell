//! Busy is pending work on the same frozen plan; permanent failures keep the accepted prefix.
use super::*;
use scene_editor::{SceneLoadPlan, SceneLoadStepBudget, SceneSnapshotRequest};

fn one_object() -> SceneLoadStepBudget {
    SceneLoadStepBudget {
        max_payload_bytes: 16 * 1024 * 1024,
        max_objects: 1,
    }
}

async fn described<'a>(
    fixture: &'a Fixture,
    frozen: &'a FrozenRunInput,
    context: OperationContext,
) -> (FrozenSceneReader<'a>, SceneLoadPlan) {
    let reader = FrozenSceneReader::new(frozen, &fixture.port, frozen.root).unwrap();
    let plan = SceneLoadPlan::describe_with_reader(
        &reader,
        frozen.root.asset,
        SceneSnapshotRequest {
            project: frozen.project,
            revision: frozen.project_revision,
            limits: Default::default(),
            context,
        },
        cell_3d::display::ResourceDemand::FULL,
        None,
    )
    .await
    .unwrap();
    (reader, plan)
}

#[test]
fn formal_frozen_prepare_warm_checkpoint_preserves_inner_proof_through_retry_wrapper() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let frozen = f.freeze().await;
        let cache = Arc::new(editor_resources::resource_cache::ResourceCache::default());
        let authority = f.port.baseline();
        let cold = prepare_scene_with_cache(
            &frozen,
            &f.port,
            frozen.root,
            OperationContext::default(),
            Some(cache.clone()),
        )
        .await
        .unwrap();
        f.port.reads.borrow_mut().clear();
        f.port.authorization_calls.set(0);
        f.port.authorization_busy.set(20);
        let warm = prepare_scene_with_cache(
            &frozen,
            &f.port,
            frozen.root,
            OperationContext::default(),
            Some(cache.clone()),
        )
        .await
        .unwrap();
        assert_eq!(
            f.port.authorization_busy.get(),
            0,
            "formal wrapper preserves the original Busy wait policy"
        );
        assert!(
            f.port.authorization_calls.get() > 20,
            "warm proof still requires live grants"
        );
        assert_eq!(warm.source.stats.resource_bytes_read, 0);
        assert!(warm.source.stats.reused_resource_bytes > 0);
        assert!(warm.source.stats.resource_checkpoints > 0);
        // This fixture completes four payload/CPU objects in one ordinary eight-object batch.
        // Its two full root-author checkpoints are still accounted separately; resource
        // headers must cost zero. A wrapper that silently selects the default read fallback
        // adds both Model headers here and fails this production-entry regression.
        assert_eq!(
            warm.source.stats.authorization_bytes_read,
            2 * frozen.assets[&frozen.root].bytes.len() as u64,
            "retry wrapper must preserve zero-byte exact RESOURCE checkpoints"
        );
        assert_eq!(
            warm.source.ready_projection(),
            cold.source.ready_projection()
        );
        assert_eq!(f.port.baseline(), authority);
        let context = OperationContext::default();
        *f.port.cancel_on_authorization.borrow_mut() = Some(context.cancellation.clone());
        assert!(
            prepare_scene_with_cache(&frozen, &f.port, frozen.root, context, Some(cache.clone()))
                .await
                .err()
                .unwrap()
                .contains("Cancelled")
        );
        assert_eq!(f.port.baseline(), authority);
        f.deny(f.model).await;
        let denied = f.port.baseline();
        assert!(
            prepare_scene_with_cache(
                &frozen,
                &f.port,
                frozen.root,
                OperationContext::default(),
                Some(cache)
            )
            .await
            .err()
            .unwrap()
            .contains("PermissionDenied")
        );
        assert_eq!(f.port.baseline(), denied);
    });
}

#[test]
fn frozen_busy_beyond_one_read_limit_resumes_without_reloading_completed_batches() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let frozen = f.freeze().await;
        let before_author = f.port.baseline();
        let (reader, mut plan) = described(&f, &frozen, OperationContext::default()).await;
        plan.step_with_reader(&reader, one_object(), None)
            .await
            .unwrap();
        let accepted = plan.snapshot().clone();
        assert!(!accepted.blocks.is_empty());
        assert!(!plan.is_complete());
        let accepted_payload_reads: Vec<_> = f
            .port
            .reads
            .borrow()
            .iter()
            .filter(|r| r.role != "content")
            .map(|r| (r.asset, r.revision, r.role.clone()))
            .collect();
        assert!(!accepted_payload_reads.is_empty());
        f.port.authorization_calls.set(0);
        f.port.authorization_busy.set(20);
        let error = plan
            .step_with_reader(&reader, one_object(), None)
            .await
            .unwrap_err();
        assert_eq!(error.code(), Code::Busy);
        assert_eq!(f.port.authorization_calls.get(), 9);
        assert!(error.provider_message().starts_with("[step]"));
        assert!(plan.fatal_error().is_none());
        assert_eq!(plan.snapshot().stats, accepted.stats);
        assert_eq!(
            plan.snapshot().residency_generation,
            accepted.residency_generation
        );
        assert_eq!(plan.snapshot().readiness, accepted.readiness);
        // The remaining eleven Busy responses exceed another single read's limit.
        crate::project_controller::step_scene_plan_while_busy(
            &mut plan,
            &reader,
            one_object(),
            None,
        )
        .await
        .unwrap();
        assert_eq!(f.port.authorization_busy.get(), 0);
        while !plan.is_complete() {
            crate::project_controller::step_scene_plan_while_busy(
                &mut plan,
                &reader,
                one_object(),
                None,
            )
            .await
            .unwrap();
        }
        let payload_reads: Vec<_> = f
            .port
            .reads
            .borrow()
            .iter()
            .filter(|r| r.role != "content")
            .map(|r| (r.asset, r.revision, r.role.clone()))
            .collect();
        for key in accepted_payload_reads {
            assert_eq!(
                payload_reads
                    .iter()
                    .filter(|candidate| **candidate == key)
                    .count(),
                1
            );
        }
        for (hash, bytes) in &accepted.blocks {
            assert!(Arc::ptr_eq(&plan.snapshot().blocks[hash], bytes));
        }
        assert_eq!(f.port.baseline(), before_author);
    });
}

#[test]
fn runtime_retries_only_unconfirmed_batch_after_late_busy_exhaustion() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let frozen = f.freeze().await;
        let baseline = prepare_scene(&frozen, &f.port, frozen.root, OperationContext::default())
            .await
            .unwrap();
        let before_author = f.port.baseline();
        f.port.reads.borrow_mut().clear();
        f.port.authorization_busy.set(20);
        f.port.busy_after_payload.set(true);
        let prepared = prepare_scene(&frozen, &f.port, frozen.root, OperationContext::default())
            .await
            .unwrap();
        assert_eq!(f.port.authorization_busy.get(), 0);
        assert_eq!(prepared.source.scene, baseline.source.scene);
        assert_eq!(prepared.source.blocks, baseline.source.blocks);
        assert_eq!(prepared.source.readiness, baseline.source.readiness);
        assert_eq!(
            prepared.source.stats.resource_bytes_read,
            baseline.source.stats.resource_bytes_read
        );
        assert_eq!(f.port.baseline(), before_author);
    });
}

#[test]
fn frozen_busy_wait_stops_on_original_cancellation_or_revoked_permission() {
    pollster::block_on(async {
        for cancel in [false, true] {
            let f = Fixture::new().await;
            let frozen = f.freeze().await;
            let context = OperationContext::default();
            let (reader, mut plan) = described(&f, &frozen, context.clone()).await;
            plan.step_with_reader(&reader, one_object(), None)
                .await
                .unwrap();
            let accepted = plan.snapshot().clone();
            f.port.authorization_busy.set(20);
            assert_eq!(
                plan.step_with_reader(&reader, one_object(), None)
                    .await
                    .unwrap_err()
                    .code(),
                Code::Busy
            );
            assert!(plan.fatal_error().is_none());
            let expected = if cancel {
                context.cancellation.cancel();
                Code::Cancelled
            } else {
                f.port.authorization_busy.set(0);
                f.deny(f.model).await;
                Code::PermissionDenied
            };
            let before_author = f.port.baseline();
            let error = crate::project_controller::step_scene_plan_while_busy(
                &mut plan,
                &reader,
                one_object(),
                None,
            )
            .await
            .unwrap_err();
            assert_eq!(error.code(), expected, "{error:?}");
            assert_eq!(plan.fatal_error().unwrap().code(), expected);
            assert_eq!(plan.snapshot().stats, accepted.stats);
            assert_eq!(plan.snapshot().readiness, accepted.readiness);
            let calls = f.port.authorization_calls.get();
            assert_eq!(
                plan.step_with_reader(&reader, one_object(), None)
                    .await
                    .unwrap_err()
                    .code(),
                expected
            );
            assert_eq!(f.port.authorization_calls.get(), calls);
            assert_eq!(f.port.baseline(), before_author);
        }
    });
}

#[test]
fn runtime_scene_admission_waits_on_long_initial_authorization_without_rebuilding_frozen_input() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let frozen = f.freeze().await;
        let before_author = f.port.baseline();
        let frozen_fingerprint = frozen.fingerprint;
        f.port.reads.borrow_mut().clear();
        f.port.authorization_busy.set(20);
        let prepared = prepare_scene(&frozen, &f.port, frozen.root, OperationContext::default())
            .await
            .unwrap();
        assert_eq!(f.port.authorization_busy.get(), 0);
        assert_eq!(frozen.fingerprint, frozen_fingerprint);
        assert_eq!(prepared.key, frozen.root);
        assert_eq!(
            prepared.source.author_provenance().unwrap().content_hash(),
            frozen.assets[&frozen.root].fingerprint
        );
        assert_eq!(f.port.baseline(), before_author);
    });
}
