//! Real App-linked validator + production JS bridge + Worker guest callbacks.
//! Resource Drop spies observe actual lifecycle ordering; no author writer runs.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);
#[wasm_bindgen(inline_js = r#"
export async function appBufferModule(url){const response=await fetch(url,{cache:'no-store'});if(!response.ok)throw new Error('guest HTTP '+response.status);return new Uint8Array(await response.arrayBuffer());}
export function appBufferYield(){return new Promise(resolve=>setTimeout(resolve,5));}
// The official wasm-bindgen test runner wraps module Worker URLs in an async
// console-forwarding blob. Its first prepare message is lost in this environment.
// Compare with the retained same-Realm native constructor, then isolate only
// that test instrumentation; production runner/validator/guest remain unchanged.
let originalWorker=null;
export async function appBufferWorkerDiagnostic(){
 const Native=Worker.prototype.constructor;
 const run=Ctor=>new Promise(resolve=>{
  const worker=new Ctor(new URL('cell-function-wasm/worker.js',document.baseURI).href,{type:'module'});
  const timer=setTimeout(()=>{worker.terminate();resolve('no-message');},1000);
  worker.onmessage=event=>{clearTimeout(timer);worker.terminate();resolve(event.data.type);};
  worker.onerror=event=>{clearTimeout(timer);worker.terminate();resolve('error:'+event.message);};
  const bytes=new Uint8Array([0,97,115,109,1,0,0,0]);worker.postMessage({type:'prepare',id:1,bytes:bytes.buffer},[bytes.buffer]);
 });
 const before=await run(Worker),native=await run(Native);
 originalWorker=globalThis.Worker;globalThis.Worker=Native;
 return JSON.stringify({testHarnessWorker:before,nativeWorker:native});
}
export function appBufferWorkerRestore(){globalThis.Worker=originalWorker;originalWorker=null;}
export function appBufferDiag(task){return JSON.stringify({phase:task.phase,running:task.running,loadState:task.host.loadState,statistics:task.host.executor?.statistics,
 now:performance.now(),deadline:task.deadline,resources:performance.getEntriesByType('resource').map(e=>({name:e.name,duration:e.duration}))});}
"#)]
extern "C" {
    #[wasm_bindgen(js_name=appBufferModule)]
    pub(in crate::application_runtime_host::function_tasks) fn load_module(
        url: &str,
    ) -> js_sys::Promise;
    #[wasm_bindgen(js_name=appBufferYield)]
    pub(in crate::application_runtime_host::function_tasks) fn yield_browser() -> js_sys::Promise;
    #[wasm_bindgen(js_name=appBufferDiag)]
    fn diagnostics(task: &JsValue) -> String;
    #[wasm_bindgen(js_name=appBufferWorkerDiagnostic)]
    pub(super) fn worker_diagnostic() -> js_sys::Promise;
    #[wasm_bindgen(js_name=appBufferWorkerRestore)]
    pub(super) fn worker_restore();
}
struct DropSpy(Arc<AtomicUsize>);
impl Drop for DropSpy {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}
async fn module() -> Arc<ValidatedModule> {
    let url =
        option_env!("CELL_APP_BUFFER_GUEST_URL").expect("freeze exact local App Buffer guest URL");
    let bytes = JsFuture::from(load_module(url)).await.unwrap();
    let bytes = bytes.unchecked_into::<Uint8Array>().to_vec();
    let module = ValidatedModule::validate(Arc::from(bytes)).unwrap();
    assert_eq!(
        module.digest(),
        "sha256:6dd7e13906238328ae4243ec1b040350e7aeb886616f5c900823e7dcb97da9d2"
    );
    Arc::new(module)
}
async fn wait(task: &mut BufferTask) -> Result<BufferOutput, LibraryCallError> {
    let notified = Arc::new(AtomicUsize::new(0));
    let wake = notified.clone();
    task.set_completion_waker(Some(Arc::new(move || {
        wake.fetch_add(1, Ordering::SeqCst);
    })));

    for _ in 0..2000 {
        if notified.load(Ordering::SeqCst) > 0 {
            assert_eq!(notified.load(Ordering::SeqCst), 1);
            let result = task
                .poll()
                .expect("completion wake precedes no physical retirement barrier");
            if result.is_err() {
                console_log!("App buffer diagnostic: {}", diagnostics(&task.value));
            }
            return result;
        }
        JsFuture::from(yield_browser()).await.unwrap();
    }
    panic!("real App Buffer task did not reach physically terminal outcome");
}
#[wasm_bindgen_test]
#[ignore = "requires exact guest HTTP server and production runner/worker under current browser test origin"]
async fn actual_app_buffer_worker_execution_and_output_callbacks() {
    let diagnostic = JsFuture::from(worker_diagnostic()).await.unwrap();
    console_log!(
        "Worker constructor diagnostic {}",
        diagnostic.as_string().unwrap()
    );
    let module = module().await;
    let spec = module
        .section()
        .library
        .functions
        .iter()
        .find(|s| s.id == "gzip")
        .unwrap();
    let call = cell_blueprint_function::buffer::HostCall::prepare(
        spec,
        cell_blueprint_function::buffer::CallArguments {
            inputs: [(
                "input".into(),
                cell_blueprint_function::buffer::InputValue::Bytes(b"abc".to_vec()),
            )]
            .into(),
            parameters: [(
                "limit".into(),
                cell_blueprint_function::ScalarValue::Integer(64),
            )]
            .into(),
        },
        Default::default(),
    )
    .unwrap();
    let execution = Arc::new(AtomicUsize::new(0));
    let output = Arc::new(AtomicUsize::new(0));
    let mut backend = Backend::new().unwrap();
    let entry = module.entry("gzip").unwrap().entry_key;
    let mut task = backend
        .submit_buffer(
            module,
            entry,
            "gzip",
            call,
            Box::new(DropSpy(execution.clone())),
            Box::new(DropSpy(output.clone())),
            64,
        )
        .unwrap();
    assert_eq!(execution.load(Ordering::SeqCst), 0);
    assert_eq!(output.load(Ordering::SeqCst), 0);
    let mut result = wait(&mut task).await.unwrap();
    assert_eq!(execution.load(Ordering::SeqCst), 1);
    assert_eq!(output.load(Ordering::SeqCst), 0);
    assert_eq!(result.receipt.status, Some(0));
    assert_eq!(result.receipt.buffers.len(), 1);
    assert_eq!(result.receipt.buffers[0].capacity, 64);
    let slot = result.receipt.buffers[0].slot;
    let bytes = buffer_view(&result.value, slot).unwrap();
    assert_eq!(&bytes.to_vec()[..3], &[0x1f, 0x8b, 8]);
    assert!(task.poll().is_none());
    drop(task);
    assert_eq!(output.load(Ordering::SeqCst), 0);
    result.release().unwrap();
    assert_eq!(output.load(Ordering::SeqCst), 1);
    assert_eq!(bytes.buffer().byte_length(), 0);
    result.release().unwrap();
    drop(result);
    assert_eq!(output.load(Ordering::SeqCst), 1);
    worker_restore();
}
#[wasm_bindgen_test]
#[ignore = "requires exact guest HTTP server and production runner/worker under current browser test origin"]
async fn actual_app_buffer_loading_cancel_reclaims_callbacks_once() {
    let module = module().await;
    let spec = module
        .section()
        .library
        .functions
        .iter()
        .find(|s| s.id == "gzip")
        .unwrap();
    let call = cell_blueprint_function::buffer::HostCall::prepare(
        spec,
        cell_blueprint_function::buffer::CallArguments {
            inputs: [(
                "input".into(),
                cell_blueprint_function::buffer::InputValue::Bytes(vec![]),
            )]
            .into(),
            parameters: Default::default(),
        },
        Default::default(),
    )
    .unwrap();
    let execution = Arc::new(AtomicUsize::new(0));
    let output = Arc::new(AtomicUsize::new(0));
    let mut backend = Backend::new().unwrap();
    let entry = module.entry("gzip").unwrap().entry_key;
    let mut task = backend
        .submit_buffer(
            module,
            entry,
            "gzip",
            call,
            Box::new(DropSpy(execution.clone())),
            Box::new(DropSpy(output.clone())),
            8388608,
        )
        .unwrap();
    task.cancel();
    for _ in 0..100 {
        if execution.load(Ordering::SeqCst) == 1 {
            break;
        }
        JsFuture::from(yield_browser()).await.unwrap();
    }
    assert_eq!(execution.load(Ordering::SeqCst), 1);
    assert_eq!(output.load(Ordering::SeqCst), 1);
    assert!(task.poll().is_none());
    drop(task);
    drop(backend);
    JsFuture::from(yield_browser()).await.unwrap();
    assert_eq!(execution.load(Ordering::SeqCst), 1);
    assert_eq!(output.load(Ordering::SeqCst), 1);
}
