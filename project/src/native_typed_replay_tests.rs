//! Closed scalar output accounting only; no claim of cold material/identity proof.
use super::*;
use crate::ProjectDomainWorkingState;

fn change(asset: db::AssetId, label: &str) -> ProjectChangeSet {
    let mut ids = SequenceIdGenerator::new(0x3dc905);
    let catalog = db::ResourceCatalog::new(ids.generate(), "native replay fixture");
    let diff = || cell_semantics::SemanticDiff {
        changes: vec![cell_semantics::SemanticChange::PropertyChanged {
            target: cell_semantics::SemanticRef::persistent(
                "qa.cause".parse().unwrap(),
                *asset.as_raw(),
            ),
            property: "qa.value".parse().unwrap(),
            before: Some(cell_semantics::SemanticValue::Text("before".into())),
            after: Some(cell_semantics::SemanticValue::Text("after".into())),
        }],
    };
    let meta = |revision, dirty| crate::session_recovery::RecoveryCopyMeta {
        domain: "qa.native-cause".into(),
        revision,
        dirty,
    };
    ProjectChangeSet::from_domain_delta(
        ids.generate(),
        label,
        &catalog,
        ProjectResourceOperation::ApplyDomainDelta {
            asset,
            schema: "qa.native-cause".into(),
            before: meta(0, false),
            after: meta(1, true),
            delta: serde_json::Value::Null,
            reversed: false,
        },
        asset,
        crate::ProjectDomainDeltaResult {
            delta: serde_json::Value::Null,
            diff: diff(),
            reverse_diff: diff(),
        },
    )
}

#[test]
fn native_typed_replay_success_keeps_spent_resident_and_only_adds_new_diff_shell() {
    let adapter = Adapter::new();
    let root = Root {
        required: true,
        retained: Some(1024),
    };
    let (asset, request) = request();
    let change = change(asset, "small paired diff");
    let retained = result_allocation::diffs(&change).unwrap().bytes;
    let mut b = refs::Budget::cold();
    let before = b.remaining_allowance();
    replay_typed_cause(
        &adapter,
        asset,
        &root,
        0,
        &request,
        512,
        &mut b,
        |scope, bounded| {
            assert!(bounded);
            scope.work(11)?;
            scope.stage(13)?;
            scope.resident(17)?;
            Ok((
                change,
                DomainResultAllocation {
                    bytes: 8192,
                    work: 4096,
                },
            ))
        },
    )
    .unwrap();
    let after = b.remaining_allowance();
    assert_eq!(before.work - after.work, PEAK + 512);
    assert_eq!(before.stage - after.stage, PEAK);
    assert_eq!(before.resident - after.resident, 17 + retained);
    assert!(retained < PEAK);
}

#[test]
fn native_typed_replay_errors_burn_original_peak() {
    let (asset, request) = request();
    for failure in 0..4 {
        let adapter = Adapter::new();
        adapter.reject.store(failure == 3, Ordering::SeqCst);
        let root = Root {
            required: true,
            retained: Some(1024),
        };
        let mut b = refs::Budget::cold();
        let before = b.remaining_allowance();
        let result = replay_typed_cause(
            &adapter,
            asset,
            &root,
            0,
            &request,
            512,
            &mut b,
            |scope, _| {
                assert_ne!(failure, 3, "rejected validator must not enter run");
                scope.resident(17)?;
                if failure == 0 {
                    return Err(refs::invalid("fixture run failed"));
                }
                let change = if failure == 1 {
                    let mut ids = SequenceIdGenerator::new(0x3dc906);
                    ProjectChangeSet::from_verified_domain_noop(
                        ids.generate(),
                        "unrelated output",
                        &db::ResourceCatalog::new(ids.generate(), "fixture"),
                        asset,
                    )
                } else {
                    let change = change(asset, &"x".repeat(PEAK as usize));
                    assert!(result_allocation::diffs(&change).unwrap().bytes > PEAK);
                    change
                };
                Ok((change, DomainResultAllocation::default()))
            },
        );
        assert!(result.is_err());
        let after = b.remaining_allowance();
        assert_eq!(before.work - after.work, PEAK + 512);
        assert_eq!(before.stage - after.stage, PEAK);
        assert_eq!(before.resident - after.resident, PEAK);
    }
}

#[test]
fn native_typed_replay_requires_original_peak_before_run() {
    let adapter = Adapter::new();
    let root = Root {
        required: true,
        retained: Some(1024),
    };
    let (asset, request) = request();
    let mut b = refs::Budget::cold();
    b.resident(b.remaining_allowance().resident - (PEAK - 1))
        .unwrap();
    assert!(
        replay_typed_cause(
            &adapter,
            asset,
            &root,
            0,
            &request,
            512,
            &mut b,
            |_, _| panic!("original peak must fit before run")
        )
        .is_err()
    );
    assert_eq!(adapter.validations.load(Ordering::SeqCst), 0);
}

#[test]
fn native_typed_replay_without_opt_in_keeps_old_full_burn() {
    let adapter = Adapter {
        supported: false,
        ..Adapter::new()
    };
    let root = Root {
        required: true,
        retained: Some(1024),
    };
    let (asset, request) = request();
    let mut b = refs::Budget::cold();
    let before = b.remaining_allowance();
    replay_typed_cause(&adapter, asset, &root, 0, &request, 512, &mut b, |_, _| {
        Ok((change(asset, "small"), DomainResultAllocation::default()))
    })
    .unwrap();
    let after = b.remaining_allowance();
    assert_eq!(before.work - after.work, PEAK + 512);
    assert_eq!(before.stage - after.stage, PEAK);
    assert_eq!(before.resident - after.resident, PEAK);
}

struct MetricsRoot(Root);
impl crate::ProjectDomainWorkingState for MetricsRoot {
    fn schema(&self) -> &str {
        self.0.schema()
    }
    fn encoded_size_upper_bound(&self) -> usize {
        1
    }
    fn requires_transition_budget(&self) -> bool {
        true
    }
    fn retained_root_upper_bound(&self) -> Option<u64> {
        Some(1024)
    }
    fn preparation_metrics(&self) -> Option<crate::ProjectDomainPreparationMetrics> {
        Some(crate::ProjectDomainPreparationMetrics {
            canonical_bytes: 1,
            snapshot_bytes: 1,
            snapshot_rows: 1,
            retained_bytes: 1024,
            static_schema_bytes: 0,
            style_projection_bytes: 0,
            style_work_units: 0,
            style_staged_bytes: 0,
        })
    }
    fn prepare_action(
        &self,
        a: db::AssetId,
        r: u64,
        q: &cell_semantics::SemanticActionRequest,
    ) -> Result<Option<crate::ProjectDomainDeltaResult>, ProjectCommandError> {
        self.0.prepare_action(a, r, q)
    }
    fn transition(
        &self,
        v: &serde_json::Value,
        r: bool,
    ) -> Result<Arc<dyn crate::ProjectDomainWorkingState>, ProjectCommandError> {
        self.0.transition(v, r)
    }
    fn encode(&self) -> Vec<u8> {
        self.0.encode()
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &[]
    }
}

#[test]
fn native_typed_replay_metrics_some_keeps_original_settlement() {
    let adapter = Adapter::new();
    let root = MetricsRoot(Root {
        required: true,
        retained: Some(1024),
    });
    let (asset, request) = request();
    let change = change(asset, "original metrics");
    let retained = result_allocation::diffs(&change).unwrap();
    let mut b = refs::Budget::cold();
    let before = b.remaining_allowance();
    replay_typed_cause(&adapter, asset, &root, 0, &request, 512, &mut b, |_, _| {
        Ok((change, DomainResultAllocation::default()))
    })
    .unwrap();
    let after = b.remaining_allowance();
    assert_eq!(
        before.work - after.work,
        512 + 16 + 512 * 4 + retained.work * 4
    );
    assert_eq!(before.stage - after.stage, 8 + retained.bytes * 2);
    assert_eq!(before.resident - after.resident, retained.bytes);
}
