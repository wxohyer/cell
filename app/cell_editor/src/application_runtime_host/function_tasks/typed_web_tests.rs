//! Explicit actual App-linked validator / typed Worker / peak-lease callbacks.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::*;
struct DropSpy(Arc<AtomicUsize>);
impl Drop for DropSpy {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}
async fn module() -> Arc<ValidatedModule> {
    let bytes = JsFuture::from(web_task_tests::load_module(
        option_env!("CELL_APP_TYPED_GUEST_URL").expect("freeze typed guest HTTP URL"),
    ))
    .await
    .unwrap()
    .unchecked_into::<Uint8Array>()
    .to_vec();
    let module = ValidatedModule::validate(bytes.into()).unwrap();
    assert_eq!(
        module.digest(),
        "sha256:914eaaa0311a96c8f53397fb85efbd84cb349898484c7cfb28c5af78ef585470"
    );
    Arc::new(module)
}
async fn request(module: &ValidatedModule, business: bool) -> Vec<u8> {
    let bytes = JsFuture::from(web_task_tests::load_module(
        option_env!("CELL_APP_TYPED_VECTOR_URL").expect("freeze exact request vector URL"),
    ))
    .await
    .unwrap()
    .unchecked_into::<Uint8Array>()
    .to_vec();
    let vectors: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let case = &vectors["cases"][if business { 2 } else { 0 }];
    let raw = serde_json::to_vec(&case["request"]).unwrap();
    cell_blueprint_function::typed::wire::decode_request(
        &module.section().library,
        &module.section().library.functions[0],
        &raw,
        Default::default(),
    )
    .unwrap();
    raw
}
async fn wait(task: &mut TypedTask) -> Result<TypedOutput, LibraryCallError> {
    for _ in 0..2400 {
        if let Some(result) = task.poll() {
            return result;
        }
        JsFuture::from(web_task_tests::yield_browser())
            .await
            .unwrap();
    }
    panic!("actual App typed task did not retire");
}
#[wasm_bindgen_test]
#[ignore = "requires frozen typed guest, exact requests and same-origin production runner/worker"]
async fn actual_app_typed_worker_complete_values_and_peak_lease() {
    let diag = JsFuture::from(web_task_tests::worker_diagnostic())
        .await
        .unwrap();
    console_log!("Worker harness diagnostic {}", diag.as_string().unwrap());
    let module = module().await;
    let drops = Arc::new(AtomicUsize::new(0));
    let mut backend = Backend::new().unwrap();
    let raw = request(&module, false).await;
    let mut task = backend
        .submit_typed(
            module.clone(),
            0,
            "transform",
            raw,
            Box::new(DropSpy(drops.clone())),
        )
        .unwrap();
    let output = wait(&mut task).await.unwrap();
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    assert_eq!(output.outputs.values().len(), 3);
    assert_eq!(
        output.outputs.values()["maximum"],
        cell_blueprint_function::typed::DataValue::Integer(i64::MAX)
    );
    assert!(
        matches!(&output.outputs.values()["result"],cell_blueprint_function::typed::DataValue::Array {items,..} if items.len()==1)
    );
    assert!(matches!(
        &output.outputs.values()["state"],
        cell_blueprint_function::typed::DataValue::Enum { .. }
    ));
    assert!(task.poll().is_none());
    drop(task);
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    drop(output);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    let mut task = backend
        .submit_typed(
            module.clone(),
            0,
            "transform",
            request(&module, true).await,
            Box::new(DropSpy(drops.clone())),
        )
        .unwrap();
    let error = wait(&mut task).await.err().unwrap();
    assert_eq!(error.kind, LibraryCallErrorKind::Business);
    assert_eq!(error.code, "test.typed.range");
    assert_eq!(drops.load(Ordering::SeqCst), 2);
    web_task_tests::worker_restore();
}
#[wasm_bindgen_test]
#[ignore = "requires frozen typed guest, exact requests and same-origin production runner/worker"]
async fn actual_app_typed_cancel_loading_reclaims_peak_lease_once() {
    let module = module().await;
    let drops = Arc::new(AtomicUsize::new(0));
    let mut backend = Backend::new().unwrap();
    let task = backend
        .submit_typed(
            module.clone(),
            0,
            "transform",
            request(&module, false).await,
            Box::new(DropSpy(drops.clone())),
        )
        .unwrap();
    task.cancel();
    drop(task);
    for _ in 0..200 {
        if drops.load(Ordering::SeqCst) == 1 {
            break;
        }
        JsFuture::from(web_task_tests::yield_browser())
            .await
            .unwrap();
    }
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    drop(backend);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}
