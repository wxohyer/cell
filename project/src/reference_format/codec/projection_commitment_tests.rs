//! A2 独立以实际 codec 输出与 Budget 消耗验证普通事件承诺。
//! 只覆盖 save=None 的封闭格式，不代表完整项目语义或耐久发布验收。
use super::*;
use crate::reference_format::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use std::{mem::size_of, sync::Arc};

fn project_id() -> db::ProjectId {
    SequenceIdGenerator::new(0x721b2a2).generate()
}

fn reference(project: db::ProjectId, role: Role, seed: u64) -> ObjectRef {
    ObjectRef {
        role,
        version: VERSION,
        project,
        digest: db::BlobId::for_bytes(&seed.to_le_bytes()),
        length: role.cap(),
    }
}

fn axes(budget: &Budget) -> [u64; 5] {
    [
        budget.visits,
        budget.logical_io,
        budget.work,
        budget.staged,
        budget.resident,
    ]
}

fn allowance_axes(allowance: &BudgetAllowance) -> [u64; 5] {
    [
        allowance.visits,
        allowance.logical_io,
        allowance.work,
        allowance.stage,
        allowance.resident,
    ]
}

fn exact_budget(values: [u64; 5]) -> Budget {
    Budget::cold()
        .take_allowance(values[0], values[1], values[2], values[3], values[4])
        .unwrap()
}

fn shape(kind: WalKind) -> RegularWalShape {
    RegularWalShape {
        kind,
        has_entry: true,
        has_previous: true,
    }
}

fn facts(project: db::ProjectId, count: usize) -> ObjectBatch {
    let mut facts = ObjectBatch::default();
    let mut budget = Budget::cold();
    for ordinal in 0..count {
        facts
            .raw(
                project,
                Arc::from((ordinal as u64).to_le_bytes()),
                &mut budget,
            )
            .unwrap();
    }
    facts
}

fn index(project: db::ProjectId, count: usize) -> Index {
    let mut index = Index::default();
    let mut budget = Budget::cold();
    for ordinal in 0..count {
        let suffix = match ordinal % 4 {
            0 => "\0".repeat(252),
            1 => "\"\\\r\n".repeat(63),
            2 => "界".repeat(84),
            _ => "🦀".repeat(63),
        };
        let key = format!("{ordinal:04}{suffix}");
        assert_eq!(key.len(), 256);
        let role = [
            Role::RawBody,
            Role::PublicationPlan,
            Role::TerminalResult,
            Role::PublishedCommit,
        ][ordinal % 4];
        let mut value = reference(project, role, ordinal as u64);
        if ordinal % 8 == 0 {
            // Index 保留此数值形状；仅验证 codec 宽度，不声称是合法领域引用。
            value.version = u32::MAX;
            value.length = u64::MAX;
        }
        index = index.put(key, value, &mut budget).unwrap();
    }
    index
}

fn actual_event(
    project: db::ProjectId,
    facts: &ObjectBatch,
    indexes: [&Index; 4],
    kind: WalKind,
    has_entry: bool,
    has_previous: bool,
    budget: &mut Budget,
) -> (ObjectBatch, ObjectRef, ObjectRef) {
    let mut objects = facts.clone();
    let mut ids = SequenceIdGenerator::new(0x721b2a20);
    let cursor = crate::ProjectEditCursor {
        session: ids.generate(),
        seq: u64::MAX,
    };
    let root = StateRoot {
        expired_result_snapshots_through: u64::MAX,
        author: indexes[0].project(project, &mut objects, budget).unwrap(),
        saved: indexes[1].project(project, &mut objects, budget).unwrap(),
        images: indexes[2].project(project, &mut objects, budget).unwrap(),
        results: indexes[3].project(project, &mut objects, budget).unwrap(),
        history: reference(project, Role::HistoryRoot, 100),
        catalog: reference(project, Role::Catalog, 101),
        settings: reference(project, Role::Settings, 102),
        selected_settings: Some(reference(project, Role::Settings, 104)),
        folders: Some(reference(project, Role::Folders, 105)),
        selected_folders: Some(reference(project, Role::Folders, 106)),
        selected_resource_catalog: reference(project, Role::Catalog, 107),
        archive: reference(project, Role::ResourceArchive, 108),
        selected_archive: reference(project, Role::ResourceArchive, 109),
        cursor,
        saved_through: cursor,
    };
    let state = objects
        .put(project, Role::StateRoot, &root, budget)
        .unwrap();
    let frame = WalFrame {
        save: None,
        source: reference(project, Role::StateRoot, 103),
        entry: has_entry.then(|| reference(project, Role::HistoryEntry, 104)),
        new_objects: objects.refs.values().cloned().collect(),
        epoch: cursor.session,
        sequence: u64::MAX,
        previous: has_previous.then(|| db::BlobId::for_bytes(b"previous")),
        command_id: ids.generate(),
        binding: db::BlobId::for_bytes(b"binding"),
        kind,
        from: cursor,
        to: cursor,
        state: state.clone(),
        terminal: reference(project, Role::TerminalResult, 105),
    };
    let frame = objects
        .put(project, Role::WalFrame, &frame, budget)
        .unwrap();
    (objects, state, frame)
}

fn assert_actual_within_commitment(
    project: db::ProjectId,
    facts: &ObjectBatch,
    indexes: [&Index; 4],
    shape: RegularWalShape,
) -> (RegularEventProjectionCommitment, ObjectBatch, ObjectRef) {
    let kind = shape.kind.clone();
    let has_entry = shape.has_entry;
    let has_previous = shape.has_previous;
    let original_refs = facts.refs.clone();
    let original_buffers = facts.objects.clone();
    let commitment = RegularEventProjectionCommitment::measure(
        project,
        facts,
        indexes,
        shape,
        &mut Budget::cold(),
    )
    .unwrap();
    assert_eq!(facts.refs, original_refs);
    assert_eq!(facts.objects, original_buffers);
    let mut budget = exact_budget(allowance_axes(&commitment.codec));
    let before = axes(&budget);
    let (objects, state, frame) = actual_event(
        project,
        facts,
        indexes,
        kind,
        has_entry,
        has_previous,
        &mut budget,
    );
    let after = axes(&budget);
    let used = std::array::from_fn::<_, 5, _>(|axis| before[axis] - after[axis]);
    for axis in 0..5 {
        assert!(
            used[axis] <= allowance_axes(&commitment.codec)[axis],
            "codec axis {axis}"
        );
    }
    assert!(objects.refs.len() as u64 <= commitment.typed_ref_upper);
    let logical: u64 = objects
        .refs
        .values()
        .map(|reference| reference.length)
        .sum();
    assert!(logical <= commitment.logical_upper);
    assert!(state.length <= commitment.state_shape.encoded_bytes);
    assert!(frame.length <= commitment.frame_shape.encoded_bytes);
    // 按每次真实编码登记计费，四个共享 root 在 persist 前会重复编码。
    let actual_index_bytes: u64 = objects
        .index_nodes
        .iter()
        .skip(facts.index_nodes.len())
        .map(|(_, reference)| reference.length)
        .sum();
    assert!(actual_index_bytes <= commitment.index_encoded_upper);
    for reference in objects.refs.values() {
        if let Some(bytes) = objects.objects.get(&reference.digest) {
            assert_eq!(reference.length, bytes.len() as u64);
            assert_eq!(reference.digest, db::BlobId::for_bytes(bytes));
        }
    }
    (commitment, objects, frame)
}

fn controls(project: db::ProjectId) -> ControlReservation {
    let mut ids = SequenceIdGenerator::new(0x721b2a21);
    let head = Head {
        format: FORMAT.into(),
        version: HEAD_COLLECTION_VERSION,
        reader_protocol: Some(ReaderProtocol::PackedV1),
        project,
        phase: Phase::Ready,
        storage_generation: 1,
        pack_index: Some(db::BlobId::for_bytes(b"synthetic control reservation root")),
        root_view: HeadView {
            published_commit: reference(project, Role::PublishedCommit, 200),
            checkpoint: reference(project, Role::Checkpoint, 201),
            wal_epoch: ids.generate(),
            covered_sequence: 0,
            covered_frame_id: None,
            last_sequence: 0,
            wal_tip: None,
        },
        pending_plan: None,
    };
    let bytes = encode(&head, CONTROL_BYTES, &mut Budget::cold()).unwrap();
    ControlReservation::for_metadata(
        &head,
        &bytes,
        &reference(project, Role::StateRoot, 202),
        &mut Budget::cold(),
    )
    .unwrap()
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn real_regular_events_fit_declared_codec_and_object_bounds() {
    let project = project_id();
    let facts = facts(project, 3);
    let empty = Index::default();
    let leaf = index(project, 16);
    let split = index(project, 33);
    for kind in [
        WalKind::Execute,
        WalKind::Undo,
        WalKind::Redo,
        WalKind::ResultOnly,
    ] {
        assert_actual_within_commitment(
            project,
            &facts,
            [&empty, &leaf, &split, &empty],
            shape(kind),
        );
    }
    assert_actual_within_commitment(
        project,
        &facts,
        [&empty; 4],
        RegularWalShape {
            kind: WalKind::ResultOnly,
            has_entry: false,
            has_previous: false,
        },
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn duplicate_fact_buffers_and_four_shared_roots_do_not_hide_codec_work() {
    let project = project_id();
    let mut facts = ObjectBatch::default();
    let bytes: Arc<[u8]> = vec![7; 1 << 20].into();
    let original = facts
        .raw(project, bytes.clone(), &mut Budget::cold())
        .unwrap();
    let duplicate = facts.raw(project, bytes, &mut Budget::cold()).unwrap();
    assert_eq!(duplicate, original);
    assert_eq!(facts.objects.len(), 1);
    assert_eq!(facts.refs.len(), 1);
    // 独立 typed-ref 计费形状：同 owning bytes 的第二角色也须计逻辑字节。
    // 这里不声称原始字节具有 TerminalResult 的领域含义。
    let mut second_role = original.clone();
    second_role.role = Role::TerminalResult;
    facts
        .refs
        .insert((second_role.role, second_role.digest), second_role);
    let shared = index(project, 33);
    let (commitment, objects, _) =
        assert_actual_within_commitment(project, &facts, [&shared; 4], shape(WalKind::Execute));
    assert!(commitment.logical_upper >= 2 * original.length);
    let distinct_index_refs = objects
        .refs
        .keys()
        .filter(|(role, _)| *role == Role::IndexNode)
        .count();
    assert_eq!(objects.index_nodes.len(), 4 * distinct_index_refs);
    assert!(objects.index_nodes.len() > distinct_index_refs);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn full_512_ref_frame_encodes_and_the_next_fact_is_rejected_before_output() {
    let project = project_id();
    let empty = Index::default();
    let facts = facts(project, 511);
    let (commitment, objects, frame) =
        assert_actual_within_commitment(project, &facts, [&empty; 4], shape(WalKind::Execute));
    assert_eq!(objects.refs.len(), 513);
    assert_eq!(commitment.typed_ref_upper, 513);
    commitment
        .allocate_from(&mut Budget::cold(), &controls(project))
        .unwrap();
    let decoded: WalFrame = decode_envelope(
        &objects.objects[&frame.digest],
        project,
        Role::WalFrame,
        &mut Budget::cold(),
    )
    .unwrap();
    assert_eq!(decoded.new_objects.len(), 512);
    assert!(decoded.save.is_none());
    let mut too_many = facts.clone();
    too_many
        .raw(
            project,
            Arc::from(511u64.to_le_bytes()),
            &mut Budget::cold(),
        )
        .unwrap();
    let before = too_many.refs.clone();
    assert!(
        RegularEventProjectionCommitment::measure(
            project,
            &too_many,
            [&empty; 4],
            shape(WalKind::Execute),
            &mut Budget::cold()
        )
        .is_err()
    );
    assert_eq!(too_many.refs, before);
    assert!(too_many.refs.keys().all(|(role, _)| *role == Role::RawBody));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn retained_peak_covers_actual_capacities_and_retained_facts_with_future_output() {
    let project = project_id();
    let mut facts = facts(project, 2);
    facts.index_nodes.reserve(128);
    facts.ledger_facts.reserve(128);
    let mut key = String::with_capacity(128 * 1024);
    key.push('k');
    let key_capacity = key.capacity() as u64;
    let index = Index::default()
        .put(
            key,
            reference(project, Role::RawBody, 300),
            &mut Budget::cold(),
        )
        .unwrap();
    let vec_capacity = (facts.index_nodes.capacity()
        * size_of::<(
            std::sync::Weak<crate::reference_format::index::Node>,
            ObjectRef,
        )>()) as u64
        + (facts.ledger_facts.capacity()
            * size_of::<(
                crate::reference_format::history_ledger::Key,
                crate::reference_format::history_ledger::Fact,
            )>()) as u64;
    let (commitment, objects, _) =
        assert_actual_within_commitment(project, &facts, [&index; 4], shape(WalKind::Execute));
    let output_payload: u64 = objects
        .objects
        .values()
        .map(|bytes| bytes.len() as u64)
        .sum();
    let largest_future_buffer = objects
        .objects
        .iter()
        .filter(|(digest, _)| !facts.objects.contains_key(*digest))
        .map(|(_, bytes)| bytes.len() as u64)
        .max()
        .unwrap();
    // 输出包含事实 Arc 与未来编码，原 facts 的大 Vec capacity 仍被保留。
    // put 的 Vec→Arc 转换还会同时持有一个真实最大编码 Vec；共享事实 Arc 不重复算此下界。
    assert!(
        commitment.retained_peak_upper
            >= output_payload + largest_future_buffer + vec_capacity + 4 * key_capacity
    );
    assert!(commitment.projection.resident >= commitment.retained_peak_upper);
    assert!(commitment.projection.stage >= commitment.codec.stage);
    // Vec→Arc 与临时 IndexNode clone 的精确模型由生产声明界定；本断言不冒充 allocator/RSS。
    assert!(commitment.retained_peak_upper >= (objects.refs.len() * size_of::<ObjectRef>()) as u64);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn projection_and_publication_allocation_is_atomic_on_every_budget_axis() {
    let project = project_id();
    let facts = facts(project, 2);
    let index = index(project, 17);
    let commitment = RegularEventProjectionCommitment::measure(
        project,
        &facts,
        [&index; 4],
        shape(WalKind::Execute),
        &mut Budget::cold(),
    )
    .unwrap();
    let control = controls(project);
    let mut roomy = Budget::cold();
    let locked = commitment.allocate_from(&mut roomy, &control).unwrap();
    let projection = axes(&locked.projection);
    let publication = axes(&locked.publication);
    let total = std::array::from_fn::<_, 5, _>(|axis| projection[axis] + publication[axis]);
    for axis in 0..5 {
        assert!(total[axis] > 0);
        let mut insufficient = total;
        insufficient[axis] -= 1;
        let mut owner = exact_budget(insufficient);
        let before = axes(&owner);
        assert!(
            commitment.allocate_from(&mut owner, &control).is_err(),
            "axis {axis}"
        );
        assert_eq!(
            axes(&owner),
            before,
            "failed allocation changed axis {axis}"
        );
        if projection[axis] > 0 {
            let mut publication_only = exact_budget(insufficient);
            assert!(
                control
                    .allocate(
                        &mut publication_only,
                        commitment.logical_upper,
                        commitment.typed_ref_upper
                    )
                    .is_ok(),
                "publication alone must fit axis {axis}"
            );
        }
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn successful_children_spend_the_original_job_without_refund_or_budget_reset() {
    let project = project_id();
    let empty = Index::default();
    let facts = facts(project, 1);
    let commitment = RegularEventProjectionCommitment::measure(
        project,
        &facts,
        [&empty; 4],
        shape(WalKind::Execute),
        &mut Budget::cold(),
    )
    .unwrap();
    let control = controls(project);
    let mut roomy = Budget::cold();
    let before = axes(&roomy);
    let locked = commitment.allocate_from(&mut roomy, &control).unwrap();
    let projection = axes(&locked.projection);
    let publication = axes(&locked.publication);
    let total = std::array::from_fn::<_, 5, _>(|axis| projection[axis] + publication[axis]);
    for axis in 0..5 {
        assert_eq!(before[axis] - axes(&roomy)[axis], total[axis]);
    }
    let mut exact_owner = exact_budget(total);
    let mut locked = commitment
        .allocate_from(&mut exact_owner, &control)
        .unwrap();
    assert_eq!(axes(&exact_owner), [0; 5]);
    actual_event(
        project,
        &facts,
        [&empty; 4],
        WalKind::Execute,
        true,
        true,
        &mut locked.projection,
    );
    locked.publication.visit().unwrap();
    locked.publication.io(1).unwrap();
    locked.publication.work(1).unwrap();
    locked.publication.stage(1).unwrap();
    locked.publication.resident(1).unwrap();
    let remaining_projection = axes(&locked.projection);
    let remaining_publication = axes(&locked.publication);
    assert!(remaining_projection[2] < projection[2]);
    for axis in 0..5 {
        assert_eq!(remaining_publication[axis] + 1, publication[axis]);
    }
    assert_eq!(axes(&exact_owner), [0; 5]);
    drop(locked);
    assert!(
        commitment
            .allocate_from(&mut exact_owner, &control)
            .is_err()
    );
    assert_eq!(axes(&exact_owner), [0; 5]);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn unsupported_save_hard_caps_and_overflow_fail_without_mutating_facts_or_job() {
    let project = project_id();
    let empty = Index::default();
    let facts = facts(project, 1);
    assert!(
        RegularEventProjectionCommitment::measure(
            project,
            &facts,
            [&empty; 4],
            shape(WalKind::Save),
            &mut Budget::cold()
        )
        .is_err()
    );
    let mut logical_over_cap = ObjectBatch::default();
    for ordinal in 0..65 {
        let reference = reference(project, Role::TerminalResult, ordinal);
        logical_over_cap
            .refs
            .insert((reference.role, reference.digest), reference);
    }
    let before = logical_over_cap.refs.clone();
    assert!(
        RegularEventProjectionCommitment::measure(
            project,
            &logical_over_cap,
            [&empty; 4],
            shape(WalKind::Execute),
            &mut Budget::cold()
        )
        .is_err()
    );
    assert_eq!(logical_over_cap.refs, before);
    assert!(logical_over_cap.objects.is_empty());
    // 字符串长度仍为 1，但四个强 root 的既有容量已超过原 64 MiB 驻留上限。
    let mut large_key = String::with_capacity(17 << 20);
    large_key.push('k');
    let large_root = Index::default()
        .put(
            large_key,
            reference(project, Role::RawBody, 500),
            &mut Budget::cold(),
        )
        .unwrap();
    assert!(
        RegularEventProjectionCommitment::measure(
            project,
            &facts,
            [&large_root; 4],
            shape(WalKind::Execute),
            &mut Budget::cold()
        )
        .is_err()
    );
    let commitment = RegularEventProjectionCommitment::measure(
        project,
        &facts,
        [&empty; 4],
        shape(WalKind::Execute),
        &mut Budget::cold(),
    )
    .unwrap();
    let mut control = controls(project);
    control.head = u64::MAX;
    let mut owner = Budget::cold();
    let before = axes(&owner);
    assert!(commitment.allocate_from(&mut owner, &control).is_err());
    assert_eq!(axes(&owner), before);
    let max = BudgetAllowance {
        visits: u64::MAX,
        logical_io: u64::MAX,
        work: u64::MAX,
        stage: u64::MAX,
        resident: u64::MAX,
    };
    for axis in 0..5 {
        let mut one = [0; 5];
        one[axis] = 1;
        let delta = BudgetAllowance {
            visits: one[0],
            logical_io: one[1],
            work: one[2],
            stage: one[3],
            resident: one[4],
        };
        assert!(max.checked_add(delta).is_err(), "overflow axis {axis}");
    }
}
