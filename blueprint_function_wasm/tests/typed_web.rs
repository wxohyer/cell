//! Explicit real-browser QA: build the typed guest and serve the unmodified
//! executor/worker plus current Rust validator from the task artifact directory.
//! The hidden frame is a test host; no editor UI or substitute guest algorithm runs.
#![cfg(all(target_arch = "wasm32", feature = "web-backend"))]
use wasm_bindgen::prelude::*;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);
#[wasm_bindgen(inline_js = r#"
export function runTypedProbe(url) {
  return new Promise((resolve,reject) => {
    const endpoint=new URL(url);endpoint.searchParams.set("parent_origin",location.origin);
    const frame=document.createElement('iframe');
    frame.hidden=true;
    const cleanup=()=>{clearTimeout(timer);window.removeEventListener('message',done);frame.remove();};
    const done=event=>{
      if(event.origin!==endpoint.origin || event.source!==frame.contentWindow || event.data?.type!=='cell-typed-probe') return;
      const report=event.data.report;cleanup();resolve(JSON.stringify(report));
    };
    const timer=setTimeout(()=>{cleanup();reject(new Error('typed browser probe timed out'));},60000);
    window.addEventListener('message',done);
    frame.src=endpoint.href;document.body.append(frame);
  });
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = runTypedProbe)]
    fn run_typed_probe(url: &str) -> js_sys::Promise;
}
#[wasm_bindgen_test]
#[ignore = "requires CELL_TYPED_WEB_PROBE_URL and a locally built exact typed guest/validator"]
async fn actual_typed_guest_vectors_in_browser_workers() {
    let url = option_env!("CELL_TYPED_WEB_PROBE_URL")
        .expect("set the exact local typed probe URL when compiling this explicit QA test");
    let report = wasm_bindgen_futures::JsFuture::from(run_typed_probe(url))
        .await
        .expect("real typed browser probe completed");
    let report: serde_json::Value = serde_json::from_str(&report.as_string().unwrap()).unwrap();
    assert_eq!(
        report["cases"].as_array().unwrap().len(),
        6,
        "all positive and rejection cases must execute"
    );
    assert_eq!(report["pass"], true, "{report}");
    assert_eq!(report["profile"], "cell.typed.v1");
    let digest = option_env!("CELL_TYPED_MODULE_DIGEST")
        .expect("freeze the exact module digest in the browser test");
    for case in report["cases"].as_array().unwrap() {
        assert_eq!(case["module_digest"], digest);
        assert_eq!(case["pass"], true, "{case}");
    }
    println!("TYPED_WEB_REPORT={report}");
    assert_eq!(report["statistics"]["typedStagingBytes"], 0);
    assert_eq!(report["statistics"]["active"], 0);
    assert_eq!(report["statistics"]["queued"], 0);
}
