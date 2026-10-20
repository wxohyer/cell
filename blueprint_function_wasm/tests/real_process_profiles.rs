#![cfg(all(unix, not(target_arch = "wasm32"), feature = "native-process-profiles"))]
//! Actual dedicated helper, frozen same-byte native reference, no Cargo at runtime.
use cell_blueprint_function::{CallArguments, NodeErrorKind, wire};
use cell_blueprint_function_wasm::{
    ModuleEntry, ModuleSection, ValidatedModule, native::*, process::*, real_profiles::*,
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::Read,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
#[path = "support/buffer_faults.rs"]
mod buffer_faults;
#[allow(dead_code)]
#[path = "support/native_faults.rs"]
mod faults;

fn backend() -> ProcessBackend {
    let path = std::path::PathBuf::from(env!("CARGO_BIN_EXE_cell-function-runner"));
    let mut hash = Sha256::new();
    let mut file = std::fs::File::open(&path).unwrap();
    let mut chunk = [0; 32768];
    loop {
        let n = file.read(&mut chunk).unwrap();
        if n == 0 {
            break;
        }
        hash.update(&chunk[..n]);
    }
    ProcessBackend::new(Supervisor::new(
        HelperPlan::new(path, hash.finalize().into(), vec![]).unwrap(),
    ))
}
struct Credit(Arc<AtomicUsize>);
impl Drop for Credit {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }
}
fn submit(
    backend: &ProcessBackend,
    module: Arc<ValidatedModule>,
    request: Vec<u8>,
    inputs: BTreeMap<u32, Vec<u8>>,
) -> (ProcessCall, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let exec = Arc::new(AtomicUsize::new(0));
    let output = Arc::new(AtomicUsize::new(0));
    let call = backend
        .submit(
            Admission::begin(),
            [9; 16],
            module,
            0,
            [4; 32],
            [5; 48],
            request,
            inputs,
            Box::new(Credit(exec.clone())),
            Box::new(Credit(output.clone())),
        )
        .unwrap();
    (call, exec, output)
}
fn wait(call: &ProcessCall) -> Result<ValidatedProcessOutput, ProcessError> {
    let at = Instant::now();
    let mut phases = Vec::new();
    loop {
        let phase = call.phase();
        if phases.last().is_none_or(|(_, previous)| *previous != phase) {
            phases.push((at.elapsed(), phase));
        }
        if let Some(result) = call.try_recv() {
            assert!(call.try_recv().is_none());
            if result.is_err() {
                eprintln!("process phases: {phases:?}");
            }
            return result;
        }
        assert!(
            at.elapsed() < Duration::from_secs(18),
            "parent failed to reap in bounded time"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}
fn scalar(fault: faults::Fault) -> Arc<ValidatedModule> {
    Arc::new(ValidatedModule::validate(faults::build(fault).into()).unwrap())
}
fn typed(fault: faults::Fault) -> Arc<ValidatedModule> {
    let original = scalar(fault);
    let mut section = original.section().clone();
    section.profile = "cell.typed.v1".into();
    let canonical = section.canonical_bytes().unwrap();
    let mut module = wasm_encoder::Module::new();
    for payload in wasmparser::Parser::new(0).parse_all(original.bytes().as_ref()) {
        let payload = payload.unwrap();
        if let Some((id, range)) = payload.as_section() {
            if let wasmparser::Payload::CustomSection(c) = &payload {
                if c.name() == "cell.blueprint.functions.v1" {
                    module.section(&wasm_encoder::CustomSection {
                        name: c.name().into(),
                        data: canonical.clone().into(),
                    });
                    continue;
                }
            }
            let start = usize::try_from(range.start).unwrap();
            let end = usize::try_from(range.end).unwrap();
            module.section(&wasm_encoder::RawSection {
                id,
                data: &original.bytes()[start..end],
            });
        }
    }
    Arc::new(ValidatedModule::validate(module.finish().into()).unwrap())
}
fn request(module: &ValidatedModule) -> Vec<u8> {
    let spec = &module.section().library.functions[0];
    match module.section().profile.as_str() {
        "cell.scalar.v1" => {
            wire::encode_request(spec, &CallArguments::default(), Default::default()).unwrap()
        }
        "cell.typed.v1" => cell_blueprint_function::typed::wire::encode_request(
            &module.section().library,
            spec,
            Default::default(),
            Default::default(),
        )
        .unwrap(),
        _ => cell_blueprint_function::buffer::HostCall::prepare(
            spec,
            Default::default(),
            Default::default(),
        )
        .unwrap()
        .control()
        .to_vec(),
    }
}
#[test]
fn real_scalar_and_typed_same_bytes_success_business_and_faults() {
    let backend = backend();
    let reference = NativeBackend::new().unwrap();
    for typed_profile in [false, true] {
        for fault in [
            faults::Fault::None,
            faults::Fault::Business,
            faults::Fault::BadVersion,
            faults::Fault::ResponseOverlap,
            faults::Fault::UndeclaredError,
            faults::Fault::InvokeLoop,
        ] {
            let module = if typed_profile {
                typed(fault)
            } else {
                scalar(fault)
            };
            let input = request(&module);
            let (call, exec, out) =
                submit(&backend, module.clone(), input.clone(), Default::default());
            let result = wait(&call);
            assert_eq!(
                exec.load(Ordering::Acquire),
                1,
                "execution refunds only at actual wait"
            );
            match fault {
                faults::Fault::None => {
                    let candidate = result.unwrap();
                    if typed_profile {
                        let task = reference.submit_typed(module, 0, input).unwrap();
                        let expected = loop {
                            if let Some(v) = task.try_recv() {
                                break v.unwrap();
                            }
                            std::thread::sleep(Duration::from_millis(1));
                        };
                        assert_eq!(&candidate.payloads()[&1], expected.wire());
                        assert!(matches!(candidate.outcome(), CheckedOutcome::Typed(_)));
                    } else {
                        let task = reference.submit(module, 0, input).unwrap();
                        let expected = loop {
                            if let Some(v) = task.try_recv() {
                                break v.unwrap();
                            }
                            std::thread::sleep(Duration::from_millis(1));
                        };
                        assert_eq!(candidate.control(), expected.wire);
                        assert!(matches!(candidate.outcome(), CheckedOutcome::Scalar(_)));
                    }
                    assert_eq!(out.load(Ordering::Acquire), 0);
                    // Holding the exited candidate models FIFO retry: no re-execution.
                    assert!(call.try_recv().is_none());
                    assert!(candidate.pid() > 0);
                    drop(candidate);
                    assert_eq!(out.load(Ordering::Acquire), 1);
                }
                faults::Fault::Business => {
                    let candidate = result.unwrap();
                    match candidate.outcome() {
                        CheckedOutcome::Business(e) => {
                            assert_eq!(e.kind(), NodeErrorKind::Business)
                        }
                        _ => panic!("declared Business lost"),
                    }
                    assert!(candidate.payloads().is_empty());
                    assert!(candidate.control().len() > 2);
                    drop(candidate);
                    assert_eq!(out.load(Ordering::Acquire), 1);
                }
                faults::Fault::InvokeLoop => assert!(matches!(
                    result.err().unwrap().kind,
                    ErrorKind::Budget | ErrorKind::Timeout
                )),
                _ => assert_eq!(result.err().unwrap().kind, ErrorKind::Protocol),
            }
        }
    }
}
#[test]
fn real_buffer_same_bytes_and_bounded_faults() {
    let backend = backend();
    let reference = NativeBackend::new().unwrap();
    for mode in ["ok", "bytes_ok", "negative", "fuel"] {
        let module = buffer_faults::module(mode);
        let (input, inputs) = if mode == "bytes_ok" {
            use cell_blueprint_function::buffer::{CallArguments, HostCall, InputValue};
            let host = HostCall::prepare(
                &module.section().library.functions[0],
                CallArguments {
                    inputs: BTreeMap::from([("input".into(), InputValue::Bytes(vec![7; 3]))]),
                    parameters: Default::default(),
                },
                Default::default(),
            )
            .unwrap();
            // A sparse transport slot must remain 7 across the child boundary.
            let control = String::from_utf8(host.control().to_vec())
                .unwrap()
                .replace("\"slot\":1", "\"slot\":7")
                .into_bytes();
            (control, BTreeMap::from([(7, vec![7; 3])]))
        } else {
            (request(&module), BTreeMap::new())
        };
        let (call, exec, out) = submit(&backend, module.clone(), input.clone(), inputs.clone());
        let result = wait(&call);
        assert_eq!(exec.load(Ordering::Acquire), 1);
        if matches!(mode, "ok" | "bytes_ok") {
            let candidate = result.unwrap();
            let host = cell_blueprint_function::buffer::HostCall::from_wire(
                &module.section().library.functions[0],
                &input,
                inputs,
                Default::default(),
            )
            .unwrap();
            let task = reference
                .submit_buffer(module, 0, host, Box::new(()), Box::new(()))
                .unwrap();
            let expected = loop {
                if let Some(v) = task.try_recv() {
                    break v.unwrap();
                }
                std::thread::sleep(Duration::from_millis(1));
            };
            assert_eq!(candidate.control(), expected.control());
            if mode == "bytes_ok" {
                assert_eq!(
                    candidate.payloads()[&1],
                    expected.outputs().buffers["result"]
                );
            }
            assert!(matches!(candidate.outcome(), CheckedOutcome::Buffer(_)));
            assert_eq!(out.load(Ordering::Acquire), 0);
            drop(candidate);
        } else {
            assert!(matches!(
                result.err().unwrap().kind,
                ErrorKind::Protocol | ErrorKind::Budget | ErrorKind::Timeout
            ));
        }
        assert_eq!(out.load(Ordering::Acquire), 1);
    }
}
#[test]
fn real_helper_cancel_late_delivery_reaps_before_refund() {
    let backend = backend();
    for make in [scalar as fn(faults::Fault) -> Arc<ValidatedModule>, typed] {
        let module = make(faults::Fault::InvokeLoop);
        let (call, exec, out) = submit(
            &backend,
            module.clone(),
            request(&module),
            Default::default(),
        );
        call.cancel();
        assert_eq!(wait(&call).err().unwrap().kind, ErrorKind::Cancelled);
        assert_eq!(exec.load(Ordering::Acquire), 1);
        assert_eq!(out.load(Ordering::Acquire), 1);
        assert!(call.try_recv().is_none());
        assert!(
            backend.drain_state().is_settled(),
            "actual helper reap and both original guards retired"
        );
    }
}

fn buffer_business() -> Arc<ValidatedModule> {
    use wasm_encoder::*;
    let original = buffer_faults::module("ok");
    let mut section = original.section().clone();
    section.library.functions[0]
        .errors
        .push(cell_blueprint_function::CallableErrorSpec {
            code: "org.example.math.refused".into(),
            name: "Refused".into(),
            description: String::new(),
            retryable: false,
        });
    section.entries[0].contract_digest =
        cell_blueprint_function::contract_digest(&section.library, "lerp").unwrap();
    let response=br#"{"wire_version":1,"error":{"code":"org.example.math.refused","message":"declared buffer failure"}}"#;
    let mut module = Module::new();
    let mut types = TypeSection::new();
    for count in 0..=4 {
        types
            .ty()
            .function(vec![ValType::I32; count], [ValType::I32]);
    }
    module.section(&types);
    let mut imports = ImportSection::new();
    for (name, count) in cell_blueprint_function_wasm::profile::BUFFER_IMPORTS {
        imports.import("cell.buffer.v1", name, EntityType::Function(count as u32));
    }
    module.section(&imports);
    let mut functions = FunctionSection::new();
    functions.function(0).function(1);
    module.section(&functions);
    let mut memories = MemorySection::new();
    memories.memory(MemoryType {
        minimum: 1,
        maximum: Some(2),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    module.section(&memories);
    let mut exports = ExportSection::new();
    exports
        .export("memory", ExportKind::Memory, 0)
        .export("cell_buffer_abi_version", ExportKind::Func, 8)
        .export("cell_buffer_invoke", ExportKind::Func, 9);
    module.section(&exports);
    let mut code = CodeSection::new();
    let mut version = Function::new([]);
    version
        .instruction(&Instruction::I32Const(1))
        .instruction(&Instruction::End);
    code.function(&version);
    let mut invoke = Function::new([]);
    invoke
        .instruction(&Instruction::I32Const(1))
        .instruction(&Instruction::I32Const(128))
        .instruction(&Instruction::I32Const(response.len() as i32))
        .instruction(&Instruction::Call(7))
        .instruction(&Instruction::Drop)
        .instruction(&Instruction::I32Const(1))
        .instruction(&Instruction::End);
    code.function(&invoke);
    module.section(&code);
    let mut data = DataSection::new();
    data.active(0, &ConstExpr::i32_const(128), response.iter().copied());
    module.section(&data);
    module.section(&CustomSection {
        name: "cell.blueprint.functions.v1".into(),
        data: section.canonical_bytes().unwrap().into(),
    });
    Arc::new(ValidatedModule::validate(module.finish().into()).unwrap())
}
#[test]
fn real_buffer_declared_business_stays_full_wire_and_parent_revalidates() {
    let backend = backend();
    let module = buffer_business();
    let (call, exec, out) = submit(
        &backend,
        module.clone(),
        request(&module),
        Default::default(),
    );
    let candidate = wait(&call).unwrap();
    assert!(matches!(candidate.outcome(), CheckedOutcome::Business(_)));
    assert!(candidate.control().len() > 64);
    assert!(candidate.payloads().is_empty());
    assert_eq!(exec.load(Ordering::Acquire), 1);
    assert_eq!(out.load(Ordering::Acquire), 0);
    drop(candidate);
    assert_eq!(out.load(Ordering::Acquire), 1);
}

fn signal_child(call: &ProcessCall, signal: &str) {
    let at = Instant::now();
    loop {
        if let Some(pid) = call.pid() {
            assert!(
                std::process::Command::new("/bin/kill")
                    .arg(signal)
                    .arg(pid.to_string())
                    .status()
                    .unwrap()
                    .success()
            );
            return;
        }
        assert!(at.elapsed() < Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(1));
    }
}
#[test]
fn real_three_profile_child_crash_and_cancel_have_one_reaped_terminal() {
    let backend = backend();
    for module in [
        scalar(faults::Fault::InvokeLoop),
        typed(faults::Fault::InvokeLoop),
        buffer_faults::module("fuel"),
    ] {
        for crash in [false, true] {
            let (call, exec, out) = submit(
                &backend,
                module.clone(),
                request(&module),
                Default::default(),
            );
            if crash {
                signal_child(&call, "-KILL");
            } else {
                call.cancel();
            }
            let failure = wait(&call).err().unwrap();
            if crash {
                assert!(matches!(
                    failure.kind,
                    ErrorKind::Crash | ErrorKind::Io | ErrorKind::Protocol
                ));
            } else {
                assert_eq!(failure.kind, ErrorKind::Cancelled);
            }
            assert_eq!(exec.load(Ordering::Acquire), 1);
            assert_eq!(out.load(Ordering::Acquire), 1);
            assert!(call.try_recv().is_none());
        }
    }
}
#[test]
fn real_three_profile_stopped_helper_hits_parent_deadline_then_reaps() {
    let backend = backend();
    for module in [
        scalar(faults::Fault::InvokeLoop),
        typed(faults::Fault::InvokeLoop),
        buffer_faults::module("fuel"),
    ] {
        let (call, exec, out) = submit(
            &backend,
            module.clone(),
            request(&module),
            Default::default(),
        );
        signal_child(&call, "-STOP");
        assert_eq!(
            exec.load(Ordering::Acquire),
            0,
            "stopped process still owns execution credit"
        );
        assert_eq!(wait(&call).err().unwrap().kind, ErrorKind::Timeout);
        assert_eq!(exec.load(Ordering::Acquire), 1);
        assert_eq!(out.load(Ordering::Acquire), 1);
    }
}

#[test]
fn real_typed_near_one_mib_both_directions_is_chunked_raw_wire() {
    use cell_blueprint_function::{
        ScalarType,
        typed::{CallArguments, DataValue},
    };
    use wasm_encoder::{
        CodeSection, ConstExpr, CustomSection, DataSection, ExportKind, ExportSection, Function,
        FunctionSection, GlobalSection, GlobalType, Instruction, MemArg, MemorySection, MemoryType,
        Module, TypeSection, ValType,
    };
    let original = typed(faults::Fault::None);
    let mut section = original.section().clone();
    let input = section.library.functions[0].inputs[0].clone();
    let output = section.library.functions[0].outputs[0].clone();
    let function = &mut section.library.functions[0];
    function.inputs.clear();
    function.outputs.clear();
    let mut arguments = CallArguments::default();
    let mut values = serde_json::Map::new();
    for i in 0..30 {
        let key = format!("input{i}");
        let mut field = input.clone();
        field.key = key.clone();
        field.name = key.clone();
        field.value_type = ScalarType::String;
        field.default = None;
        function.inputs.push(field);
        arguments
            .inputs
            .insert(key, DataValue::String("i".repeat(32768)));
        let key = format!("output{i}");
        let mut field = output.clone();
        field.key = key.clone();
        field.name = key.clone();
        field.value_type = ScalarType::String;
        function.outputs.push(field);
        values.insert(
            key,
            serde_json::json!({"kind":"string","value":"o".repeat(32768)}),
        );
    }
    section.entries[0].contract_digest =
        cell_blueprint_function::contract_digest(&section.library, "lerp").unwrap();
    let request = cell_blueprint_function::typed::wire::encode_request(
        &section.library,
        &section.library.functions[0],
        arguments,
        Default::default(),
    )
    .unwrap()
    .into_boxed_slice()
    .into_vec();
    let response =
        serde_json::to_vec(&serde_json::json!({"wire_version":1,"outputs":values})).unwrap();
    assert!(request.len() > 900_000 && response.len() > 900_000);
    assert!(request.capacity() <= 1024 * 1024 && response.len() <= 1024 * 1024);
    let mut module = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([], [ValType::I32]);
    types.ty().function([ValType::I32], [ValType::I32]);
    types.ty().function([ValType::I32; 4], [ValType::I32]);
    module.section(&types);
    let mut functions = FunctionSection::new();
    functions.function(0).function(1).function(2);
    module.section(&functions);
    let mut memories = MemorySection::new();
    memories.memory(MemoryType {
        minimum: 32,
        maximum: Some(32),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    module.section(&memories);
    let mut globals = GlobalSection::new();
    globals.global(
        GlobalType {
            val_type: ValType::I32,
            mutable: true,
            shared: false,
        },
        &ConstExpr::i32_const(64),
    );
    module.section(&globals);
    let mut exports = ExportSection::new();
    exports
        .export("memory", ExportKind::Memory, 0)
        .export("cell_abi_version", ExportKind::Func, 0)
        .export("cell_alloc", ExportKind::Func, 1)
        .export("cell_invoke", ExportKind::Func, 2);
    module.section(&exports);
    let mut code = CodeSection::new();
    let mut version = Function::new([]);
    version
        .instruction(&Instruction::I32Const(1))
        .instruction(&Instruction::End);
    code.function(&version);
    let mut alloc = Function::new([(1, ValType::I32)]);
    alloc
        .instruction(&Instruction::GlobalGet(0))
        .instruction(&Instruction::LocalTee(1))
        .instruction(&Instruction::LocalGet(0))
        .instruction(&Instruction::I32Add)
        .instruction(&Instruction::GlobalSet(0))
        .instruction(&Instruction::LocalGet(1))
        .instruction(&Instruction::End);
    code.function(&alloc);
    let mut invoke = Function::new([]);
    let mem = MemArg {
        offset: 0,
        align: 2,
        memory_index: 0,
    };
    invoke
        .instruction(&Instruction::LocalGet(3))
        .instruction(&Instruction::I32Const(1_048_576))
        .instruction(&Instruction::I32Store(mem))
        .instruction(&Instruction::LocalGet(3))
        .instruction(&Instruction::I32Const(response.len() as i32))
        .instruction(&Instruction::I32Store(MemArg { offset: 4, ..mem }))
        .instruction(&Instruction::I32Const(0))
        .instruction(&Instruction::End);
    code.function(&invoke);
    module.section(&code);
    let mut data = DataSection::new();
    data.active(
        0,
        &ConstExpr::i32_const(1_048_576),
        response.iter().copied(),
    );
    module.section(&data);
    module.section(&CustomSection {
        name: "cell.blueprint.functions.v1".into(),
        data: section.canonical_bytes().unwrap().into(),
    });
    let module = Arc::new(ValidatedModule::validate(module.finish().into()).unwrap());
    let (call, exec, out) = submit(&backend(), module, request, Default::default());
    let candidate = wait(&call).unwrap();
    assert!(candidate.control().is_empty());
    assert_eq!(candidate.payloads()[&1], response);
    assert!(matches!(candidate.outcome(), CheckedOutcome::Typed(_)));
    assert_eq!(exec.load(Ordering::Acquire), 1);
    assert_eq!(out.load(Ordering::Acquire), 0);
    drop(candidate);
    assert_eq!(out.load(Ordering::Acquire), 1);
}

#[test]
fn real_buffer_sixteen_mib_sparse_inputs_preserve_slot_identity() {
    let original = buffer_faults::module("bytes_ok");
    let mut section = original.section().clone();
    let mut second = section.library.functions[0].inputs[0].clone();
    second.key = "second".into();
    second.name = "Second".into();
    section.library.functions[0].inputs.push(second);
    section.entries[0].contract_digest =
        cell_blueprint_function::contract_digest(&section.library, "lerp").unwrap();
    let canonical = section.canonical_bytes().unwrap();
    let mut module = wasm_encoder::Module::new();
    for payload in wasmparser::Parser::new(0).parse_all(original.bytes().as_ref()) {
        let payload = payload.unwrap();
        if let Some((id, range)) = payload.as_section() {
            if let wasmparser::Payload::CustomSection(c) = &payload {
                if c.name() == "cell.blueprint.functions.v1" {
                    module.section(&wasm_encoder::CustomSection {
                        name: c.name().into(),
                        data: canonical.clone().into(),
                    });
                    continue;
                }
            }
            let start = usize::try_from(range.start).unwrap();
            let end = usize::try_from(range.end).unwrap();
            module.section(&wasm_encoder::RawSection {
                id,
                data: &original.bytes()[start..end],
            });
        }
    }
    let module = Arc::new(ValidatedModule::validate(module.finish().into()).unwrap());
    let control=br#"{"wire_version":1,"inputs":{"input":{"kind":"bytes","slot":7,"length":8388608},"second":{"kind":"bytes","slot":251,"length":8388608}},"parameters":{}}"#.to_vec();
    let inputs = BTreeMap::from([
        (7, vec![1; 8 * 1024 * 1024]),
        (251, vec![2; 8 * 1024 * 1024]),
    ]);
    let (call, exec, out) = submit(&backend(), module, control, inputs);
    let candidate = wait(&call).unwrap();
    assert_eq!(candidate.payloads()[&1], b"abc");
    assert!(matches!(candidate.outcome(), CheckedOutcome::Buffer(_)));
    assert_eq!(exec.load(Ordering::Acquire), 1);
    assert_eq!(out.load(Ordering::Acquire), 0);
    drop(candidate);
    assert_eq!(out.load(Ordering::Acquire), 1);
}

#[test]
fn actual_helper_completion_notifies_once_after_reap_even_with_late_waker() {
    for late in [false, true] {
        let backend = backend();
        let module = scalar(faults::Fault::None);
        let (call, execution, output) =
            submit(&backend, module.clone(), request(&module), BTreeMap::new());
        let count = Arc::new(AtomicUsize::new(0));
        let changed = count.clone();
        let exec_at_notification = execution.clone();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            assert_eq!(
                exec_at_notification.load(Ordering::Acquire),
                1,
                "wake must follow actual reap/input retirement"
            );
            changed.fetch_add(1, Ordering::AcqRel);
        });
        if !late {
            call.set_completion_waker(Some(wake.clone()));
        }
        let end = Instant::now() + Duration::from_secs(18);
        while call.phase() != Phase::Deliverable {
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(2));
        }
        if late {
            call.set_completion_waker(Some(wake));
        }
        while count.load(Ordering::Acquire) == 0 {
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(1));
        }
        let result = wait(&call).unwrap();
        assert_eq!(count.load(Ordering::Acquire), 1);
        assert_eq!(output.load(Ordering::Acquire), 0);
        assert_eq!(backend.drain_state().active_jobs, 0);
        assert_eq!(backend.drain_state().owned_credits, 1);
        assert!(!backend.drain_state().is_settled());
        drop(result);
        assert!(backend.drain_state().is_settled());
        assert_eq!(output.load(Ordering::Acquire), 1);
    }
}

#[test]
fn original_small_buffer_contract_rejects_guest_capacity_before_allocation() {
    use cell_blueprint_function::buffer::{BufferLimits, CallArguments, HostCall, InputValue};
    let module = buffer_faults::module("bytes_small_capacity");
    let spec = &module.section().library.functions[0];
    let make_host = || {
        HostCall::prepare(
            spec,
            CallArguments {
                inputs: BTreeMap::from([("input".into(), InputValue::Bytes(vec![7]))]),
                parameters: Default::default(),
            },
            BufferLimits {
                output_bytes: 2,
                ..Default::default()
            },
        )
        .unwrap()
    };
    // The exact HostCall primitive used inside the real helper refuses before reserve.
    let mut host = make_host();
    assert!(host.create_output(3).is_err());
    assert_eq!(host.observation().2, 0);
    let host = make_host();
    let (call, execution, output) = submit(
        &backend(),
        module.clone(),
        host.control().to_vec(),
        host.inputs().clone(),
    );
    assert_eq!(wait(&call).err().unwrap().kind, ErrorKind::Budget);
    assert_eq!(execution.load(Ordering::Acquire), 1);
    assert_eq!(output.load(Ordering::Acquire), 1);
}
