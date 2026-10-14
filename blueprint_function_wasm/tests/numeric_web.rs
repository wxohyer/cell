//! Explicit real-browser QA: build the numeric guest and serve the unmodified
//! executor/worker plus current Rust validator from the task artifact directory.
//! The hidden frame is a test host; no editor UI or substitute guest algorithm runs.
#![cfg(all(target_arch = "wasm32", feature = "web-backend"))]
use wasm_bindgen::prelude::*;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);
#[wasm_bindgen(inline_js = r#"
export function runNumericProbe(url) {
  return new Promise((resolve,reject) => {
    const endpoint=new URL(url);
    const frame=document.createElement('iframe');
    frame.hidden=true;
    const cleanup=()=>{clearTimeout(timer);window.removeEventListener('message',done);frame.remove();};
    const done=event=>{
      if(event.origin!==endpoint.origin || event.source!==frame.contentWindow || event.data?.type!=='cell-numeric-probe') return;
      const report=event.data.report;cleanup();resolve(JSON.stringify(report));
    };
    const timer=setTimeout(()=>{cleanup();reject(new Error('numeric browser probe timed out'));},60000);
    window.addEventListener('message',done);
    frame.src=endpoint.href;document.body.append(frame);
  });
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = runNumericProbe)]
    fn run_numeric_probe(url: &str) -> js_sys::Promise;
}
#[wasm_bindgen_test]
#[ignore = "requires CELL_NUMERIC_WEB_PROBE_URL and a locally built exact numeric guest/validator"]
async fn actual_numeric_guest_vectors_in_browser_workers() {
    let url = option_env!("CELL_NUMERIC_WEB_PROBE_URL")
        .expect("set the exact local numeric probe URL when compiling this explicit QA test");
    let report = wasm_bindgen_futures::JsFuture::from(run_numeric_probe(url))
        .await
        .expect("real numeric browser probe completed");
    let report: serde_json::Value = serde_json::from_str(&report.as_string().unwrap()).unwrap();
    assert_eq!(
        report["cases"].as_array().unwrap().len(),
        31,
        "all positive and rejection cases must execute"
    );
    assert_eq!(report["pass"], true, "{report}");
    let digest = option_env!("CELL_NUMERIC_MODULE_DIGEST")
        .expect("freeze the exact module digest in the browser test");
    for case in report["cases"].as_array().unwrap() {
        assert_eq!(case["module_digest"], digest);
        assert_eq!(case["pass"], true, "{case}");
    }
    assert_eq!(report["statistics"]["active"], 0);
    assert_eq!(report["statistics"]["queued"], 0);
}
