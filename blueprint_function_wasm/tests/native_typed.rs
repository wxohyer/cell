#![cfg(all(not(target_arch = "wasm32"), feature = "native-backend"))]
use cell_blueprint_function_wasm::{ModuleEntry, ModuleSection, ValidatedModule, native::*};
#[allow(dead_code)]
#[path = "support/native_faults.rs"]
mod faults;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
fn module(fault: faults::Fault) -> Arc<ValidatedModule> {
    let bytes = faults::build(fault);
    let original = ValidatedModule::validate(bytes.clone().into()).unwrap();
    let mut section = original.section().clone();
    section.profile = "cell.typed.v1".into();
    let canonical = section.canonical_bytes().unwrap();
    let mut module = wasm_encoder::Module::new();
    for payload in wasmparser::Parser::new(0).parse_all(&bytes) {
        let payload = payload.unwrap();
        if let Some((id, range)) = payload.as_section() {
            if let wasmparser::Payload::CustomSection(c) = &payload {
                if c.name() == "cell.blueprint.functions.v1" {
                    module.section(&wasm_encoder::CustomSection {
                        name: "cell.blueprint.functions.v1".into(),
                        data: canonical.clone().into(),
                    });
                    continue;
                }
            }
            module.section(&wasm_encoder::RawSection {
                id,
                data: &bytes[range.start as usize..range.end as usize],
            });
        }
    }
    Arc::new(ValidatedModule::validate(module.finish().into()).unwrap())
}
fn request(module: &ValidatedModule) -> Vec<u8> {
    cell_blueprint_function::typed::wire::encode_request(
        &module.section().library,
        &module.section().library.functions[0],
        Default::default(),
        Default::default(),
    )
    .unwrap()
}
fn wait(task: &NativeTypedTask) -> Result<NativeTypedOutput, NativeError> {
    let start = Instant::now();
    loop {
        if let Some(result) = task.try_recv() {
            assert!(task.try_recv().is_none());
            assert!(task.is_finished());
            assert!(
                !task.is_running(),
                "terminal typed receipt follows actual Store exit"
            );
            return result;
        }
        assert!(start.elapsed() < Duration::from_secs(15));
        std::thread::sleep(Duration::from_millis(1));
    }
}
#[test]
fn typed_abi_faults_fresh_store_and_profile_gate() {
    let backend = NativeBackend::new().unwrap();
    let valid = module(faults::Fault::FreshState);
    assert!(backend.submit(valid.clone(), 0, request(&valid)).is_err());
    for _ in 0..2 {
        let output = wait(
            &backend
                .submit_typed(valid.clone(), 0, request(&valid))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            output.outputs().values()["result"],
            cell_blueprint_function::typed::DataValue::Number(1.0)
        );
        assert_eq!(output.module_digest(), valid.digest());
    }
    for (fault, kind) in [
        (faults::Fault::PartialTuple, NativeErrorKind::Wire),
        (faults::Fault::DuplicateKey, NativeErrorKind::Wire),
        (faults::Fault::ResponseOverlap, NativeErrorKind::Abi),
        (faults::Fault::UndeclaredError, NativeErrorKind::Wire),
        (faults::Fault::WrongStatus, NativeErrorKind::Abi),
    ] {
        let m = module(fault);
        assert_eq!(
            wait(&backend.submit_typed(m.clone(), 0, request(&m)).unwrap())
                .unwrap_err()
                .kind,
            kind
        );
    }
    let scalar =
        Arc::new(ValidatedModule::validate(faults::build(faults::Fault::None).into()).unwrap());
    assert!(
        backend
            .submit_typed(scalar.clone(), 0, request(&scalar))
            .is_err()
    );
    let mut huge = Vec::with_capacity(64 * 1024 * 1024);
    huge.extend_from_slice(&request(&valid));
    assert!(
        matches!(backend.submit_typed(valid,0,huge),Err(error) if error.kind==NativeErrorKind::Budget)
    );
}
#[test]
fn typed_staging_is_held_until_output_drop_and_cancel_waits_for_retirement() {
    let backend = NativeBackend::new().unwrap();
    let m = module(faults::Fault::None);
    let held = wait(&backend.submit_typed(m.clone(), 0, request(&m)).unwrap()).unwrap();
    assert_eq!(
        wait(&backend.submit_typed(m.clone(), 0, request(&m)).unwrap())
            .unwrap_err()
            .kind,
        NativeErrorKind::Budget
    );
    drop(held);
    drop(wait(&backend.submit_typed(m.clone(), 0, request(&m)).unwrap()).unwrap());
    let looping = module(faults::Fault::InvokeLoop);
    let task = backend
        .submit_typed(looping.clone(), 0, request(&looping))
        .unwrap();
    let start = Instant::now();
    while !task.is_running() && !task.is_finished() {
        assert!(start.elapsed() < Duration::from_secs(15));
        std::thread::yield_now();
    }
    task.cancel();
    assert!(matches!(
        wait(&task).unwrap_err().kind,
        NativeErrorKind::Cancelled | NativeErrorKind::Fuel
    ));
    let after = backend.submit_typed(m.clone(), 0, request(&m)).unwrap();
    drop(backend);
    let result = wait(&after);
    if let Err(error) = result {
        assert_eq!(error.kind, NativeErrorKind::Cancelled);
    }
}

struct Lease(std::sync::Arc<std::sync::atomic::AtomicUsize>);
impl Drop for Lease {
    fn drop(&mut self) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}
#[test]
fn typed_caller_peak_lease_is_kept_through_actual_exit_and_output_drop() {
    let backend = NativeBackend::new().unwrap();
    let m = module(faults::Fault::None);
    let drops = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let output = wait(
        &backend
            .submit_typed_leased(m.clone(), 0, request(&m), Box::new(Lease(drops.clone())))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(drops.load(std::sync::atomic::Ordering::SeqCst), 0);
    drop(output);
    assert_eq!(drops.load(std::sync::atomic::Ordering::SeqCst), 1);
    let looping = module(faults::Fault::InvokeLoop);
    let task = backend
        .submit_typed_leased(
            looping.clone(),
            0,
            request(&looping),
            Box::new(Lease(drops.clone())),
        )
        .unwrap();
    let start = Instant::now();
    while !task.is_running() && !task.is_finished() {
        assert!(start.elapsed() < Duration::from_secs(15));
        std::thread::yield_now();
    }
    task.cancel();
    let _ = wait(&task);
    assert_eq!(
        drops.load(std::sync::atomic::Ordering::SeqCst),
        2,
        "terminal receipt follows actual job and lease retirement"
    );
    let mut request = request(&m);
    request.push(0);
    assert!(
        backend
            .submit_typed_leased(m, 0, request, Box::new(Lease(drops.clone())))
            .is_err()
    );
    assert_eq!(drops.load(std::sync::atomic::Ordering::SeqCst), 3);
}
