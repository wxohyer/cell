//! Explicit real Chrome QA against the same sealed buffer guest used by Native.
//! The HTTP frame runs the production executor/Worker and compiled Rust validator.
#![cfg(all(target_arch = "wasm32", feature = "web-backend"))]
use wasm_bindgen::prelude::*;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);
#[wasm_bindgen(inline_js = r#"
export function runBufferProbe(url) {
 return new Promise((resolve,reject)=>{
  const endpoint=new URL(url),frame=document.createElement('iframe'); frame.hidden=true;
  const cleanup=()=>{clearTimeout(timer);window.removeEventListener('message',done);frame.remove();};
  const done=event=>{if(event.origin!==endpoint.origin||event.source!==frame.contentWindow||event.data?.type!=='cell-buffer-probe')return;
   const report=event.data.report;cleanup();resolve(JSON.stringify(report));};
  const timer=setTimeout(()=>{cleanup();reject(new Error('real buffer Worker probe timed out'));},120000);
  window.addEventListener('message',done);frame.src=endpoint.href;document.body.append(frame);
 });
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name=runBufferProbe)]
    fn run_buffer_probe(url: &str) -> js_sys::Promise;
}
#[wasm_bindgen_test]
#[ignore = "requires exact sealed buffer guest and CELL_BUFFER_WEB_PROBE_URL HTTP fixture"]
async fn actual_buffer_guest_vectors_and_lifecycle_in_chrome_workers() {
    let url = option_env!("CELL_BUFFER_WEB_PROBE_URL").expect("freeze the actual HTTP probe URL");
    let report = wasm_bindgen_futures::JsFuture::from(run_buffer_probe(url))
        .await
        .expect("real buffer Worker probe completed");
    let report: serde_json::Value = serde_json::from_str(&report.as_string().unwrap()).unwrap();
    assert_eq!(report["pass"], true, "{report}");
    let count: usize = option_env!("CELL_BUFFER_VECTOR_COUNT")
        .expect("freeze vector count")
        .parse()
        .unwrap();
    assert_eq!(report["cases"].as_array().unwrap().len(), count);
    let digest =
        option_env!("CELL_BUFFER_MODULE_DIGEST").expect("freeze shared Native/Web module digest");
    for case in report["cases"].as_array().unwrap() {
        assert_eq!(case["module_digest"], digest);
        assert_eq!(case["pass"], true, "{case}");
    }
    assert!(
        report["lifecycle"].as_array().unwrap().len() >= 5,
        "{report}"
    );
    for key in [
        "active",
        "queued",
        "preparing",
        "prepareQueued",
        "stagingBytes",
        "outputTransportBytes",
        "inputTransportBytes",
        "outputReservedBytes",
    ] {
        assert_eq!(report["statistics"][key], 0, "{report}");
    }
}
