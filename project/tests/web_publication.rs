#![cfg(target_arch = "wasm32")]
// Compile the production kernel as a private integration-test module so browser tests can
// exercise its internal reference entrypoint without adding a public storage-write API.
#[allow(dead_code)]
#[path = "../src/publication.rs"]
mod publication;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectCommitError, ProjectCommitId};
use cell_storage::{
    AsyncStorage, OperationContext, StorageMutation, VirtualPath, WebHybridStorage,
};
use db::BlobId;
use std::collections::BTreeMap;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test(async)]
async fn browser_reference_publication_reopens_and_reuses_retained_blocks_without_cas() {
    let database = format!(
        "cell-publication-test-{}-{}",
        js_sys::Date::now(),
        js_sys::Math::random()
    );
    let storage = WebHybridStorage::open(&database).await.unwrap();
    let p = publication::ProjectPublisher::new(storage);
    let mut ids = SequenceIdGenerator::new(700_000);
    let ready = p
        .prepare(ids.generate(), None, 0, b"catalog0", b"session0", &[])
        .await
        .unwrap();
    let base = p.publish(ready).await.unwrap();
    let mut blocks = BTreeMap::new();
    for value in 1..=3 {
        let bytes = vec![value; 1024 * 1024];
        let hash = p.store_object(&bytes).await.unwrap();
        blocks.insert(hash, bytes.len() as u64);
    }
    let content: VirtualPath = "project://Content/model.cellmodel".parse().unwrap();
    let ready = p
        .prepare_checked_with_objects(
            ids.generate(),
            Some(&base),
            1,
            b"catalog1",
            b"session1",
            &[StorageMutation::Write {
                path: content.clone(),
                bytes: b"descriptor".to_vec(),
            }],
            &BTreeMap::new(),
            &blocks,
        )
        .await
        .unwrap();
    let head = p.publish(ready).await.unwrap();
    assert_eq!(p.publish(ready).await.unwrap(), head);
    drop(p);
    let p = publication::ProjectPublisher::new(WebHybridStorage::open(&database).await.unwrap());
    p.recover().await.unwrap();
    assert_eq!(
        p.load_state().await.unwrap().unwrap(),
        (head.clone(), b"catalog1".to_vec(), b"session1".to_vec())
    );
    assert_eq!(
        p.storage()
            .read_async(&content, &OperationContext::default())
            .await
            .unwrap(),
        b"descriptor"
    );
    for (hash, len) in &blocks {
        let bytes = p
            .storage()
            .read_async(
                &publication::resource_object_path(*hash).unwrap(),
                &OperationContext::default().with_budget(*len),
            )
            .await
            .unwrap();
        assert_eq!(BlobId::for_bytes(&bytes), *hash);
        let source: VirtualPath = format!("project://.cell/publication/objects/{}", hash.hex())
            .parse()
            .unwrap();
        p.storage().remove_async(&source).await.unwrap();
    }
    let retained = p
        .prepare_checked_with_object_dependencies(
            ids.generate(),
            Some(&head),
            2,
            b"catalog2",
            b"session2",
            &[],
            &BTreeMap::new(),
            &BTreeMap::new(),
            &blocks,
        )
        .await
        .unwrap();
    assert_eq!(p.publish(retained).await.unwrap().generation, 2);
    drop(p);
    let p = publication::ProjectPublisher::new(WebHybridStorage::open(&database).await.unwrap());
    p.recover().await.unwrap();
    assert_eq!(p.head().await.unwrap().unwrap().generation, 2);
}
