//! Same public byte-prefix cases on Native and real Chrome. No project/writer/I/O.
use cell_id::{IdGeneratorExt, SequenceIdGenerator, TypedCellId};
use cell_project::history_objects::{self as old, AuthorCursor, ObjectRole};
use cell_project::history_payloads::{
    EntryWithOriginRefV1, HistorySequenceNodeRefV1, HistorySequenceRootRefV1, PayloadObjectRefV1,
    PayloadRoleV1,
};
use cell_project::history_sequence_wal::*;
use db::{BlobId, ProjectId};
use serde_json::{Value, json};
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
fn id<T: TypedCellId>(n: u128) -> T {
    SequenceIdGenerator::new(n).generate()
}
fn project() -> ProjectId {
    id(15_000_000)
}
fn pref(role: PayloadRoleV1, n: u64) -> PayloadObjectRefV1 {
    PayloadObjectRefV1 {
        role,
        schema_version: 1,
        project: project(),
        blob: BlobId::for_bytes(&n.to_le_bytes()),
        logical_length: 8,
    }
}
fn root(n: u64) -> HistorySequenceRootRefV1 {
    HistorySequenceRootRefV1::new(pref(PayloadRoleV1::HistorySequenceRoot, n)).unwrap()
}
fn entry(n: u64) -> EntryWithOriginRefV1 {
    EntryWithOriginRefV1::new(pref(PayloadRoleV1::EntryWithOrigin, n)).unwrap()
}
fn node(n: u64) -> HistorySequenceNodeRefV1 {
    HistorySequenceNodeRefV1::new(pref(PayloadRoleV1::HistorySequenceNode, n)).unwrap()
}
fn anchor() -> WalPrefixAnchorV1 {
    WalPrefixAnchorV1 {
        project: project(),
        profile: SequenceWalProfileV1::SequenceRefsV1,
        epoch: id(15_000_001),
        baseline: old::PublishedBaseline {
            project: project(),
            head_schema_version: 1,
            head_blob: BlobId::for_bytes(b"head"),
            head_logical_length: 4,
            generation: 1,
        },
        last_sequence: 0,
        last_frame_id: None,
        cursor: AuthorCursor {
            session: id(15_000_002),
            seq: 0,
        },
        history: root(0),
    }
}
fn request(n: u64) -> old::RequestBinding {
    old::RequestBinding {
        project: project(),
        principal: id(15_000_003),
        scope: id(15_000_004),
        command_id: id(16_000_000 + n as u128),
        operation_schema: old::DomainSchema {
            codec: "fixture.scalar.v1".into(),
            schema_version: 1,
        },
        original_baseline_and_parameters: BlobId::for_bytes(&n.to_le_bytes()),
    }
}
fn next(a: &WalPrefixAnchorV1, kind: u8) -> SequenceWalPayloadV1 {
    let sequence = a.last_sequence + 1;
    let fence = kind == 3;
    SequenceWalPayloadV1 {
        role: SequenceWalRoleV1::SequenceWalFrame,
        schema_version: 1,
        project: a.project,
        profile: a.profile,
        epoch: a.epoch,
        sequence,
        previous: a.last_frame_id,
        baseline: a.baseline.clone(),
        request: if fence { None } else { Some(request(sequence)) },
        before: a.cursor,
        after: if fence {
            a.cursor
        } else {
            AuthorCursor {
                session: a.cursor.session,
                seq: a.cursor.seq + 1,
            }
        },
        history_before: a.history.clone(),
        history_after: if fence {
            a.history.clone()
        } else {
            root(sequence)
        },
        action: match kind {
            0 => SequenceWalActionV1::Execute {
                entry: entry(sequence),
            },
            1 => SequenceWalActionV1::Undo {
                entry: entry(sequence),
                expected_selected_head: node(sequence),
            },
            2 => SequenceWalActionV1::Redo {
                entry: entry(sequence),
                expected_selected_head: node(sequence),
            },
            _ => SequenceWalActionV1::Checkpoint {
                covered_sequence: a.last_sequence,
            },
        },
        new_objects: vec![],
        declared_new_logical_bytes: 0,
    }
}
// Independent slow IEEE polynomial oracle, not the production crc32fast calls.
fn crc(bytes: impl IntoIterator<Item = u8>) -> u32 {
    let mut c = !0u32;
    for b in bytes {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 == 1 {
                (c >> 1) ^ 0xedb88320
            } else {
                c >> 1
            };
        }
    }
    !c
}
fn wrap(raw: &[u8]) -> Vec<u8> {
    let mut v = b"CELLWAL2".to_vec();
    v.extend_from_slice(&(raw.len() as u64).to_le_bytes());
    let checksum = crc(v.iter().copied().chain(raw.iter().copied()));
    v.extend_from_slice(&checksum.to_le_bytes());
    v.extend_from_slice(raw);
    v
}
fn raw(p: &SequenceWalPayloadV1) -> Vec<u8> {
    serde_json::to_vec(p).unwrap()
}
fn wire(p: &SequenceWalPayloadV1) -> Vec<u8> {
    wrap(&raw(p))
}
fn advance(
    a: &WalPrefixAnchorV1,
    p: &SequenceWalPayloadV1,
    original_raw: &[u8],
) -> WalPrefixAnchorV1 {
    WalPrefixAnchorV1 {
        project: a.project,
        profile: a.profile,
        epoch: a.epoch,
        baseline: a.baseline.clone(),
        last_sequence: p.sequence,
        last_frame_id: Some(SequenceWalFrameIdV1(BlobId::for_bytes(original_raw))),
        cursor: p.after,
        history: p.history_after.clone(),
    }
}
fn scan<'a>(bytes: &'a [u8], a: &WalPrefixAnchorV1) -> WalPrefixScanOutcomeV1<'a> {
    scan_sequence_wal_prefix(bytes, a, WalPrefixLimitsV1::default()).unwrap()
}
fn reordered(p: &SequenceWalPayloadV1) -> Vec<u8> {
    let v = serde_json::to_value(p).unwrap();
    let keys = [
        "new_objects",
        "profile",
        "role",
        "schema_version",
        "project",
        "epoch",
        "sequence",
        "previous",
        "baseline",
        "request",
        "before",
        "after",
        "history_before",
        "history_after",
        "action",
        "declared_new_logical_bytes",
    ];
    let fields: Vec<_> = keys
        .iter()
        .map(|k| format!("\"{k}\":{}", serde_json::to_string(&v[*k]).unwrap()))
        .collect();
    format!("{{{}}}", fields.join(",")).into_bytes()
}
fn old_ref(role: ObjectRole) -> old::ObjectRef {
    old::ObjectRef {
        role,
        schema_version: role.schema_version(),
        project: project(),
        blob: BlobId::for_bytes(b"legacy"),
        logical_length: 6,
    }
}
fn old_frame() -> old::WalFrameV2 {
    let a = anchor();
    old::WalFrameV2 {
        header: old::ObjectHeader::new(project(), ObjectRole::WalFrame),
        epoch: a.epoch,
        sequence: 1,
        baseline: a.baseline,
        request: request(1),
        before: a.cursor,
        after: AuthorCursor {
            session: a.cursor.session,
            seq: 1,
        },
        history_before: old::HistoryRootRef::new(old_ref(ObjectRole::HistoryRoot)).unwrap(),
        history_after: old::HistoryRootRef::new(old_ref(ObjectRole::HistoryRoot)).unwrap(),
        action: old::WalAction::Execute {
            entry: old::EntryRef::new(old_ref(ObjectRole::Entry)).unwrap(),
        },
        new_objects: vec![],
        declared_new_logical_bytes: 0,
    }
}
fn assert_reject(raw: &[u8]) {
    let bytes = wrap(raw);
    assert!(
        decode_sequence_wal_frame(&bytes, project(), SequenceWalFrameLimitsV1::default()).is_err()
    );
    let out = scan(&bytes, &anchor());
    assert!(out.facts.frames().is_empty());
    assert_eq!(out.remainder, bytes);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn t01_header_wire() {
    assert_eq!(crc(b"123456789".iter().copied()), 0xcbf43926);
    let a = anchor();
    let p = next(&a, 0);
    let logical = raw(&p);
    let bytes = wrap(&logical);
    assert_eq!(&bytes[..8], b"CELLWAL2");
    assert_eq!(
        u64::from_le_bytes(bytes[8..16].try_into().unwrap()),
        logical.len() as u64
    );
    assert_eq!(
        u32::from_le_bytes(bytes[16..20].try_into().unwrap()),
        crc(bytes[..16].iter().copied().chain(logical.iter().copied()))
    );
    let decoded =
        decode_sequence_wal_frame(&bytes, project(), SequenceWalFrameLimitsV1::default()).unwrap();
    assert_eq!(decoded.payload, p);
    assert_eq!(decoded.physical_length, 20 + logical.len() as u64);
    assert_eq!(
        decoded.payload_id,
        SequenceWalFrameIdV1(BlobId::for_bytes(&logical))
    );
    assert!(
        std::str::from_utf8(&logical)
            .unwrap()
            .starts_with("{\"role\":\"sequence_wal_frame\",\"schema_version\":1,")
    );
    assert!(
        std::str::from_utf8(&logical)
            .unwrap()
            .contains("\"previous\":null")
    );
    let fence = raw(&next(&a, 3));
    assert!(
        std::str::from_utf8(&fence)
            .unwrap()
            .contains("\"request\":null")
    );
    let empty = scan(&[], &a);
    assert_eq!(empty.stop, WalPrefixStopV1::CleanEof);
    assert_eq!(empty.facts.last_sequence(), 0);
    assert_eq!(empty.usage.charged_work().unwrap(), 0);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn t02_cross_decode() {
    let new = wire(&next(&anchor(), 0));
    assert!(old::decode_wal_frame(&new, project(), old::CodecLimits::default()).is_err());
    let old = old::encode_wal_frame(&old_frame(), old::CodecLimits::default()).unwrap();
    assert!(old::decode_wal_frame(&old, project(), old::CodecLimits::default()).is_ok());
    assert!(
        decode_sequence_wal_frame(&old, project(), SequenceWalFrameLimitsV1::default()).is_err()
    );
    let value = serde_json::to_value(next(&anchor(), 0)).unwrap();
    for (key, value2) in [
        ("role", json!("wal_frame")),
        ("schema_version", json!(2)),
        ("profile", json!("linked_refs_v1")),
    ] {
        let mut v = value.clone();
        v[key] = value2;
        let b = wrap(&serde_json::to_vec(&v).unwrap());
        assert_eq!(
            scan(&b, &anchor()).stop,
            WalPrefixStopV1::PayloadProfileOrSchema { offset: 0 }
        );
    }
    let mut v = value;
    v["history_before"]["role"] = json!("sequence_wal_frame");
    assert_reject(&serde_json::to_vec(&v).unwrap());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn t03_every_cut() {
    let a = anchor();
    let mut current = a.clone();
    let mut all = vec![];
    let mut boundaries = vec![0usize];
    let mut cursors = vec![a.cursor];
    let mut ids = vec![None];
    for kind in [0, 3, 1] {
        let p = next(&current, kind);
        let r = raw(&p);
        all.extend_from_slice(&wrap(&r));
        current = advance(&current, &p, &r);
        boundaries.push(all.len());
        cursors.push(current.cursor);
        ids.push(current.last_frame_id);
    }
    for cut in 0..=all.len() {
        let count = boundaries.iter().filter(|n| **n <= cut).count() - 1;
        let out = scan(&all[..cut], &a);
        let start = boundaries[count];
        assert_eq!(out.facts.frames().len(), count);
        assert_eq!(out.facts.consumed_bytes(), start as u64);
        assert_eq!(out.facts.cursor(), cursors[count]);
        assert_eq!(out.facts.last_frame_id(), ids[count]);
        assert_eq!(out.remainder, &all[start..cut]);
        if cut == start {
            assert_eq!(out.stop, WalPrefixStopV1::CleanEof);
        } else if cut - start < 20 {
            assert!(matches!(out.stop, WalPrefixStopV1::TornHeader { .. }));
        } else {
            assert!(matches!(out.stop, WalPrefixStopV1::TornPayload { .. }));
        }
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn t04_crc_magic_length() {
    let a = anchor();
    let p = next(&a, 0);
    let good = wire(&p);
    for i in 0..good.len() {
        let mut bad = good.clone();
        bad[i] ^= 1;
        let out = scan(&bad, &a);
        assert!(out.facts.frames().is_empty());
        assert_eq!(out.remainder, bad);
        if i < 8 {
            assert!(matches!(out.stop, WalPrefixStopV1::InvalidMagic { .. }));
        } else if i >= 16 {
            assert!(matches!(out.stop, WalPrefixStopV1::ChecksumMismatch { .. }));
        }
    }
    let mut bad = good.clone();
    bad[16] ^= 1;
    assert_eq!(
        scan(&bad, &a).stop,
        WalPrefixStopV1::ChecksumMismatch {
            offset: 0,
            declared_extent: bad.len() as u64,
            at_final_extent: true
        }
    );
    let mut middle = bad.clone();
    middle.extend_from_slice(&good);
    assert!(matches!(
        scan(&middle, &a).stop,
        WalPrefixStopV1::ChecksumMismatch {
            at_final_extent: false,
            ..
        }
    ));
    let zero = wrap(&[]);
    assert!(scan(&zero, &a).facts.frames().is_empty());
    assert!(!matches!(
        scan(&zero, &a).stop,
        WalPrefixStopV1::TornHeader { .. } | WalPrefixStopV1::TornPayload { .. }
    ));
    let mut enormous = good[..20].to_vec();
    enormous[8..16].copy_from_slice(&u64::MAX.to_le_bytes());
    assert!(matches!(
        scan(&enormous, &a).stop,
        WalPrefixStopV1::ArithmeticOverflow { .. }
    ));
    for short in [&b"C"[..], &b"CELLWAL"[..]] {
        assert!(matches!(
            scan(short, &a).stop,
            WalPrefixStopV1::TornHeader { .. }
        ));
    }
    assert!(matches!(
        scan(b"CEZ", &a).stop,
        WalPrefixStopV1::InvalidMagic { .. }
    ));
    let mut trailing = good.clone();
    trailing.push(b'X');
    assert!(
        decode_sequence_wal_frame(&trailing, project(), SequenceWalFrameLimitsV1::default())
            .is_err()
    );
    assert!(
        matches!(scan(&trailing,&a).stop,WalPrefixStopV1::InvalidMagic{offset}if offset==good.len() as u64)
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn t05_checked_coordinates() {
    let a = anchor();
    let p1 = next(&a, 0);
    let first = wire(&p1);
    let b = advance(&a, &p1, &raw(&p1));
    let p2 = next(&b, 0);
    for kind in [
        CoordinateKindV1::Epoch,
        CoordinateKindV1::Baseline,
        CoordinateKindV1::Sequence,
        CoordinateKindV1::Previous,
        CoordinateKindV1::Cursor,
        CoordinateKindV1::History,
    ] {
        let mut p = p2.clone();
        match kind {
            CoordinateKindV1::Epoch => p.epoch = id(999),
            CoordinateKindV1::Baseline => p.baseline.generation += 1,
            CoordinateKindV1::Sequence => p.sequence += 1,
            CoordinateKindV1::Previous => {
                p.previous = Some(SequenceWalFrameIdV1(BlobId::for_bytes(b"wrong")))
            }
            CoordinateKindV1::Cursor => {
                p.before.seq += 1;
                p.after.seq += 1;
            }
            CoordinateKindV1::History => p.history_before = root(999),
            _ => unreachable!(),
        };
        let bad = wire(&p);
        let all = [first.clone(), bad.clone()].concat();
        let out = scan(&all, &a);
        assert_eq!(
            out.stop,
            WalPrefixStopV1::CoordinateMismatch {
                offset: first.len() as u64,
                kind
            }
        );
        assert_eq!(out.facts.frames().len(), 1);
        assert_eq!(out.remainder, bad);
    }
    let foreign = id::<ProjectId>(99_000_000);
    let changed = String::from_utf8(raw(&p2))
        .unwrap()
        .replace(&project().to_string(), &foreign.to_string());
    let bytes = wrap(changed.as_bytes());
    assert!(matches!(
        scan(&bytes, &b).stop,
        WalPrefixStopV1::CoordinateMismatch {
            kind: CoordinateKindV1::Project,
            ..
        }
    ));
    let mut max = b.clone();
    max.last_sequence = u64::MAX;
    let mut p = p2.clone();
    p.sequence = u64::MAX;
    assert!(matches!(
        scan(&wire(&p), &max).stop,
        WalPrefixStopV1::ArithmeticOverflow { .. }
    ));
    let mut p = next(&a, 0);
    p.before.seq = u64::MAX;
    p.after.seq = 0;
    assert!(matches!(
        scan(&wire(&p), &a).stop,
        WalPrefixStopV1::ArithmeticOverflow { .. }
    ));
    let mut invalid = a.clone();
    invalid.last_frame_id = Some(SequenceWalFrameIdV1(BlobId::for_bytes(b"bad")));
    assert_eq!(
        scan_sequence_wal_prefix(&[], &invalid, WalPrefixLimitsV1::default()).unwrap_err(),
        WalPrefixSetupErrorV1::InvalidAnchorShape
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn t06_distinct_counters() {
    let mut a = anchor();
    a.last_sequence = 100;
    a.last_frame_id = Some(SequenceWalFrameIdV1(BlobId::for_bytes(b"anchor100")));
    a.cursor.seq = 7;
    let p = next(&a, 0);
    let b = advance(&a, &p, &raw(&p));
    let fence = next(&b, 3);
    let c = advance(&b, &fence, &raw(&fence));
    let undo = next(&c, 1);
    let all = [wire(&p), wire(&fence), wire(&undo)].concat();
    let out = scan(&all, &a);
    assert_eq!(out.stop, WalPrefixStopV1::CleanEof);
    assert_eq!(out.facts.last_sequence(), 103);
    assert_eq!(out.facts.cursor().seq, 9);
    assert_eq!(
        out.facts.frames()[1].payload.before,
        out.facts.frames()[1].payload.after
    );
    assert_eq!(out.usage.accepted_reference_occurrences, 9);
    let mut bad = fence.clone();
    bad.request = Some(request(102));
    assert!(scan(&wire(&bad), &b).facts.frames().is_empty());
    let mut bad = fence.clone();
    bad.after.seq += 1;
    assert!(matches!(
        scan(&wire(&bad), &b).stop,
        WalPrefixStopV1::CoordinateMismatch {
            kind: CoordinateKindV1::Cursor,
            ..
        }
    ));
    let mut v = serde_json::to_value(&fence).unwrap();
    v["action"] = json!({"kind":"save_only"});
    assert_reject(&serde_json::to_vec(&v).unwrap());
    let mut bad = undo;
    bad.baseline.generation += 1;
    assert!(matches!(
        scan(&wire(&bad), &c).stop,
        WalPrefixStopV1::CoordinateMismatch {
            kind: CoordinateKindV1::Baseline,
            ..
        }
    ));
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn t07_previous_digest() {
    let a = anchor();
    let p = next(&a, 0);
    let compact = raw(&p);
    let noncanonical = [b" \n".to_vec(), reordered(&p), b"\t ".to_vec()].concat();
    assert_ne!(
        BlobId::for_bytes(&compact),
        BlobId::for_bytes(&noncanonical)
    );
    let b = advance(&a, &p, &noncanonical);
    let p2 = next(&b, 0);
    let first = wrap(&noncanonical);
    let all = [first.clone(), wire(&p2)].concat();
    let out = scan(&all, &a);
    assert_eq!(out.stop, WalPrefixStopV1::CleanEof);
    assert_eq!(
        out.facts.frames()[0].payload_id,
        SequenceWalFrameIdV1(BlobId::for_bytes(&noncanonical))
    );
    let mut wrong = p2;
    wrong.previous = Some(SequenceWalFrameIdV1(BlobId::for_bytes(&compact)));
    let all = [first.clone(), wire(&wrong)].concat();
    assert_eq!(
        scan(&all, &a).stop,
        WalPrefixStopV1::CoordinateMismatch {
            offset: first.len() as u64,
            kind: CoordinateKindV1::Previous
        }
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn t08_prefix_cid() {
    let a = anchor();
    let p = next(&a, 0);
    let b = advance(&a, &p, &raw(&p));
    let fence = next(&b, 3);
    let c = advance(&b, &fence, &raw(&fence));
    for identical in [false, true] {
        let mut repeat = next(&c, 0);
        if identical {
            repeat.request = p.request.clone();
        } else {
            repeat.request.as_mut().unwrap().command_id = p.request.as_ref().unwrap().command_id;
        }
        let before = [wire(&p), wire(&fence)].concat();
        let all = [before.clone(), wire(&repeat)].concat();
        let out = scan(&all, &a);
        assert!(matches!(out.stop, WalPrefixStopV1::DuplicateCommand { .. }));
        assert_eq!(out.facts.frames().len(), 2);
        assert_eq!(out.facts.prefix_command_ids().len(), 1);
        assert_eq!(out.facts.consumed_bytes(), before.len() as u64);
        // A separate anchored call deliberately has no CIDs from the preceding scan.
        assert_eq!(scan(&wire(&repeat), &c).stop, WalPrefixStopV1::CleanEof);
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn t09_strict_shape() {
    let original = serde_json::to_value(next(&anchor(), 0)).unwrap();
    for field in [
        "role",
        "schema_version",
        "project",
        "profile",
        "epoch",
        "sequence",
        "previous",
        "baseline",
        "request",
        "before",
        "after",
        "history_before",
        "history_after",
        "action",
        "new_objects",
        "declared_new_logical_bytes",
    ] {
        let mut v = original.clone();
        v.as_object_mut().unwrap().remove(field);
        assert_reject(&serde_json::to_vec(&v).unwrap());
    }
    for field in ["before", "after", "baseline", "history_before", "action"] {
        let mut v = original.clone();
        v[field] = json!([]);
        assert_reject(&serde_json::to_vec(&v).unwrap());
    }
    let mut v = original.clone();
    v["unknown"] = json!(true);
    assert_reject(&serde_json::to_vec(&v).unwrap());
    let text = String::from_utf8(raw(&next(&anchor(), 0))).unwrap();
    let duplicate = format!("{},\"sequence\":1}}", &text[..text.len() - 1]);
    assert_reject(duplicate.as_bytes());
    let nested = text.replacen(
        "\"operation_schema\":{",
        "\"operation_schema\":{\"codec\":\"duplicate\",",
        1,
    );
    assert_ne!(nested, text);
    assert_reject(nested.as_bytes());
    let mut v = original.clone();
    v["action"]["kind"] = json!("save_only");
    assert_reject(&serde_json::to_vec(&v).unwrap());
    let mut v = original.clone();
    v["request"]["operation_schema"]["codec"] = json!("x".repeat(1025));
    let bytes = wrap(&serde_json::to_vec(&v).unwrap());
    assert!(matches!(
        scan(&bytes, &anchor()).stop,
        WalPrefixStopV1::Budget {
            kind: BudgetKindV1::StringBytes,
            ..
        }
    ));
    let mut v = original.clone();
    v["unknown"] = json!({"x":{"x":{"x":{"x":0}}}});
    let bytes = wrap(&serde_json::to_vec(&v).unwrap());
    let mut limits = WalPrefixLimitsV1::default();
    limits.frame.payload.depth = 3;
    assert!(matches!(
        scan_sequence_wal_prefix(&bytes, &anchor(), limits)
            .unwrap()
            .stop,
        WalPrefixStopV1::Budget {
            kind: BudgetKindV1::Depth,
            ..
        }
    ));
    let mut limits = WalPrefixLimitsV1::default();
    limits.frame.payload.items = 1;
    assert!(matches!(
        scan_sequence_wal_prefix(&wire(&next(&anchor(), 0)), &anchor(), limits)
            .unwrap()
            .stop,
        WalPrefixStopV1::Budget {
            kind: BudgetKindV1::Items,
            ..
        }
    ));
    let mut v = original.clone();
    v["new_objects"] = json!([[]]);
    assert_reject(&serde_json::to_vec(&v).unwrap());
    let positional = Value::Array(original.as_object().unwrap().values().cloned().collect());
    assert_reject(&serde_json::to_vec(&positional).unwrap());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn t10_budget_preallocation() {
    let a = anchor();
    let fence = next(&a, 3);
    let valid = wire(&fence);
    let length = (valid.len() - 20) as u64;
    let pass = 16 + 5 * length + length.min(100000);
    let mut bad_crc = valid.clone();
    bad_crc[16] ^= 1;
    let mut limits = WalPrefixLimitsV1::default();
    limits.max_work = 20 + pass - 1;
    let out = scan_sequence_wal_prefix(&bad_crc, &a, limits).unwrap();
    assert_eq!(
        out.stop,
        WalPrefixStopV1::Budget {
            offset: 0,
            kind: BudgetKindV1::Work
        }
    );
    assert_eq!(out.usage.attempted_header_bytes, 20);
    assert_eq!(out.usage.reserved_pass_work, 0);
    assert_eq!(out.usage.attempted_reference_occurrences, 0); // Work gate precedes even CRC.
    limits.max_work = 20 + pass + 2;
    let out = scan_sequence_wal_prefix(&valid, &a, limits).unwrap();
    assert_eq!(out.stop, WalPrefixStopV1::CleanEof);
    assert_eq!(out.usage.charged_work().unwrap(), 20 + pass + 2);
    assert_eq!(out.usage.reserved_pass_work, pass);
    limits.max_work -= 1;
    let out = scan_sequence_wal_prefix(&valid, &a, limits).unwrap();
    assert!(matches!(
        out.stop,
        WalPrefixStopV1::Budget {
            kind: BudgetKindV1::Work,
            ..
        }
    ));
    assert_eq!(out.usage.attempted_reference_occurrences, 1);
    assert_eq!(out.usage.accepted_frames, 0);
    // Exact action-specific bounds, with new_objects deliberately preceding action.
    for (kind, count) in [(3, 2), (0, 3), (1, 4), (2, 4)] {
        let p = next(&a, kind);
        let bytes = wrap(&reordered(&p));
        let mut l = WalPrefixLimitsV1::default();
        l.frame.payload.references = count;
        l.max_reference_occurrences = count as u64;
        let out = scan_sequence_wal_prefix(&bytes, &a, l).unwrap();
        assert_eq!(out.stop, WalPrefixStopV1::CleanEof);
        assert_eq!(out.usage.accepted_reference_occurrences, count as u64);
    }
    let mut p = next(&a, 0);
    p.new_objects = vec![
        SequenceWalStrongRefV1::SequencePayload {
            reference: pref(PayloadRoleV1::AuthorizationRequirements, 101),
        },
        SequenceWalStrongRefV1::SequencePayload {
            reference: pref(PayloadRoleV1::AuthorizationRequirements, 102),
        },
    ];
    let mut v: Value = serde_json::from_slice(&reordered(&p)).unwrap();
    v["action"]["entry"]["role"] = json!("unknown_payload_role");
    // Build this order explicitly: aggregate-ref rejection must precede typed
    // deserialization, which would instead reject the deliberately unknown role.
    let names = [
        "new_objects",
        "history_before",
        "history_after",
        "action",
        "role",
        "schema_version",
        "project",
        "profile",
        "epoch",
        "sequence",
        "previous",
        "baseline",
        "request",
        "before",
        "after",
        "declared_new_logical_bytes",
    ];
    let encoded = format!(
        "{{{}}}",
        names
            .iter()
            .map(|k| format!("\"{k}\":{}", v[*k]))
            .collect::<Vec<_>>()
            .join(",")
    );
    let bytes = wrap(encoded.as_bytes());
    let mut l = WalPrefixLimitsV1::default();
    l.max_reference_occurrences = 4;
    let out = scan_sequence_wal_prefix(&bytes, &a, l).unwrap();
    assert_eq!(
        out.stop,
        WalPrefixStopV1::Budget {
            offset: 0,
            kind: BudgetKindV1::TotalReferences
        }
    );
    assert_eq!(out.usage.attempted_reference_occurrences, 4);
    assert!(out.facts.pending_roots().is_empty());
    let b = advance(&a, &fence, &raw(&fence));
    let mut p = next(&b, 0);
    p.new_objects = vec![
        SequenceWalStrongRefV1::SequencePayload {
            reference: pref(PayloadRoleV1::AuthorizationRequirements, 201),
        },
        SequenceWalStrongRefV1::SequencePayload {
            reference: pref(PayloadRoleV1::AuthorizationRequirements, 202),
        },
    ];
    let second = wrap(&reordered(&p));
    let all = [valid.clone(), second.clone()].concat();
    let mut l = WalPrefixLimitsV1::default();
    l.max_reference_occurrences = 3;
    let out = scan_sequence_wal_prefix(&all, &a, l).unwrap();
    assert!(matches!(
        out.stop,
        WalPrefixStopV1::Budget {
            kind: BudgetKindV1::TotalReferences,
            ..
        }
    ));
    assert_eq!(out.usage.accepted_reference_occurrences, 2);
    assert_eq!(out.remainder, second);
    let mut all = valid.clone();
    all.push(b'X');
    let mut l = WalPrefixLimitsV1::default();
    l.max_frames = 1;
    let out = scan_sequence_wal_prefix(&all, &a, l).unwrap();
    assert!(matches!(
        out.stop,
        WalPrefixStopV1::Budget {
            kind: BudgetKindV1::Frames,
            ..
        }
    ));
    assert_eq!(out.usage.attempted_header_bytes, 20);
    let mut oversized = valid[..20].to_vec();
    oversized[8..16].copy_from_slice(&(1_048_577u64).to_le_bytes());
    let out = scan(&oversized, &a);
    assert!(matches!(
        out.stop,
        WalPrefixStopV1::Budget {
            kind: BudgetKindV1::FrameBytes,
            ..
        }
    ));
    assert_eq!(out.usage.reserved_pass_work, 0);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn t11_pending_roots_only() {
    let a = anchor();
    let mut p = next(&a, 0);
    p.history_after = p.history_before.clone();
    let mut reference = old_ref(ObjectRole::Effect);
    reference.logical_length = old::MAX_LOGICAL_OBJECT_BYTES;
    let mut conflict = reference.clone();
    conflict.logical_length -= 1;
    p.new_objects = vec![
        SequenceWalStrongRefV1::LegacyObject {
            reference: reference.clone(),
        },
        SequenceWalStrongRefV1::LegacyObject {
            reference: conflict,
        },
    ];
    p.declared_new_logical_bytes = 0;
    let bytes = wire(&p);
    let out = scan(&bytes, &a);
    assert_eq!(out.stop, WalPrefixStopV1::CleanEof);
    assert_eq!(out.facts.pending_roots().len(), 5);
    assert_eq!(
        out.facts.pending_roots()[0].reference,
        out.facts.pending_roots()[1].reference
    );
    assert_eq!(
        out.facts.pending_roots()[0].source_field,
        PendingRootFieldV1::HistoryBefore
    );
    assert_eq!(
        out.facts.pending_roots()[1].source_field,
        PendingRootFieldV1::HistoryAfter
    );
    assert_eq!(
        out.facts.pending_roots()[2].source_field,
        PendingRootFieldV1::ActionEntry
    );
    assert_eq!(
        out.facts.pending_roots()[4].source_field,
        PendingRootFieldV1::NewObject { index: 1 }
    );
    assert_eq!(out.facts.anchor().baseline, a.baseline);
    assert_eq!(out.usage.accepted_payload_bytes, (bytes.len() - 20) as u64); // not 512MiB or declared closure credit
    p.new_objects = vec![
        SequenceWalStrongRefV1::LegacyObject {
            reference: reference.clone(),
        },
        SequenceWalStrongRefV1::LegacyObject { reference },
    ];
    assert!(matches!(
        scan(&wire(&p), &a).stop,
        WalPrefixStopV1::ReferenceShape { .. }
    ));
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn t12_checkpoint_not_descriptor() {
    let mut a = anchor();
    a.history = root(99999);
    a.cursor.seq = 17;
    let fence = next(&a, 3);
    let b = advance(&a, &fence, &raw(&fence));
    let p = next(&b, 0);
    let bytes = [wire(&fence), wire(&p)].concat();
    let out = scan(&bytes, &a);
    assert_eq!(out.stop, WalPrefixStopV1::CleanEof);
    assert_eq!(out.facts.frames()[0].payload.before, a.cursor);
    assert_eq!(out.facts.frames()[0].payload.after, a.cursor);
    assert_eq!(out.facts.frames()[0].payload.history_after, a.history);
    let d = old::RootDescriptor {
        header: old::ObjectHeader::new(project(), ObjectRole::RootDescriptor),
        published: a.baseline.clone(),
        author_roots: old::AuthorRootSetRef::new(old_ref(ObjectRole::AuthorRootSet)).unwrap(),
        cursor: a.cursor,
        saved_through: a.cursor,
        history: old::HistoryRootRef::new(old_ref(ObjectRole::HistoryRoot)).unwrap(),
        publication_context: old::PublicationContextRef::new(old_ref(
            ObjectRole::PublicationContext,
        ))
        .unwrap(),
        recovery_epoch: a.epoch,
        covered_sequence: 0,
        result_index: old_ref(ObjectRole::ResultIndex),
        provenance: old::ValidationProvenance {
            schema_set: BlobId::for_bytes(b"schemas"),
            validator: "fixture".into(),
            validator_version: 1,
            policy_version: 1,
            dependency_set: BlobId::for_bytes(b"deps"),
            dependencies: vec![],
        },
    };
    let encoded = old::encode(&d, old::CodecLimits::default()).unwrap();
    assert_reject(&encoded.bytes);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn t13_evidence_lifetime() {
    let a = anchor();
    let p1 = next(&a, 0);
    let b = advance(&a, &p1, &raw(&p1));
    let p2 = next(&b, 0);
    let c = advance(&b, &p2, &raw(&p2));
    let p3 = next(&c, 0);
    let valid3 = wire(&p3);
    let mut bad = valid3.clone();
    bad[16] ^= 0x40;
    let prefix = [wire(&p1), wire(&p2)].concat();
    let all = [prefix.clone(), bad.clone(), valid3.clone()].concat();
    let snapshot = all.clone();
    let out = scan(&all, &a);
    assert_eq!(out.facts.frames().len(), 2);
    assert_eq!(out.facts.last_sequence(), 2);
    assert_eq!(out.facts.cursor(), p2.after);
    assert_eq!(out.facts.history(), &p2.history_after);
    assert_eq!(out.facts.prefix_command_ids().len(), 2);
    assert_eq!(out.facts.pending_roots().len(), 6);
    assert_eq!(out.usage.accepted_reference_occurrences, 6);
    assert_eq!(out.usage.accepted_frames, 2);
    assert_eq!(out.facts.consumed_bytes(), prefix.len() as u64);
    assert!(matches!(
        out.stop,
        WalPrefixStopV1::ChecksumMismatch {
            at_final_extent: false,
            ..
        }
    ));
    assert_eq!(out.remainder, &all[prefix.len()..]);
    assert_eq!(out.remainder.as_ptr(), all[prefix.len()..].as_ptr());
    assert_eq!(out.remainder, [bad, valid3].concat());
    assert_eq!(all, snapshot);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn t14_full_limit_smallfixture() {
    let a = anchor();
    let mut current = a.clone();
    let mut all = vec![];
    for _ in 0..4096 {
        let p = next(&current, 3);
        let r = raw(&p);
        all.extend_from_slice(&wrap(&r));
        current = advance(&current, &p, &r);
    }
    let exact = scan(&all, &a);
    assert_eq!(exact.stop, WalPrefixStopV1::CleanEof);
    assert_eq!(exact.facts.frames().len(), 4096);
    assert_eq!(exact.facts.last_sequence(), 4096);
    assert_eq!(exact.facts.cursor(), a.cursor);
    assert_eq!(exact.facts.pending_roots().len(), 8192);
    assert!(exact.facts.prefix_command_ids().is_empty());
    assert_eq!(exact.usage.attempted_header_bytes, 20 * 4096);
    drop(exact);
    let extra = wire(&next(&current, 3));
    all.extend_from_slice(&extra);
    let capped = scan(&all, &a);
    assert!(matches!(
        capped.stop,
        WalPrefixStopV1::Budget {
            kind: BudgetKindV1::Frames,
            ..
        }
    ));
    assert_eq!(capped.facts.frames().len(), 4096);
    assert_eq!(capped.usage.attempted_header_bytes, 20 * 4096);
    assert_eq!(capped.remainder, extra);
    let mut large = raw(&next(&a, 3));
    large.resize(1_048_576, b' ');
    let bytes = wrap(&large);
    assert!(
        decode_sequence_wal_frame(&bytes, project(), SequenceWalFrameLimitsV1::default()).is_ok()
    );
    let mut too_large = large.clone();
    too_large.push(b' ');
    assert_eq!(
        decode_sequence_wal_frame(
            &wrap(&too_large),
            project(),
            SequenceWalFrameLimitsV1::default()
        )
        .unwrap_err(),
        SequenceWalDecodeErrorV1::Budget(BudgetKindV1::FrameBytes)
    );
    let mut limits = WalPrefixLimitsV1::default();
    limits.max_total_payload_bytes = large.len() as u64 - 1;
    let out = scan_sequence_wal_prefix(&bytes, &a, limits).unwrap();
    assert!(matches!(
        out.stop,
        WalPrefixStopV1::Budget {
            kind: BudgetKindV1::TotalPayloadBytes,
            ..
        }
    ));
    assert_eq!(out.usage.reserved_pass_work, 0);
    let mut limits = WalPrefixLimitsV1::default();
    limits.max_physical_bytes = bytes.len() as u64 - 1;
    assert_eq!(
        scan_sequence_wal_prefix(&bytes, &a, limits).unwrap_err(),
        WalPrefixSetupErrorV1::InputPhysicalBudget
    );
    let mut limits = WalPrefixLimitsV1::default();
    limits.max_work = MAX_PREFIX_WORK + 1;
    assert_eq!(
        scan_sequence_wal_prefix(&[], &a, limits).unwrap_err(),
        WalPrefixSetupErrorV1::InvalidLimits
    );
    let forged = WalPrefixUsageV1 {
        attempted_header_bytes: u64::MAX,
        reserved_pass_work: 1,
        ..WalPrefixUsageV1::default()
    };
    assert_eq!(
        forged.charged_work(),
        Err(SequenceWalDecodeErrorV1::Overflow)
    );
}
