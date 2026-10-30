//! 仅元数据候选/可选费用边界。合成StoredEntry不是作者、原因或CAS成功证明；
//! 独立N构造/NativeEq/份额结算由Core专项与实际Cold项目验证。
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
fn project() -> db::ProjectId {
    SequenceIdGenerator::new(0xd1ff).generate()
}
fn r(role: Role, bytes: &[u8]) -> ObjectRef {
    ObjectRef {
        role,
        version: VERSION,
        project: project(),
        digest: BlobId::for_bytes(bytes),
        length: bytes.len() as u64,
    }
}
fn source() -> FrozenResourceSource {
    let empty = IndexRoot {
        tree: None,
        count: 0,
    };
    let cursor = crate::ProjectEditCursor {
        session: SequenceIdGenerator::new(0xd201).generate(),
        seq: 0,
    };
    FrozenResourceSource {
        source: r(Role::StateRoot, b"source"),
        header: StateRoot {
            catalog: r(Role::Catalog, b"catalog"),
            selected_resource_catalog: r(Role::Catalog, b"selected"),
            settings: r(Role::Settings, b"settings"),
            selected_settings: None,
            folders: Some(r(Role::Folders, b"folders")),
            selected_folders: None,
            archive: r(Role::ResourceArchive, b"archive"),
            selected_archive: r(Role::ResourceArchive, b"selected-archive"),
            author: empty.clone(),
            saved: empty.clone(),
            images: empty.clone(),
            results: empty,
            history: r(Role::HistoryRoot, b"history"),
            cursor,
            saved_through: cursor,
            expired_result_snapshots_through: 0,
        },
        author: Vec::new(),
        saved: Vec::new(),
        related_images: Vec::new(),
    }
}
fn full() -> Effect {
    let mut ids = SequenceIdGenerator::new(0xd202);
    Effect::DomainFull {
        owner: ids.generate(),
        before: ids.generate(),
        after: ids.generate(),
        before_revision: 0,
        after_revision: 1,
        saved_image_at_creation: None,
        source: source(),
        codec: CodecIdentity {
            domain: "qa.diff_loan".into(),
            canonical_codec: "qa.diff_loan".into(),
            canonical_version: 1,
            working_schema: "qa.diff_loan".into(),
            delta_version: 1,
        },
        allocation: None,
        forward_diff: r(Role::Diff, b"forward"),
        reverse_diff: r(Role::Diff, b"reverse"),
    }
}
struct Fixture {
    history: db::OperationHistory<crate::ProjectChangeSet>,
    reference: ObjectRef,
    entry: Entry,
    effect: Effect,
    request: ObjectRef,
    forward: ObjectRef,
    reverse: ObjectRef,
}
impl Fixture {
    fn new(redo: bool) -> Self {
        let state = ProjectResourceState::new(
            db::ResourceCatalog::new(project(), "metadata"),
            BTreeMap::new(),
        )
        .unwrap();
        let id = SequenceIdGenerator::new(0xd203).generate();
        let reference = r(Role::HistoryEntry, b"entry");
        let request = r(Role::Request, b"request");
        let forward = r(Role::Diff, b"forward");
        let reverse = r(Role::Diff, b"reverse");
        let effect = full();
        let change = crate::ProjectChangeSet::from_states(
            id,
            "metadata only",
            None,
            &state,
            &state,
            Vec::new(),
            Vec::new(),
            "project.view",
            Default::default(),
        )
        .with_reference_entry(history::StoredEntry {
            reference: reference.clone(),
            request: request.clone(),
            effect: effect.clone(),
        });
        let (undo, redo) = if redo {
            (Vec::new(), vec![change])
        } else {
            (vec![change], Vec::new())
        };
        let history = db::OperationHistory::from_entries::<ProjectResourceState>(
            undo,
            redo,
            db::HistoryLimits::default(),
        )
        .unwrap();
        Self {
            history,
            reference,
            entry: Entry {
                logical_id: id,
                label: "metadata only".into(),
                origin: Origin::Single {
                    request: request.clone(),
                },
                effect: r(Role::Effect, b"effect"),
                forward_requirements: Vec::new(),
                reverse_requirements: Vec::new(),
                charge: 0,
            },
            effect,
            request,
            forward,
            reverse,
        }
    }
    fn find<'a>(&'a self, b: &mut Budget) -> Option<&'a crate::ProjectChangeSet> {
        find(
            &self.history,
            project(),
            &self.reference,
            self.entry.logical_id,
            &self.request,
            &self.forward,
            &self.reverse,
            b,
        )
    }
}
#[test]
fn diff_loan_undo_and_redo_use_borrowed_get_views_and_only_prepaid_work() {
    for redo in [false, true] {
        let f = Fixture::new(redo);
        let work = reference_gate_work() + scan_work(&f.history).unwrap();
        let mut owner = Budget::cold();
        let mut optional = owner.take_allowance(0, 0, work, 0, 0).unwrap();
        let found = f.find(&mut optional).unwrap();
        let (undo, redo) = f.history.entries_for_backup();
        let original = undo.get(0).or_else(|| redo.get(0)).unwrap();
        assert!(std::ptr::eq(found, original));
        let left = optional.remaining_allowance();
        assert_eq!(
            (
                left.work,
                left.stage,
                left.resident,
                left.visits,
                left.logical_io
            ),
            (0, 0, 0, 0, 0)
        );
    }
}
#[test]
fn diff_loan_insufficient_optional_work_skips_the_whole_scan_without_charging_baseline() {
    let f = Fixture::new(false);
    let scan = scan_work(&f.history).unwrap();
    let gate = reference_gate_work();
    assert!(scan > 0 && gate > 0);
    for available in [0, gate - 1, gate, gate + scan - 1] {
        let mut owner = Budget::cold();
        let mut optional = owner.take_allowance(0, 0, available, 0, 0).unwrap();
        assert!(f.find(&mut optional).is_none());
        assert_eq!(
            optional.remaining_allowance().work,
            available - if available >= gate { gate } else { 0 },
            "only an actually performed fixed gate may spend extra work; the scan is never partly charged"
        );
    }
    let mut b = Budget::cold();
    let before = b.remaining_allowance();
    assert!(candidate(None, project(), &f.reference, &f.entry, &f.effect, &mut b).is_none());
    let after = b.remaining_allowance();
    assert_eq!(
        (before.work, before.stage, before.resident),
        (after.work, after.stage, after.resident)
    );
}
#[test]
fn diff_loan_all_complete_entry_request_and_paired_diff_reference_fields_are_required() {
    for target in 0..4 {
        for field in 0..5 {
            let mut f = Fixture::new(false);
            let value = match target {
                0 => &mut f.reference,
                1 => &mut f.request,
                2 => &mut f.forward,
                _ => &mut f.reverse,
            };
            match field {
                0 => value.length += 1,
                1 => value.version += 1,
                2 => value.project = SequenceIdGenerator::new(0xd204).generate(),
                3 => value.role = Role::RawBody,
                _ => value.digest = BlobId::for_bytes(b"changed"),
            }
            assert!(
                f.find(&mut Budget::cold()).is_none(),
                "target {target} full Ref field {field}"
            );
        }
    }
    let mut f = Fixture::new(false);
    f.entry.logical_id = SequenceIdGenerator::new(0xd205).generate();
    assert!(
        f.find(&mut Budget::cold()).is_none(),
        "same EntryRef never replaces logical identity matching"
    );
}
#[test]
fn diff_loan_wrong_native_effect_or_empty_history_never_becomes_a_payload_candidate() {
    let mut f = Fixture::new(false);
    let state = ProjectResourceState::new(
        db::ResourceCatalog::new(project(), "metadata"),
        BTreeMap::new(),
    )
    .unwrap();
    let wrong = crate::ProjectChangeSet::from_states(
        f.entry.logical_id,
        "metadata",
        None,
        &state,
        &state,
        Vec::new(),
        Vec::new(),
        "project.view",
        Default::default(),
    )
    .with_reference_entry(history::StoredEntry {
        reference: f.reference.clone(),
        request: f.request.clone(),
        effect: Effect::Folders {
            before_settings: r(Role::Settings, b"s"),
            before_archive: r(Role::ResourceArchive, b"a"),
            before_catalog: r(Role::Catalog, b"c"),
            before: r(Role::Folders, b"b"),
            after: r(Role::Folders, b"f"),
            forward_diff: f.forward.clone(),
            reverse_diff: f.reverse.clone(),
        },
    });
    f.history = db::OperationHistory::from_entries::<ProjectResourceState>(
        vec![wrong],
        Vec::new(),
        db::HistoryLimits::default(),
    )
    .unwrap();
    assert!(f.find(&mut Budget::cold()).is_none());
    f.history = db::OperationHistory::default();
    assert!(f.find(&mut Budget::cold()).is_none());
}
#[test]
fn diff_loan_count_bound_rejects_an_unproven_oversized_source_before_optional_work() {
    let mut f = Fixture::new(false);
    let change = f.history.entries_for_backup().0.get(0).unwrap().clone();
    f.history = db::OperationHistory::from_entries::<ProjectResourceState>(
        vec![change; 1001],
        Vec::new(),
        db::HistoryLimits::new(2000, 64 << 20).unwrap(),
    )
    .unwrap();
    let mut b = Budget::cold();
    let old = b.remaining_allowance().work;
    assert!(f.find(&mut b).is_none());
    assert_eq!(b.remaining_allowance().work, old - reference_gate_work());
}
