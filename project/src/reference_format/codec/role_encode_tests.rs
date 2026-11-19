//! 独立role/profile回归：同1MiB总cap不能把Diff或Request误认Control。
use super::*;

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn data_role_small_cap_keeps_long_strings_and_control_profile_stays_closed() {
    let text = "x".repeat(65 * 1024);
    for role in [Role::Diff, Role::Delta, Role::Request] {
        let length =
            measure_payload_for_role(&text, role, CONTROL_BYTES, &mut Budget::hot()).unwrap();
        assert_eq!(length, text.len() as u64 + 4);
    }
    assert!(encode(&text, CONTROL_BYTES, &mut Budget::hot()).is_err());
    assert!(
        measure_payload_for_role(&text, Role::Image, CONTROL_BYTES, &mut Budget::hot()).is_err()
    );
    assert!(
        measure_payload_for_role(&text, Role::StateRoot, CONTROL_BYTES, &mut Budget::hot())
            .is_err()
    );
}
#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn explicit_role_does_not_raise_the_total_cap_or_change_batch_on_rejection() {
    let text = "x".repeat(CONTROL_BYTES as usize + 1);
    struct Counted<'a> {
        text: &'a str,
        calls: std::cell::Cell<usize>,
    }
    impl Serialize for Counted<'_> {
        fn serialize<S: serde::Serializer>(
            &self,
            serializer: S,
        ) -> std::result::Result<S::Ok, S::Error> {
            self.calls.set(self.calls.get() + 1);
            serializer.serialize_str(self.text)
        }
    }
    let counted = Counted {
        text: &text,
        calls: std::cell::Cell::new(0),
    };
    assert!(
        measure_payload_for_role(&counted, Role::Diff, CONTROL_BYTES, &mut Budget::hot()).is_err()
    );
    assert_eq!(
        counted.calls.get(),
        2,
        "a bounded counting pass measures the payload without allocating output"
    );
    assert!(
        measure_payload_for_role(&0, Role::Image, CONTROL_BYTES + 1, &mut Budget::hot()).is_err()
    );
    let mut batch = ObjectBatch::default();
    let project = db::ProjectId::from_raw(cell_id::CellId::from_bytes([1; 16]).unwrap());
    // 正式batch Control角色仍拒绝长string且失败不留下半个对象/引用。
    let result = batch.put(
        project,
        Role::Image,
        &"x".repeat(65 * 1024),
        &mut Budget::hot(),
    );
    assert!(result.is_err());
    assert!(batch.objects.is_empty());
    assert!(batch.refs.is_empty());
    assert!(batch.ledger_facts.is_empty());
}

// The production CAS read still verifies original digest and length before
// a typed Delta can reach an adapter.
fn raw_duplicate_project() -> db::ProjectId {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    SequenceIdGenerator::new(0x5233b301).generate()
}

fn raw_duplicate_delta_payload() -> serde_json::Value {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    let owner: db::AssetId = SequenceIdGenerator::new(0x5233b302).generate();
    serde_json::json!({
        "asset": owner,
        "schema_version": 1,
        "wire_patch": {
            "before_edge_count": 0,
            "before_route_count": 0,
            "inserted": null,
            "removed_routes": [],
            "removed_runs": [
                {"edges": [], "left": null, "right": null},
                {"edges": [], "left": null, "right": null}
            ],
            "request": {
                "arguments": {
                    "qa.deep": {
                        "marker": 7,
                        "objects": [{"left": null}, {"left": 1}],
                        "quoted": "{\"left\":null,\"left\":1}"
                    }
                }
            },
            "target": null
        }
    })
}

async fn raw_duplicate_canonical_fixture() -> (Vec<u8>, serde_json::Value) {
    let storage = cell_storage::MemoryStorage::default();
    let payload = raw_duplicate_delta_payload();
    let mut batch = ObjectBatch::default();
    let reference = batch
        .put(
            raw_duplicate_project(),
            Role::Delta,
            &payload,
            &mut Budget::hot(),
        )
        .unwrap();
    batch.persist(&storage, &mut Budget::hot()).await.unwrap();
    let bytes = read_raw(
        &storage,
        &reference,
        raw_duplicate_project(),
        Role::Delta,
        &mut Budget::hot(),
    )
    .await
    .unwrap();
    let decoded: serde_json::Value = read(
        &storage,
        &reference,
        raw_duplicate_project(),
        Role::Delta,
        &mut Budget::hot(),
    )
    .await
    .unwrap();
    assert_eq!(decoded, payload);
    (bytes, payload)
}

fn raw_duplicate_storage(bytes: &[u8]) -> (cell_storage::MemoryStorage, ObjectRef) {
    let storage = cell_storage::MemoryStorage::default();
    let reference = ObjectRef {
        role: Role::Delta,
        version: VERSION,
        project: raw_duplicate_project(),
        digest: db::BlobId::for_bytes(bytes),
        length: bytes.len() as u64,
    };
    let path = crate::publication::resource_object_path(reference.digest).unwrap();
    // Every mutant has its own correct CAS address and length. Reusing the old
    // ref would test hash corruption instead of the raw JSON acceptance gate.
    storage.insert_read_only(path, bytes.to_vec()).unwrap();
    (storage, reference)
}

async fn raw_delta_canonical_distinct_objects_case() {
    let (_, payload) = raw_duplicate_canonical_fixture().await;
    let patch = &payload["wire_patch"];
    assert_eq!(patch["removed_runs"][0]["left"], serde_json::Value::Null);
    assert_eq!(patch["removed_runs"][1]["left"], serde_json::Value::Null);
    assert_eq!(
        patch["request"]["arguments"]["qa.deep"]["objects"][0]["left"],
        serde_json::Value::Null
    );
    assert_eq!(
        patch["request"]["arguments"]["qa.deep"]["objects"][1]["left"],
        serde_json::json!(1)
    );
    assert_eq!(
        patch["request"]["arguments"]["qa.deep"]["quoted"].as_str(),
        Some("{\"left\":null,\"left\":1}")
    );
}

async fn raw_delta_nested_duplicates_case() {
    let (canonical, _) = raw_duplicate_canonical_fixture().await;
    let marker = [0x87, 6, b'm', b'a', b'r', b'k', b'e', b'r', 7];
    let mut map_start = vec![0x8a, 3];
    map_start.extend(marker);
    let at = canonical
        .windows(map_start.len())
        .position(|window| window == map_start)
        .expect("recognizable nested map");
    for other_value in [7, 8] {
        let mut raw = canonical.clone();
        raw[at + 1] = 4;
        let duplicate = marker[..marker.len() - 1]
            .iter()
            .copied()
            .chain([other_value]);
        raw.splice(at + map_start.len()..at + map_start.len(), duplicate);
        let (storage, reference) = raw_duplicate_storage(&raw);
        assert_eq!(
            read_raw(
                &storage,
                &reference,
                raw_duplicate_project(),
                Role::Delta,
                &mut Budget::hot(),
            )
            .await
            .unwrap(),
            raw,
        );
        let result: Result<serde_json::Value> = read(
            &storage,
            &reference,
            raw_duplicate_project(),
            Role::Delta,
            &mut Budget::hot(),
        )
        .await;
        let error = result.unwrap_err();
        assert_eq!(error.code, crate::ProjectErrorCode::OperationFailed);
        assert!(error.message.contains("noncanonical object"), "{error:?}");
    }
}

async fn raw_delta_bad_header_and_payload_case() {
    let (canonical, _) = raw_duplicate_canonical_fixture().await;
    let mut wrong_version = canonical.clone();
    wrong_version[binary::MAGIC.len()] = 0;
    let mut wrong_role = canonical.clone();
    wrong_role[binary::MAGIC.len() + 1] = 0;
    let mut unknown_tag = canonical.clone();
    unknown_tag[binary::HEADER_BYTES] = 0xff;
    let mut trailing = canonical.clone();
    trailing.push(0x84);
    for raw in [
        wrong_version,
        wrong_role,
        unknown_tag,
        trailing,
        canonical[..canonical.len() - 1].to_vec(),
    ] {
        let (storage, reference) = raw_duplicate_storage(&raw);
        let result: Result<serde_json::Value> = read(
            &storage,
            &reference,
            raw_duplicate_project(),
            Role::Delta,
            &mut Budget::hot(),
        )
        .await;
        assert!(result.is_err());
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn canonical_binary_golden_vector_and_numeric_semantics() {
    let project = ProjectId::from_bytes([1; 16]).unwrap();
    let payload = serde_json::json!({"a": -1, "x": -0.0, "z": 64});
    let mut batch = ObjectBatch::default();
    let reference = batch
        .put(project, Role::Delta, &payload, &mut Budget::hot())
        .unwrap();
    let mut expected = b"CELLOB\x01\0\x01\x0c".to_vec();
    expected.extend([1; 16]);
    expected.extend([
        0x8a, 3, 0x87, 1, b'a', 0x40, 0x87, 1, b'x', 0x85, 0, 0, 0, 0x80, 0x87, 1, b'z', 0x80, 0x40,
    ]);
    let bytes = batch.objects.get(&reference.digest).unwrap();
    assert_eq!(&**bytes, expected);
    assert_eq!(
        reference.digest.hex(),
        "06f948e8008ff2445ef0c168d682c59ae73cb9ff113425f92b1389afe9523b16",
    );
    let decoded: serde_json::Value =
        decode_envelope(bytes, project, Role::Delta, &mut Budget::hot()).unwrap();
    assert_eq!(decoded, payload);
    assert_eq!(
        decoded["x"].as_f64().unwrap().to_bits(),
        (-0.0f64).to_bits()
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn binary_keeps_ids_and_integer_map_keys_through_serde_tags() {
    #[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    #[serde(tag = "kind")]
    enum Sample {
        Item {
            owner: db::AssetId,
            target: db::BlobId,
            table: BTreeMap<u64, db::AssetId>,
        },
    }
    let project = ProjectId::from_bytes([1; 16]).unwrap();
    let owner = db::AssetId::from_bytes([2; 16]).unwrap();
    let target = BlobId::for_bytes(b"test target");
    let payload = Sample::Item {
        owner,
        target,
        table: BTreeMap::from([(2, owner), (10, owner), (u64::MAX, owner)]),
    };
    let bytes = encode_object(
        &Envelope {
            role: Role::Request,
            version: VERSION,
            project,
            payload: &payload,
        },
        &mut Budget::hot(),
    )
    .unwrap();
    assert!(
        !bytes
            .windows(32)
            .any(|window| window == &target.hex().as_bytes()[..32])
    );
    let decoded: Sample =
        decode_envelope(&bytes, project, Role::Request, &mut Budget::hot()).unwrap();
    assert_eq!(decoded, payload);
}

macro_rules! raw_delta_async_case {
    ($name:ident, $body:ident) => {
        #[cfg(not(target_arch = "wasm32"))]
        #[test]
        fn $name() {
            pollster::block_on($body());
        }
        #[cfg(target_arch = "wasm32")]
        #[wasm_bindgen_test::wasm_bindgen_test]
        async fn $name() {
            $body().await;
        }
    };
}
raw_delta_async_case!(
    raw_delta_canonical_distinct_objects_and_quoted_keys_are_readable,
    raw_delta_canonical_distinct_objects_case
);
raw_delta_async_case!(
    raw_delta_nested_duplicate_keys_reject_after_correct_cas_identity,
    raw_delta_nested_duplicates_case
);
raw_delta_async_case!(
    raw_delta_rejects_incorrect_header_or_payload_with_correct_cas_identity,
    raw_delta_bad_header_and_payload_case
);
