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
    let notified = Arc::new(AtomicUsize::new(0));
    let wake = notified.clone();
    task.set_completion_waker(Some(Arc::new(move || {
        wake.fetch_add(1, Ordering::SeqCst);
    })));

    for _ in 0..2400 {
        if notified.load(Ordering::SeqCst) > 0 {
            assert_eq!(notified.load(Ordering::SeqCst), 1);
            let result = task
                .poll()
                .expect("completion wake precedes no physical retirement barrier");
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

// M6A uses the same sealed scalar package as the formal Native Command tests.
// It exercises FunctionTaskHost + original RunSession continuation, not Backend alone.
#[wasm_bindgen_test]
#[ignore = "requires actual browser and same-origin production runner/worker; no external guest URL"]
async fn m6a_actual_app_worker_business_capture_and_propagate() {
    use super::super::capture_runtime_tests;
    use blueprint_compiler::LibraryErrorMode;
    let diagnostic = JsFuture::from(web_task_tests::worker_diagnostic())
        .await
        .unwrap();
    console_log!(
        "M6A actual Worker diagnostic {}",
        diagnostic.as_string().unwrap()
    );
    for value in [7, i64::MAX] {
        let mut rig = capture_runtime_tests::fixture(value, LibraryErrorMode::CaptureBusiness);
        let mut finished = false;
        for _ in 0..2400 {
            if rig.pump() {
                finished = true;
                break;
            }
            JsFuture::from(web_task_tests::yield_browser())
                .await
                .unwrap();
        }
        assert!(finished, "actual App capture task did not terminate");
        rig.assert_captured(value == 7);
    }
    let mut rig = capture_runtime_tests::fixture(i64::MAX, LibraryErrorMode::Propagate);
    let mut finished = false;
    for _ in 0..2400 {
        if rig.pump() {
            finished = true;
            break;
        }
        JsFuture::from(web_task_tests::yield_browser())
            .await
            .unwrap();
    }
    assert!(finished, "actual App propagate task did not terminate");
    rig.assert_fault(LibraryCallErrorKind::Business);
    let mut rig = capture_runtime_tests::fixture(i64::MAX, LibraryErrorMode::CaptureBusiness);
    rig.grant.revoke();
    let mut finished = false;
    for _ in 0..2400 {
        if rig.pump() {
            finished = true;
            break;
        }
        JsFuture::from(web_task_tests::yield_browser())
            .await
            .unwrap();
    }
    assert!(finished, "actual App revoked task did not terminate");
    rig.assert_fault(LibraryCallErrorKind::Permission);
    let bytes = JsFuture::from(web_task_tests::load_module("capture-buffer.cellfn"))
        .await
        .unwrap()
        .unchecked_into::<Uint8Array>()
        .to_vec();
    let mut buffer = super::super::buffer_tests::m6a_fixture_from_bytes(&bytes);
    let mut finished = false;
    for _ in 0..2400 {
        if super::super::buffer_tests::m6a_pump(&mut buffer) {
            finished = true;
            break;
        }
        JsFuture::from(web_task_tests::yield_browser())
            .await
            .unwrap();
    }
    assert!(finished, "actual App buffer capture did not terminate");
    super::super::buffer_tests::m6a_assert_captured(&mut buffer);
    let mut buffer = super::super::buffer_tests::m6a_success_credit_fixture(&bytes);
    let mut staged = false;
    for _ in 0..2400 {
        if super::super::buffer_tests::m6a_stage_success(&mut buffer) {
            staged = true;
            break;
        }
        JsFuture::from(web_task_tests::yield_browser())
            .await
            .unwrap();
    }
    assert!(staged, "actual App capture buffer output did not stage");
    super::super::buffer_tests::m6a_assert_staged_credit(&mut buffer);
    let mut finished = false;
    for _ in 0..2400 {
        if super::super::buffer_tests::m6a_pump(&mut buffer) {
            finished = true;
            break;
        }
        JsFuture::from(web_task_tests::yield_browser())
            .await
            .unwrap();
    }
    assert!(
        finished,
        "actual App capture buffer output did not seal/resume"
    );
    super::super::buffer_tests::m6a_assert_success_credit_returned(&buffer);
    let bytes = JsFuture::from(web_task_tests::load_module("capture-typed.cellfn"))
        .await
        .unwrap()
        .unchecked_into::<Uint8Array>()
        .to_vec();
    let mut typed = super::super::typed_tests::m6a_fixture_from_bytes(&bytes);
    let mut finished = false;
    for _ in 0..2400 {
        if super::super::typed_tests::m6a_pump(&mut typed) {
            finished = true;
            break;
        }
        JsFuture::from(web_task_tests::yield_browser())
            .await
            .unwrap();
    }
    assert!(finished, "actual App typed capture did not terminate");
    super::super::typed_tests::m6a_assert_captured(&mut typed);
    let mut typed = super::super::typed_tests::m6a_success_credit_fixture(&bytes);
    let mut staged = false;
    for _ in 0..2400 {
        if super::super::typed_tests::m6a_stage_success(&mut typed) {
            staged = true;
            break;
        }
        JsFuture::from(web_task_tests::yield_browser())
            .await
            .unwrap();
    }
    assert!(
        staged,
        "actual App typed success did not stage under FIFO backpressure"
    );
    super::super::typed_tests::m6a_assert_staged_credit(&mut typed);
    let mut finished = false;
    for _ in 0..2400 {
        if super::super::typed_tests::m6a_pump(&mut typed) {
            finished = true;
            break;
        }
        JsFuture::from(web_task_tests::yield_browser())
            .await
            .unwrap();
    }
    assert!(finished, "actual App typed success did not seal and resume");
    super::super::typed_tests::m6a_assert_success_credit_returned(&typed);
    web_task_tests::worker_restore();
}

#[wasm_bindgen_test]
#[ignore = "requires actual browser and same-origin production runner/worker"]
async fn actual_app_scalar_worker_wakes_original_runtime_continuation() {
    use super::super::capture_runtime_tests;
    use blueprint_compiler::LibraryErrorMode;
    JsFuture::from(web_task_tests::worker_diagnostic())
        .await
        .unwrap();
    for value in [7, i64::MAX] {
        let mut rig = capture_runtime_tests::fixture(value, LibraryErrorMode::CaptureBusiness);
        let notices = Arc::new(AtomicUsize::new(0));
        let wake = notices.clone();
        rig.host.tasks.set_completion_waker(Some(Arc::new(move || {
            wake.fetch_add(1, Ordering::SeqCst);
        })));
        let mut seen = 0;
        let mut finished = false;
        for _ in 0..2400 {
            let delivered = notices.load(Ordering::SeqCst);
            if delivered != seen {
                seen = delivered;
                assert!(seen <= 3, "waiting must not self-notify repeatedly");
                if rig.pump() {
                    finished = true;
                    break;
                }
            }
            JsFuture::from(web_task_tests::yield_browser())
                .await
                .unwrap();
        }
        assert!(
            finished,
            "actual task must notify the original Runtime without any frame"
        );
        assert_eq!(rig.session.observe().active_time, std::time::Duration::ZERO);
        rig.assert_captured(value == 7);
    }
    web_task_tests::worker_restore();
}
