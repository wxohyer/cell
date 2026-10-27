//! D仅验证自身typed bytes；手工声明列表与逻辑收费oracle不取自closure collector。
use super::closure::VerifiedRefs;
use super::declared::{ByteVerifiedCache, verify_declared};
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_storage::MemoryStorage;

fn project() -> db::ProjectId {
    SequenceIdGenerator::new(0x5232b101).generate()
}
async fn fixture() -> (MemoryStorage, ObjectRef) {
    let storage = MemoryStorage::default();
    let mut batch = ObjectBatch::default();
    let reference = batch
        .put(
            project(),
            Role::Diff,
            &Vec::<crate::ProjectChange>::new(),
            &mut Budget::cold(),
        )
        .unwrap();
    batch.persist(&storage, &mut Budget::cold()).await.unwrap();
    (storage, reference)
}
async fn missing_extra_case() {
    let (storage, actual) = fixture().await;
    let missing = ObjectRef {
        digest: db::BlobId::for_bytes(b"missing declared object"),
        ..actual.clone()
    };
    let observed = VerifiedRefs::new(project());
    let mut cache = ByteVerifiedCache::default();
    assert!(
        verify_declared(
            &storage,
            project(),
            &[actual, missing],
            &observed,
            &mut cache,
            &mut Budget::cold()
        )
        .await
        .is_err()
    );
}
async fn duplicate_case() {
    let (storage, actual) = fixture().await;
    assert!(
        verify_declared(
            &storage,
            project(),
            &[actual.clone(), actual],
            &VerifiedRefs::new(project()),
            &mut ByteVerifiedCache::default(),
            &mut Budget::cold()
        )
        .await
        .is_err()
    );
}
async fn cached_cross_frame_case() {
    let (storage, actual) = fixture().await;
    let observed = VerifiedRefs::new(project());
    let mut cache = ByteVerifiedCache::default();
    let mut quota = QuotaSet::default();
    for _ in 0..2 {
        let verified = verify_declared(
            &storage,
            project(),
            &[actual.clone()],
            &observed,
            &mut cache,
            &mut Budget::cold(),
        )
        .await
        .unwrap();
        assert_eq!(verified.refs(), &[actual.clone()]);
        quota = quota
            .admit(
                project(),
                verified.refs().iter().cloned(),
                &mut Budget::cold(),
            )
            .unwrap();
        assert_eq!(quota.logical_bytes(), actual.length as u128);
    }
    // 字节cache命中不能把D退化为空；新union仍必须承担完整声明字节。
    let verified = verify_declared(
        &storage,
        project(),
        &[actual.clone()],
        &observed,
        &mut cache,
        &mut Budget::cold(),
    )
    .await
    .unwrap();
    let fresh = QuotaSet::default()
        .admit(
            project(),
            verified.refs().iter().cloned(),
            &mut Budget::cold(),
        )
        .unwrap();
    assert_eq!(fresh.logical_bytes(), actual.length as u128);
}
async fn wrong_typed_case() {
    let storage = MemoryStorage::default();
    let mut batch = ObjectBatch::default();
    // hash/length/ref role均自洽，但Diff payload不是Vec<ProjectChange>。
    let wrong = batch
        .put(
            project(),
            Role::Diff,
            &serde_json::json!({"invalid": true}),
            &mut Budget::cold(),
        )
        .unwrap();
    batch.persist(&storage, &mut Budget::cold()).await.unwrap();
    assert!(
        verify_declared(
            &storage,
            project(),
            &[wrong],
            &VerifiedRefs::new(project()),
            &mut ByteVerifiedCache::default(),
            &mut Budget::cold()
        )
        .await
        .is_err()
    );
}
async fn cache_full_identity_case() {
    let (storage, actual) = fixture().await;
    let observed = VerifiedRefs::new(project());
    let mut cache = ByteVerifiedCache::default();
    verify_declared(
        &storage,
        project(),
        &[actual.clone()],
        &observed,
        &mut cache,
        &mut Budget::cold(),
    )
    .await
    .unwrap();
    let mut conflicting = actual;
    conflicting.length += 1;
    assert!(
        verify_declared(
            &storage,
            project(),
            &[conflicting],
            &observed,
            &mut cache,
            &mut Budget::cold()
        )
        .await
        .is_err()
    );
    let other_project = SequenceIdGenerator::new(0x5232b102).generate();
    assert!(
        verify_declared(
            &storage,
            other_project,
            &[],
            &VerifiedRefs::new(other_project),
            &mut cache,
            &mut Budget::cold()
        )
        .await
        .is_err()
    );
}
macro_rules! async_case {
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
async_case!(
    declared_real_extra_does_not_hide_a_missing_object,
    missing_extra_case
);
async_case!(declared_duplicate_within_frame_is_rejected, duplicate_case);
async_case!(
    declared_cross_frame_cache_preserves_full_logical_union_charge,
    cached_cross_frame_case
);
async_case!(
    declared_hash_valid_but_wrong_typed_payload_is_rejected,
    wrong_typed_case
);
async_case!(
    declared_cache_rejects_full_identity_and_project_rebinding,
    cache_full_identity_case
);

async fn typed_cross_role_alias_case() {
    let (storage, diff) = fixture().await;
    // 同一份真实Diff envelope也可作为不解析的RawBody；此oracle不依赖closure遍历。
    let bytes = super::codec::read_raw(&storage, &diff, project(), Role::Diff, &mut Budget::cold())
        .await
        .unwrap();
    assert_eq!(db::BlobId::for_bytes(&bytes), diff.digest);
    assert_eq!(bytes.len() as u64, diff.length);
    let raw = ObjectRef {
        role: Role::RawBody,
        ..diff.clone()
    };
    let declared = [raw.clone(), diff.clone()];
    let verified = verify_declared(
        &storage,
        project(),
        &declared,
        &VerifiedRefs::new(project()),
        &mut ByteVerifiedCache::default(),
        &mut Budget::cold(),
    )
    .await
    .unwrap();
    assert_eq!(verified.refs(), declared.as_slice());
    let quota = QuotaSet::default()
        .admit(
            project(),
            verified.refs().iter().cloned(),
            &mut Budget::cold(),
        )
        .unwrap();
    assert_eq!(quota.logical_bytes(), 2 * bytes.len() as u128);
}
async_case!(
    declared_real_diff_bytes_allow_raw_body_alias_with_two_logical_charges,
    typed_cross_role_alias_case
);
