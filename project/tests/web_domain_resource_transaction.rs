#![cfg(target_arch = "wasm32")]
#[path = "support/domain_resource.rs"]
mod support;
use cell_project::*;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);
#[wasm_bindgen_test(async)]
async fn browser_existing_owner_body_and_exact_dependencies_are_one_recoverable_transaction() {
    let provider = WebProjectStoreProvider::open().await.unwrap();
    provider
        .register_domain_adapters(vec![support::adapter()])
        .unwrap();
    let session = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: format!("neutral dependency {}", js_sys::Date::now()),
            locator: None,
        }))
        .await
        .into_session()
        .unwrap();
    let project = session.manifest().project_id;
    let (asset, body, deps) = support::exercise(&session).await;
    let cold = WebProjectStoreProvider::open().await.unwrap();
    cold.register_domain_adapters(vec![support::adapter()])
        .unwrap();
    let reopened = cold
        .open_project(
            ProjectLocator::BrowserProject(project),
            ProjectAccessMode::ReadOnly,
        )
        .await
        .unwrap();
    support::assert_reopened(&reopened, asset, &body, &deps).await;
    assert_eq!(
        reopened.edit_cursor().unwrap(),
        session.edit_cursor().unwrap()
    );
    assert_eq!(
        reopened.history_state().unwrap(),
        session.history_state().unwrap()
    );
}
