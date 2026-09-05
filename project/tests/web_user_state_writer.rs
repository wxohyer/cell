#![cfg(target_arch = "wasm32")]

use cell_project::{
    ProjectCreateRequest, ProjectUserStateKey, ProjectUserStateWriter, WebProjectStoreProvider,
    web_provider_handle,
};
use std::time::Duration;
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test(async)]
async fn web_user_state_coalesces_and_flushes_latest_generation() {
    let provider = web_provider_handle(WebProjectStoreProvider::open().await.unwrap());
    let session = provider
        .create_project(ProjectCreateRequest {
            name: format!("Writer test {}", js_sys::Date::now()),
            locator: None,
        })
        .await
        .unwrap();
    let project = session.manifest().project_id;
    let writer = ProjectUserStateWriter::new(Duration::from_millis(10));
    let key = ProjectUserStateKey::new(project, "browser-state-test");
    for value in 1..=30_u8 {
        writer
            .queue(provider.clone(), key.clone(), vec![value])
            .unwrap();
    }
    assert!(writer.flush(Duration::from_secs(5)).await);
    assert_eq!(
        provider
            .read_user_state(project, &key.state_key)
            .await
            .unwrap(),
        Some(vec![30])
    );
    let mut last_generation = 0;
    while let Some(completion) = writer.poll_completed() {
        assert!(completion.result.is_ok());
        assert!(completion.generation > last_generation);
        last_generation = completion.generation;
    }
    assert_eq!(last_generation, 30);
    writer
        .queue(provider.clone(), key.clone(), vec![31])
        .unwrap();
    assert!(writer.flush(Duration::from_secs(5)).await);
    assert_eq!(
        provider
            .read_user_state(project, &key.state_key)
            .await
            .unwrap(),
        Some(vec![31])
    );
}
