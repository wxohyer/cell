use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::publication::ProjectPublisher;
use cell_storage::{AsyncStorage, OperationContext, StorageMutation, StorageScheme, VirtualPath};

async fn publish_and_reopen<S: AsyncStorage>(storage: S) -> S {
    let publisher = ProjectPublisher::new(storage);
    let mut ids = SequenceIdGenerator::default();
    let target = VirtualPath::new(StorageScheme::Project, "Content/test.txt").unwrap();
    let ready = publisher
        .prepare(
            ids.generate(),
            None,
            7,
            b"catalog",
            b"session",
            &[StorageMutation::Write {
                path: target.clone(),
                bytes: b"payload".to_vec(),
            }],
        )
        .await
        .unwrap();
    publisher.publish(ready).await.unwrap();
    publisher.recover().await.unwrap();
    assert_eq!(
        publisher
            .storage()
            .read_async(&target, &OperationContext::default())
            .await
            .unwrap(),
        b"payload"
    );
    publisher.into_storage()
}
async fn verify_reopen<S: AsyncStorage>(storage: S) {
    let publisher = ProjectPublisher::new(storage);
    let (head, catalog, session) = publisher.load_state().await.unwrap().unwrap();
    assert_eq!(head.generation, 7);
    assert_eq!(catalog, b"catalog");
    assert_eq!(session, b"session");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn desktop_publication_reopens_from_read_only_mount() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let storage = cell_storage::DesktopFsStorage::builder()
            .mount(StorageScheme::Project, dir.path())
            .build()
            .unwrap();
        drop(publish_and_reopen(storage).await);
        let reopened = cell_storage::DesktopFsStorage::builder()
            .mount_read_only(StorageScheme::Project, dir.path())
            .build()
            .unwrap();
        verify_reopen(reopened).await;
    });
}

#[cfg(target_arch = "wasm32")]
mod browser {
    use super::*;
    use wasm_bindgen_test::*;
    wasm_bindgen_test_configure!(run_in_browser);
    #[wasm_bindgen_test(async)]
    async fn indexed_db_publication_reopens_after_connection_drop() {
        let name = format!("cell-publication-test-{}", js_sys::Date::now());
        let storage = cell_storage::WebStorage::open(&name).await.unwrap();
        drop(publish_and_reopen(storage).await);
        verify_reopen(cell_storage::WebStorage::open(&name).await.unwrap()).await;
    }
}
