//! 独立role/profile回归：同1MiB总cap不能把Diff或Request误认Control。
use super::*;

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn data_role_small_cap_keeps_long_strings_and_control_profile_stays_closed() {
    let text = "x".repeat(65 * 1024);
    let canonical = serde_json::to_vec(&text).unwrap();
    for role in [Role::Diff, Role::Delta, Role::Request] {
        let bytes = encode_for_role(&text, role, CONTROL_BYTES, &mut Budget::hot()).unwrap();
        assert_eq!(
            bytes, canonical,
            "profile choice cannot rewrite canonical bytes or original hash"
        );
    }
    assert!(encode(&text, CONTROL_BYTES, &mut Budget::hot()).is_err());
    assert!(encode_for_role(&text, Role::Image, CONTROL_BYTES, &mut Budget::hot()).is_err());
    assert!(encode_for_role(&text, Role::StateRoot, CONTROL_BYTES, &mut Budget::hot()).is_err());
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
    assert!(encode_for_role(&counted, Role::Diff, CONTROL_BYTES, &mut Budget::hot()).is_err());
    assert_eq!(
        counted.calls.get(),
        1,
        "native preflight rejects before count/format/output allocation passes"
    );
    assert!(encode_for_role(&0, Role::Image, CONTROL_BYTES + 1, &mut Budget::hot()).is_err());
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

// Reference's Envelope<Value> boundary, deliberately independent of Blueprint's
// private WireDelta DTO and graph/Pin rules. A Role::Delta positive below means
// canonical opaque payload bytes were accepted, not a legal Blueprint operation.
// The real envelope field is `payload`, not `data`. Production adapters receive
// its Value only after codec::read succeeds; no Value validator can reconstruct
// duplicate keys already collapsed by serde_json::from_slice::<Value>.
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

fn raw_duplicate_replace_once(canonical: &[u8], original: &str, duplicate: &str) -> Vec<u8> {
    let source = std::str::from_utf8(canonical).unwrap();
    assert_eq!(
        source.matches(original).count(),
        1,
        "raw mutation must select one exact object location"
    );
    source.replacen(original, duplicate, 1).into_bytes()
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
    let cases = [
        (
            "payload_same",
            "\"schema_version\":1",
            "\"schema_version\":1,\"schema_version\":1",
        ),
        (
            "payload_different",
            "\"schema_version\":1",
            "\"schema_version\":1,\"schema_version\":2",
        ),
        (
            "wire_count_same",
            "\"before_edge_count\":0",
            "\"before_edge_count\":0,\"before_edge_count\":0",
        ),
        (
            "wire_count_different",
            "\"before_edge_count\":0",
            "\"before_edge_count\":0,\"before_edge_count\":1",
        ),
        (
            "run_nullable_same",
            "\"removed_runs\":[{\"edges\":[],\"left\":null",
            "\"removed_runs\":[{\"edges\":[],\"left\":null,\"left\":null",
        ),
        (
            "run_nullable_null_then_value",
            "\"removed_runs\":[{\"edges\":[],\"left\":null",
            "\"removed_runs\":[{\"edges\":[],\"left\":null,\"left\":{\"probe\":1}",
        ),
        (
            "run_nullable_value_then_null",
            "\"removed_runs\":[{\"edges\":[],\"left\":null",
            "\"removed_runs\":[{\"edges\":[],\"left\":{\"probe\":1},\"left\":null",
        ),
        (
            "run_escaped_alias",
            "\"removed_runs\":[{\"edges\":[],\"left\":null",
            "\"removed_runs\":[{\"edges\":[],\"left\":null,\"\\u006ceft\":null",
        ),
        ("deep_map_same", "\"marker\":7", "\"marker\":7,\"marker\":7"),
        (
            "deep_map_different",
            "\"marker\":7",
            "\"marker\":7,\"marker\":8",
        ),
    ];
    for (name, original, duplicate) in cases {
        let raw = raw_duplicate_replace_once(&canonical, original, duplicate);
        // Typed Envelope<Value> parsing alone succeeds and collapses each
        // duplicate. This sanity check excludes malformed JSON/typed-envelope
        // errors as the reason for the full codec read rejection below.
        let parsed: Envelope<serde_json::Value> = serde_json::from_slice(&raw).unwrap();
        let normalized =
            encode_for_role(&parsed, Role::Delta, Role::Delta.cap(), &mut Budget::hot()).unwrap();
        let (positive_storage, positive_ref) = raw_duplicate_storage(&normalized);
        let positive: serde_json::Value = read(
            &positive_storage,
            &positive_ref,
            raw_duplicate_project(),
            Role::Delta,
            &mut Budget::hot(),
        )
        .await
        .unwrap();
        assert_eq!(
            positive, parsed.payload,
            "{name}: collapsed content itself remains role-decodable"
        );

        let (storage, reference) = raw_duplicate_storage(&raw);
        let verified_raw = read_raw(
            &storage,
            &reference,
            raw_duplicate_project(),
            Role::Delta,
            &mut Budget::hot(),
        )
        .await
        .unwrap();
        assert_eq!(
            verified_raw, raw,
            "{name}: correct digest/length must pass fresh raw CAS checks"
        );
        let mut budget = Budget::hot();
        let result: Result<serde_json::Value> = read(
            &storage,
            &reference,
            raw_duplicate_project(),
            Role::Delta,
            &mut budget,
        )
        .await;
        let error = result.unwrap_err();
        assert_eq!(
            error.code,
            crate::ProjectErrorCode::OperationFailed,
            "{name}: {error:?}"
        );
        assert!(
            error.message.contains("noncanonical object"),
            "{name}: must fail at original-byte Compare, got {error:?}"
        );
        assert!(budget.remaining_allowance().work > 0 && budget.remaining_allowance().resident > 0);
        // No payload Value was returned by read; the production adapter call
        // after this boundary cannot receive these duplicate-bearing bytes.
    }
}

async fn raw_delta_envelope_duplicate_case() {
    let (canonical, _) = raw_duplicate_canonical_fixture().await;
    let needle = format!("\"version\":{VERSION}");
    let replacement = format!("{needle},{needle}");
    let raw = raw_duplicate_replace_once(&canonical, &needle, &replacement);
    assert!(
        serde_json::from_slice::<serde_json::Value>(&raw).is_ok(),
        "duplicate fields are still valid JSON syntax"
    );
    let (storage, reference) = raw_duplicate_storage(&raw);
    assert_eq!(
        read_raw(
            &storage,
            &reference,
            raw_duplicate_project(),
            Role::Delta,
            &mut Budget::hot()
        )
        .await
        .unwrap(),
        raw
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
    assert!(
        error.message.contains("duplicate field") && error.message.contains("version"),
        "typed Envelope duplicate must be distinguished from a CAS/budget error: {error:?}"
    );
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
    raw_delta_duplicate_envelope_version_rejects_in_typed_decode,
    raw_delta_envelope_duplicate_case
);
