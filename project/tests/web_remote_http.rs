#![cfg(target_arch = "wasm32")]
use cell_project::{
    HttpRemoteProjectConfig, HttpRemoteProjectGateway, ProjectStoreErrorCode, RemoteProjectGateway,
};
use std::time::Duration;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen::prelude::wasm_bindgen(inline_js = "
let savedFetch;
let observedSignal;
export function observeFetch() {
  savedFetch = window.fetch;
  observedSignal = undefined;
  window.fetch = function(request, options) { observedSignal = request.signal; return savedFetch.call(this, request, options); };
}
export function observedAbort() { return observedSignal?.aborted ?? false; }
export function restoreFetch() { window.fetch = savedFetch; }
")]
extern "C" {
    fn observeFetch();
    fn observedAbort() -> bool;
    fn restoreFetch();
}
struct RestoreFetch;
impl Drop for RestoreFetch {
    fn drop(&mut self) {
        restoreFetch();
    }
}

#[wasm_bindgen_test(async)]
async fn browser_fetch_deadline_covers_body_and_body_budget_is_enforced() {
    for (prefix, expected) in [
        ("ok", None),
        ("large", Some(ProjectStoreErrorCode::Transport)),
        ("slow", Some(ProjectStoreErrorCode::Offline)),
    ] {
        let config = HttpRemoteProjectConfig::new(&format!("http://127.0.0.1:18093/{prefix}/"))
            .unwrap()
            .with_timeout(Duration::from_millis(200))
            .with_body_limits(1024, 128);
        let gateway = HttpRemoteProjectGateway::new(config).unwrap();
        let result = gateway.list_projects().await;
        match expected {
            Some(code) => assert_eq!(result.unwrap_err().code(), code, "{prefix}"),
            None => assert!(result.unwrap().is_empty()),
        }
    }
}

#[wasm_bindgen_test(async)]
async fn dropping_pending_remote_future_aborts_fetch() {
    use std::future::Future;
    let gateway = HttpRemoteProjectGateway::new(
        HttpRemoteProjectConfig::new("http://127.0.0.1:18093/slow/").unwrap(),
    )
    .unwrap();
    observeFetch();
    let _restore = RestoreFetch;
    let mut future = Box::pin(gateway.list_projects());
    std::future::poll_fn(|context| {
        assert!(future.as_mut().poll(context).is_pending());
        std::task::Poll::Ready(())
    })
    .await;
    assert!(!observedAbort());
    drop(future);
    assert!(observedAbort());
}
