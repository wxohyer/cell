//! 私有数据别名/COW和原N费用账；不是CAS/权限或整个Cold验收。
use super::*;
use crate::history::reference_domain_full::{cold_diff_projection_for_test, settle_cold_replay};
use crate::reference_format::Budget;
use crate::{ProjectDocumentBytes, ProjectDomainPreparationMetrics, ProjectDomainWorkingState};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_semantics::{SemanticChange, SemanticDiff, SemanticIdentity, SemanticRef, SemanticValue};

struct Body(Vec<u8>);
impl ProjectDomainWorkingState for Body {
    fn schema(&self) -> &str {
        "qa.diff-loan"
    }
    fn encoded_size_upper_bound(&self) -> usize {
        self.0.len()
    }
    fn preparation_metrics(&self) -> Option<ProjectDomainPreparationMetrics> {
        Some(ProjectDomainPreparationMetrics {
            canonical_bytes: self.0.len() as u64,
            snapshot_bytes: 16,
            snapshot_rows: 1,
            retained_bytes: 512,
            static_schema_bytes: 32,
            style_projection_bytes: 0,
            style_work_units: 0,
            style_staged_bytes: 0,
        })
    }
    fn prepare_action(
        &self,
        _: AssetId,
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<Option<crate::ProjectDomainDeltaResult>, crate::ProjectCommandError> {
        Ok(None)
    }
    fn transition(
        &self,
        _: &serde_json::Value,
        _: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, crate::ProjectCommandError> {
        Err(crate::reference_format::invalid(
            "no reducer in data fixture",
        ))
    }
    fn encode(&self) -> Vec<u8> {
        self.0.clone()
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &[]
    }
}
fn setup() -> (
    db::ResourceCatalog,
    AssetId,
    ChangeSetId,
    ProjectWorkingCopy,
    ProjectWorkingCopy,
) {
    let mut ids = SequenceIdGenerator::new(0xd15000);
    let catalog = db::ResourceCatalog::new(ids.generate(), "diff data");
    let asset = ids.generate();
    let id = ids.generate();
    let body = |bytes: &[u8], revision, dirty| ProjectWorkingCopy {
        domain: "qa.diff-loan".into(),
        revision,
        dirty,
        bytes: ProjectDocumentBytes::with_baseline(Arc::new(Body(bytes.to_vec())), bytes.to_vec()),
    };
    (
        catalog,
        asset,
        id,
        body(b"before", 0, false),
        body(b"after", 1, true),
    )
}
fn target(asset: AssetId) -> SemanticRef {
    SemanticRef {
        kind: "a.b".parse().unwrap(),
        identity: SemanticIdentity::Persistent {
            id: *asset.as_raw(),
        },
    }
}
fn candidate(
    c: &db::ResourceCatalog,
    asset: AssetId,
    id: ChangeSetId,
    before: &ProjectWorkingCopy,
    after: &ProjectWorkingCopy,
    value: SemanticValue,
) -> ProjectChangeSet {
    let changes = |before, after, before_revision, after_revision, dirty| {
        vec![
            ProjectChange::Semantic {
                asset,
                diff: SemanticDiff {
                    changes: vec![SemanticChange::PropertyChanged {
                        target: target(asset),
                        property: "a.b".parse().unwrap(),
                        before: Some(before),
                        after: Some(after),
                    }],
                },
                before_author_revision: Some(before_revision),
                after_author_revision: Some(after_revision),
            },
            ProjectChange::WorkingCopyChanged { asset, dirty },
        ]
    };
    ProjectChangeSet::from_domain_edit(
        id,
        "data",
        None,
        c,
        asset,
        Some(before.clone()),
        before.clone(),
        after.clone(),
        None,
        changes(SemanticValue::Null, value.clone(), 0, 1, after.dirty),
        changes(value, SemanticValue::Null, 1, 0, before.dirty),
        "project.domain.edit",
        ProjectDependencyImpact::default(),
    )
}
fn costs(
    change: &ProjectChangeSet,
    before: &ProjectWorkingCopy,
    after: &ProjectWorkingCopy,
) -> (u64, u64, u64, u64) {
    let p = cold_diff_projection_for_test(change, false).unwrap();
    let m = before
        .bytes
        .working_state()
        .unwrap()
        .preparation_metrics()
        .unwrap();
    let n = after
        .bytes
        .working_state()
        .unwrap()
        .preparation_metrics()
        .unwrap();
    let work = (m.canonical_bytes + n.canonical_bytes) * 8
        + (m.snapshot_bytes + n.snapshot_bytes) * 4
        + p.work * 4
        + (m.static_schema_bytes + n.static_schema_bytes) * 4;
    let stage = (m.canonical_bytes + n.canonical_bytes) * 4
        + (m.snapshot_bytes + n.snapshot_bytes) * 2
        + p.bytes * 2
        + (m.static_schema_bytes + n.static_schema_bytes) * 2;
    (work, stage, p.bytes, p.work.max(p.bytes) * 4)
}

#[test]
fn private_diff_alias_keeps_operations_and_outer_data_independent_and_recovery_wire_identical() {
    let (c, a, id, b, n) = setup();
    let old = candidate(
        &c,
        a,
        id,
        &b,
        &n,
        SemanticValue::Text("q".repeat(65 * 1024)),
    );
    let (_, _, _, independent_before, independent_after) = setup();
    let mut next = candidate(
        &c,
        a,
        id,
        &independent_before,
        &independent_after,
        SemanticValue::Text("q".repeat(65 * 1024)),
    );
    let wire = serde_json::to_vec(&next.backup_record()).unwrap();
    let operations = next.operations().to_vec();
    assert!(next.share_domain_diff_payloads(&old));
    assert!(next.shares_domain_diff_payloads_with(&old));
    assert!(!next.shares_payload_with(&old));
    assert_eq!(next.operations(), operations);
    let [
        ProjectResourceOperation::SetWorkingCopy {
            before: Some(actual_before),
            after: Some(actual_after),
            ..
        },
    ] = next.operations()
    else {
        panic!("domain fixture");
    };
    assert!(actual_before.bytes.ptr_eq(&independent_before.bytes));
    assert!(!actual_before.bytes.ptr_eq(&b.bytes));
    assert!(actual_after.bytes.ptr_eq(&independent_after.bytes));
    assert!(!actual_after.bytes.ptr_eq(&n.bytes));
    assert_eq!(serde_json::to_vec(&next.backup_record()).unwrap(), wire);
    let recovered = ProjectChangeSet::from_recovery_record(&c, next.recovery_record());
    assert_eq!(recovered.forward_changes(), next.forward_changes());
    assert_eq!(recovered.reverse_changes(), next.reverse_changes());
    assert!(!recovered.shares_domain_diff_payloads_with(&old));
}

#[test]
fn nonunique_or_weak_outer_data_and_nan_or_different_native_values_cannot_alias() {
    let (c, a, id, b, n) = setup();
    let old = candidate(&c, a, id, &b, &n, SemanticValue::Text("q".into()));
    let mut next = candidate(&c, a, id, &b, &n, SemanticValue::Text("q".into()));
    let held = next.clone();
    let address = Arc::as_ptr(&next.data);
    assert!(!next.share_domain_diff_payloads(&old));
    assert_eq!(Arc::as_ptr(&next.data), address);
    drop(held);
    let weak = Arc::downgrade(&next.data);
    assert!(!next.share_domain_diff_payloads(&old));
    assert_eq!(Arc::as_ptr(&next.data), address);
    drop(weak);
    assert!(next.share_domain_diff_payloads(&old));
    let nan = candidate(&c, a, id, &b, &n, SemanticValue::Number(f64::NAN));
    let mut other_nan = candidate(&c, a, id, &b, &n, SemanticValue::Number(f64::NAN));
    assert!(!other_nan.share_domain_diff_payloads(&nan));
    let mut different = candidate(&c, a, id, &b, &n, SemanticValue::Text("different".into()));
    assert!(!different.share_domain_diff_payloads(&old));
    let mut flags = candidate(&c, a, id, &b, &n, SemanticValue::Text("q".into()));
    let data = Arc::get_mut(&mut flags.data).unwrap();
    let Some(ProjectChange::Semantic {
        before_author_revision,
        ..
    }) = Arc::get_mut(&mut data.forward_changes).unwrap().first_mut()
    else {
        panic!("semantic fixture");
    };
    *before_author_revision = None;
    assert!(
        !flags.share_domain_diff_payloads(&old),
        "serde-skipped native revision flags must still compare"
    );
    let plus = candidate(&c, a, id, &b, &n, SemanticValue::Number(0.0));
    let minus = candidate(&c, a, id, &b, &n, SemanticValue::Number(-0.0));
    assert_eq!(plus.forward_changes(), minus.forward_changes());
    assert_ne!(
        serde_json::to_vec(plus.forward_changes()).unwrap(),
        serde_json::to_vec(minus.forward_changes()).unwrap(),
        "native equality alone is insufficient: Cold must first require both complete wire Refs"
    );
}

#[test]
fn original_n_capacity_and_two_arc_owners_remain_in_temp_fee_while_shared_resident_is_shell_only() {
    let (c, a, id, b, n) = setup();
    let old = candidate(
        &c,
        a,
        id,
        &b,
        &n,
        SemanticValue::Text("q".repeat(65 * 1024)),
    );
    let mut next = candidate(
        &c,
        a,
        id,
        &b,
        &n,
        SemanticValue::Text("q".repeat(65 * 1024)),
    );
    Arc::get_mut(&mut Arc::get_mut(&mut next.data).unwrap().forward_changes)
        .unwrap()
        .reserve_exact(17);
    let original = cold_diff_projection_for_test(&next, false).unwrap();
    let old_projection = cold_diff_projection_for_test(&old, false).unwrap();
    let mut first_owned = old.clone();
    let mut first_budget = Budget::cold();
    let first_before = first_budget.remaining_allowance();
    settle_cold_replay(
        &mut first_budget,
        &b.bytes,
        &n.bytes,
        0,
        0,
        &mut first_owned,
        |_| None,
    )
    .unwrap();
    assert_eq!(
        first_before.resident - first_budget.remaining_allowance().resident,
        old_projection.bytes,
        "M first-owned payload plus its new inner Arc owners must be charged"
    );
    let owned_shell = old.domain_replay_shell_allocation().unwrap();
    let shared_shell = old.shared_domain_replay_shell_allocation().unwrap();
    let mut vector_buffers = crate::reference_format::native_allocation::Native(0);
    vector_buffers
        .vector::<ProjectChange>(old.forward_changes.capacity())
        .unwrap();
    vector_buffers
        .vector::<ProjectChange>(old.reverse_changes.capacity())
        .unwrap();
    assert!(
        owned_shell - shared_shell > vector_buffers.0,
        "Arc control/owner allocations are additional to the two original Vec buffer bounds"
    );
    assert!(
        original.bytes > old_projection.bytes,
        "same values with different actual Vec capacities must retain N's own temp bill"
    );
    let (work, stage, _, extra) = costs(&next, &b, &n);
    let mut budget = Budget::cold();
    let before = budget.remaining_allowance();
    settle_cold_replay(
        &mut budget,
        &b.bytes,
        &n.bytes,
        0,
        0,
        &mut next,
        |optional| {
            optional.work(17).unwrap();
            Some(&old)
        },
    )
    .unwrap();
    assert!(next.shares_domain_diff_payloads_with(&old));
    let shell = cold_diff_projection_for_test(&next, true).unwrap();
    let after = budget.remaining_allowance();
    assert_eq!(before.work - after.work, work + 17 + extra);
    assert_eq!(
        before.stage - after.stage,
        stage,
        "stage must use N prealias capacities, not M or shared shell"
    );
    assert_eq!(before.resident - after.resident, shell.bytes);
    assert!(shell.bytes < original.bytes);
    // Both original inner Arc owners were included before alias; shared shell omits
    // owners and Vec buffers already paid by M, but never subtracts spent resident.
    let owners_and_payload = original.bytes - shell.bytes;
    assert!(owners_and_payload >= 2 * (2 * std::mem::size_of::<usize>() as u64 + 32));
}

#[test]
fn optional_work_floor_zero_or_insufficient_extra_does_not_fail_original_settlement() {
    let (c, a, id, b, n) = setup();
    let old = candidate(&c, a, id, &b, &n, SemanticValue::Text("q".repeat(1024)));
    for mode in 0..2 {
        let mut next = candidate(&c, a, id, &b, &n, SemanticValue::Text("q".repeat(1024)));
        let (work, stage, resident, extra) = costs(&next, &b, &n);
        let lookup = std::cell::Cell::new(false);
        let mut budget = Budget::cold()
            .take_allowance(
                0,
                0,
                work + if mode == 0 { 0 } else { 17 + extra - 1 },
                stage,
                resident,
            )
            .unwrap();
        let before = budget.remaining_allowance();
        settle_cold_replay(&mut budget, &b.bytes, &n.bytes, 0, 0, &mut next, |scope| {
            lookup.set(true);
            scope.work(17).unwrap();
            Some(&old)
        })
        .unwrap();
        assert_eq!(lookup.get(), mode != 0);
        assert!(!next.shares_domain_diff_payloads_with(&old));
        let after = budget.remaining_allowance();
        assert_eq!(
            before.work - after.work,
            work + if mode == 0 { 0 } else { 17 }
        );
        assert_eq!(before.stage - after.stage, stage);
        assert_eq!(before.resident - after.resident, resident);
    }
}

#[test]
fn cow_append_and_real_rebase_change_only_the_intended_owner_and_recovery_stays_owned() {
    let (c, a, id, b, n) = setup();
    let old = candidate(&c, a, id, &b, &n, SemanticValue::Text("q".into()));
    let mut next = candidate(&c, a, id, &b, &n, SemanticValue::Text("q".into()));
    assert!(next.share_domain_diff_payloads(&old));
    let old_wire = serde_json::to_vec(&old.backup_record()).unwrap();
    next.append_review_initial_copy(&c, a, b.clone());
    assert!(!next.shares_domain_diff_payloads_with(&old));
    assert_eq!(serde_json::to_vec(&old.backup_record()).unwrap(), old_wire);
    assert_eq!(
        next.forward_changes().len(),
        old.forward_changes().len() + 1
    );
    let state = ProjectResourceState::new(c.clone(), BTreeMap::new()).unwrap();
    let unchanged = old.rebase_publication_metadata(&state, &state);
    assert!(
        unchanged.shares_domain_diff_payloads_with(&old),
        "no dirty/revision change must not clone either large inner Vec"
    );
    let mut dirty_before = b.clone();
    dirty_before.dirty = true;
    let prior = candidate(
        &c,
        a,
        id,
        &dirty_before,
        &n,
        SemanticValue::Text("q".into()),
    );
    let mut proposed = candidate(
        &c,
        a,
        id,
        &dirty_before,
        &n,
        SemanticValue::Text("q".into()),
    );
    assert!(proposed.share_domain_diff_payloads(&prior));
    let prior_wire = serde_json::to_vec(&prior.backup_record()).unwrap();
    let mut author = state.clone();
    author.working_copies.insert(a, n.clone());
    let mut published = author.clone();
    published.working_copies.get_mut(&a).unwrap().dirty = false;
    let rebased = proposed.rebase_publication_metadata(&author, &published);
    assert!(!Arc::ptr_eq(
        &rebased.forward_changes,
        &prior.forward_changes
    ));
    assert!(
        Arc::ptr_eq(&rebased.reverse_changes, &prior.reverse_changes),
        "unchanged reverse flags must preserve shared payload"
    );
    assert!(matches!(
        rebased.forward_changes().last(),
        Some(ProjectChange::WorkingCopyChanged { dirty: false, .. })
    ));
    assert_eq!(
        serde_json::to_vec(&prior.backup_record()).unwrap(),
        prior_wire,
        "COW cannot mutate M's wire payload"
    );
}

#[test]
fn shortest_persistent_removed_nodes_are_funded_by_inline_bytes_for_eq_drop_and_bookkeeping() {
    let (c, a, id, b, n) = setup();
    let mut old = candidate(&c, a, id, &b, &n, SemanticValue::Null);
    let removed = vec![ProjectChange::Semantic {
        asset: a,
        diff: SemanticDiff {
            changes: (0..4096)
                .map(|_| SemanticChange::NodeRemoved { target: target(a) })
                .collect(),
        },
        before_author_revision: Some(0),
        after_author_revision: Some(1),
    }];
    Arc::get_mut(&mut old.data).unwrap().forward_changes = Arc::new(removed.clone());
    Arc::get_mut(&mut old.data).unwrap().reverse_changes = Arc::new(removed);
    let mut next = candidate(&c, a, id, &b, &n, SemanticValue::Null);
    Arc::get_mut(&mut next.data).unwrap().forward_changes =
        Arc::new(old.forward_changes().to_vec());
    Arc::get_mut(&mut next.data).unwrap().reverse_changes =
        Arc::new(old.reverse_changes().to_vec());
    let projection = cold_diff_projection_for_test(&next, false).unwrap();
    assert!(projection.bytes > projection.work);
    let (work, _, _, extra) = costs(&next, &b, &n);
    let mut budget = Budget::cold();
    let before = budget.remaining_allowance();
    settle_cold_replay(&mut budget, &b.bytes, &n.bytes, 0, 0, &mut next, |_| {
        Some(&old)
    })
    .unwrap();
    assert!(next.shares_domain_diff_payloads_with(&old));
    assert_eq!(
        before.work - budget.remaining_allowance().work,
        work + extra
    );
    assert_eq!(
        extra,
        projection.bytes * 4,
        "inline enum/16B persistent IDs must not disappear from optional work"
    );
}
