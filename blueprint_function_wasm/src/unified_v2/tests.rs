use super::*;
use cell_blueprint_function::node_v2::{
    ExecutionMode, FrameLimits, FrameValue, NodeCallOutcome, PortDescriptor, PortValueKind,
    UNIFIED_NODE_V2_ABI_VERSION, encode_response_frame,
};
use wasm_encoder::{
    CodeSection, CustomSection, ExportKind, ExportSection, Function, FunctionSection,
    ImportSection, Instruction, MemorySection, MemoryType, Module, TypeSection, ValType,
};

fn sample_manifest(capabilities: Vec<Capability>) -> NodeModuleManifestV2 {
    NodeModuleManifestV2 {
        profile: UNIFIED_NODE_V2_PROFILE.into(),
        capabilities,
        nodes: vec![NodeContractV2 {
            id: "com.acme.echo_ok".into(),
            category: "Test".into(),
            mode: ExecutionMode::SyncPure,
            capabilities: vec![],
            inputs: vec![PortDescriptor {
                name: "x".into(),
                kind: PortValueKind::Int,
            }],
            outputs: vec![PortDescriptor {
                name: "result".into(),
                kind: PortValueKind::Int,
            }],
            error_codes: vec![],
        }],
    }
}

fn build_minimal_v2_wasm(
    manifest: &NodeModuleManifestV2,
    extra_import_module: Option<&str>,
    canned_response: &[u8],
    abi_version: i32,
) -> Vec<u8> {
    let mut module = minimal_module(extra_import_module, canned_response, abi_version);
    let manifest_bytes = serde_json::to_vec(manifest).unwrap();
    module.section(&CustomSection {
        name: std::borrow::Cow::Borrowed(NODE_V2_SECTION_NAME),
        data: std::borrow::Cow::Owned(manifest_bytes),
    });

    module.finish()
}

fn minimal_module(
    extra_import_module: Option<&str>,
    canned_response: &[u8],
    abi_version: i32,
) -> Module {
    module_with_tables(extra_import_module, canned_response, abi_version, &[])
}

fn module_with_tables(
    extra_import_module: Option<&str>,
    canned_response: &[u8],
    abi_version: i32,
    maxima: &[Option<u64>],
) -> Module {
    let mut module = Module::new();

    let mut types = TypeSection::new();
    types.ty().function([], [ValType::I32]); // 0: abi_version
    types.ty().function([ValType::I32], [ValType::I32]); // 1: alloc
    types.ty().function(
        [ValType::I32, ValType::I32, ValType::I32, ValType::I32],
        [ValType::I32],
    ); // 2: invoke
    module.section(&types);

    let import_count = if let Some(mod_name) = extra_import_module {
        let mut imports = ImportSection::new();
        imports.import(mod_name, "read", wasm_encoder::EntityType::Function(2));
        module.section(&imports);
        1u32
    } else {
        0u32
    };

    let mut funcs = FunctionSection::new();
    funcs.function(0);
    funcs.function(1);
    funcs.function(2);
    module.section(&funcs);

    if !maxima.is_empty() {
        let mut tables = wasm_encoder::TableSection::new();
        for &maximum in maxima {
            tables.table(wasm_encoder::TableType {
                element_type: wasm_encoder::RefType::FUNCREF,
                table64: false,
                minimum: 0,
                maximum,
                shared: false,
            });
        }
        module.section(&tables);
    }
    let mut memories = MemorySection::new();
    memories.memory(MemoryType {
        minimum: 1,
        maximum: Some(4),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    module.section(&memories);

    let mut exports = ExportSection::new();
    exports.export("memory", ExportKind::Memory, 0);
    exports.export("cell_node_v2_abi_version", ExportKind::Func, import_count);
    exports.export("cell_node_v2_alloc", ExportKind::Func, import_count + 1);
    exports.export("cell_node_v2_invoke", ExportKind::Func, import_count + 2);
    module.section(&exports);

    let mut code = CodeSection::new();
    // The static manifest does not execute the ABI version export.
    let mut f0 = Function::new([]);
    f0.instruction(&Instruction::I32Const(abi_version));
    f0.instruction(&Instruction::End);
    code.function(&f0);

    // alloc(len) -> bump pointer stored at linear memory address 0 (starts at 1024)
    let mut f1 = Function::new([(1, ValType::I32)]);
    f1.instruction(&Instruction::I32Const(0));
    f1.instruction(&Instruction::I32Load(wasm_encoder::MemArg {
        offset: 0,
        align: 2,
        memory_index: 0,
    }));
    f1.instruction(&Instruction::LocalTee(1));
    f1.instruction(&Instruction::I32Eqz);
    f1.instruction(&Instruction::If(wasm_encoder::BlockType::Empty));
    f1.instruction(&Instruction::I32Const(1024));
    f1.instruction(&Instruction::LocalSet(1));
    f1.instruction(&Instruction::End);
    f1.instruction(&Instruction::I32Const(0));
    f1.instruction(&Instruction::LocalGet(1));
    f1.instruction(&Instruction::LocalGet(0));
    f1.instruction(&Instruction::I32Add);
    f1.instruction(&Instruction::I32Store(wasm_encoder::MemArg {
        offset: 0,
        align: 2,
        memory_index: 0,
    }));
    f1.instruction(&Instruction::LocalGet(1));
    f1.instruction(&Instruction::End);
    code.function(&f1);

    // invoke(entry, req_ptr, req_len, desc_ptr) -> writes canned response at offset 256
    let mut f2 = Function::new([]);
    for (i, byte) in canned_response.iter().enumerate() {
        f2.instruction(&Instruction::I32Const(256 + i as i32));
        f2.instruction(&Instruction::I32Const(*byte as i32));
        f2.instruction(&Instruction::I32Store8(wasm_encoder::MemArg {
            offset: 0,
            align: 0,
            memory_index: 0,
        }));
    }
    // Write descriptor: [resp_ptr = 256, resp_len]
    f2.instruction(&Instruction::LocalGet(3));
    f2.instruction(&Instruction::I32Const(256));
    f2.instruction(&Instruction::I32Store(wasm_encoder::MemArg {
        offset: 0,
        align: 2,
        memory_index: 0,
    }));
    f2.instruction(&Instruction::LocalGet(3));
    f2.instruction(&Instruction::I32Const(canned_response.len() as i32));
    f2.instruction(&Instruction::I32Store(wasm_encoder::MemArg {
        offset: 4,
        align: 2,
        memory_index: 0,
    }));
    f2.instruction(&Instruction::I32Const(0));
    f2.instruction(&Instruction::End);
    code.function(&f2);

    module.section(&code);

    module
}

#[test]
fn manifest_requires_current_named_fields_at_every_level() {
    let manifest = sample_manifest(vec![]);
    let sealed = seal_node_v2_module(
        &minimal_module(None, &[], UNIFIED_NODE_V2_ABI_VERSION).finish(),
        &manifest,
    )
    .unwrap();
    assert_eq!(sealed.manifest(), &manifest);
    let original = serde_json::to_value(&manifest).unwrap();
    let reject = |value: serde_json::Value| {
        let mut module = minimal_module(None, &[], UNIFIED_NODE_V2_ABI_VERSION);
        module.section(&CustomSection {
            name: NODE_V2_SECTION_NAME.into(),
            data: serde_json::to_vec(&value).unwrap().into(),
        });
        assert_eq!(
            ValidatedNodeV2Module::validate(module.finish().into())
                .unwrap_err()
                .kind,
            ModuleErrorKind::Section
        );
    };
    for path in ["", "/nodes/0", "/nodes/0/inputs/0", "/nodes/0/outputs/0"] {
        let fields = original.pointer(path).unwrap().as_object().unwrap();
        for name in fields.keys() {
            let mut bad = original.clone();
            bad.pointer_mut(path)
                .unwrap()
                .as_object_mut()
                .unwrap()
                .remove(name);
            reject(bad);
        }
        let mut bad = original.clone();
        bad.pointer_mut(path).unwrap()["extra"] = true.into();
        reject(bad);
    }
    let mut positional = original;
    positional["nodes"][0]["inputs"][0] = serde_json::json!(["x", "int"]);
    reject(positional);
}

#[test]
fn duplicate_declarations_are_not_ambiguous() {
    let mut manifest = sample_manifest(vec![Capability::Bytes, Capability::Bytes]);
    assert!(manifest.validate().is_err());
    manifest.capabilities.pop();
    let node = &mut manifest.nodes[0];
    node.inputs.push(node.inputs[0].clone());
    assert!(node.validate().is_err());
    node.inputs.pop();
    node.error_codes = vec!["bad".into(), "bad".into()];
    assert!(node.validate().is_err());
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native-backend"))]
#[test]
fn invocation_checks_arity_types_and_business_errors_against_the_selected_node() {
    use cell_blueprint_function::node_v2::NodeBusinessError;
    let executor = native_executor::UnifiedV2Executor::new().unwrap();
    let mut manifest = sample_manifest(vec![]);
    manifest.nodes[0].error_codes.push("invalid".into());
    let invoke = |inputs: &[FrameValue], result: NodeCallOutcome| {
        let canned = encode_response_frame(&result, FrameLimits::default()).unwrap();
        let wasm = build_minimal_v2_wasm(&manifest, None, &canned, UNIFIED_NODE_V2_ABI_VERSION);
        let module = ValidatedNodeV2Module::validate(wasm.into()).unwrap();
        executor.invoke_host_free(&module, 0, inputs, native_executor::DEFAULT_FUEL)
    };
    let ok = NodeCallOutcome::Ok(vec![FrameValue::Int(1)]);
    assert!(invoke(&[], ok.clone()).is_err());
    assert!(invoke(&[FrameValue::Float(1.0)], ok).is_err());
    let inputs = [FrameValue::Int(1)];
    assert!(invoke(&inputs, NodeCallOutcome::Ok(vec![])).is_err());
    assert!(invoke(&inputs, NodeCallOutcome::Ok(vec![FrameValue::Bool(true)])).is_err());
    let failure = |code| NodeCallOutcome::BusinessError(NodeBusinessError::new(code, "detail"));
    assert!(invoke(&inputs, failure("unlisted")).is_err());
    assert_eq!(
        invoke(&inputs, failure("invalid")).unwrap(),
        failure("invalid")
    );
}

#[test]
fn validator_gates_imports_strictly_by_declared_capabilities() {
    let canned = encode_response_frame(
        &NodeCallOutcome::Ok(vec![FrameValue::Int(99)]),
        FrameLimits::default(),
    )
    .unwrap();

    // Undeclared host import must be rejected.
    let bad = build_minimal_v2_wasm(
        &sample_manifest(vec![]),
        Some("cell.cap.bytes"),
        &canned,
        UNIFIED_NODE_V2_ABI_VERSION,
    );
    assert!(ValidatedNodeV2Module::validate(Arc::from(bad)).is_err());

    // Declaring Bytes capability admits `cell.cap.bytes`.
    let good = build_minimal_v2_wasm(
        &sample_manifest(vec![Capability::Bytes]),
        Some("cell.cap.bytes"),
        &canned,
        UNIFIED_NODE_V2_ABI_VERSION,
    );
    assert!(ValidatedNodeV2Module::validate(Arc::from(good)).is_ok());
}

#[test]
fn admission_checks_host_names_and_both_sides_of_the_abi_before_execution() {
    let valid = build_minimal_v2_wasm(
        &sample_manifest(vec![Capability::Bytes]),
        Some("cell.cap.bytes"),
        &[],
        UNIFIED_NODE_V2_ABI_VERSION,
    );
    // These fixtures use single-byte indices. Each mutation remains valid core Wasm.
    for (symbol, replacement) in [
        ("read", &b"noop"[..]),
        ("read", &b"read\x00\x01"[..]), // host read with the alloc signature
        (
            "cell_node_v2_abi_version",
            &b"cell_node_v2_abi_version\x00\x02"[..],
        ),
        ("cell_node_v2_alloc", &b"cell_node_v2_alloc\x00\x01"[..]),
        ("cell_node_v2_invoke", &b"cell_node_v2_invoke\x00\x02"[..]),
        ("cell_node_v2_invoke", &b"cell_node_v2_invoke\x00\x00"[..]), // re-export host read
    ] {
        let mut bytes = valid.clone();
        let pos = bytes
            .windows(symbol.len())
            .position(|w| w == symbol.as_bytes())
            .unwrap();
        bytes[pos..pos + replacement.len()].copy_from_slice(replacement);
        Validator::new_with_features(scalar_features())
            .validate_all(&bytes)
            .unwrap();
        assert!(
            ValidatedNodeV2Module::validate(bytes.into()).is_err(),
            "{symbol}"
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn cli_seals_and_inspects_without_executing_guest_or_overwriting_output() {
    use std::fs;
    let root = std::env::temp_dir().join(format!(
        "cell-node-pack-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let input = root.join("guest.wasm");
    let manifest = root.join("manifest.json");
    let output = root.join("sealed.wasm");
    let schema = sample_manifest(vec![]);
    fs::write(&input, minimal_module(None, &[], -1).finish()).unwrap();
    fs::write(&manifest, serde_json::to_vec(&schema).unwrap()).unwrap();
    let args = [
        "seal-node".into(),
        input.display().to_string(),
        manifest.display().to_string(),
        output.display().to_string(),
    ];
    let sealed = crate::cli::run(args.clone()).unwrap();
    let inspected = crate::cli::run(["inspect".into(), output.display().to_string()]).unwrap();
    assert_eq!(sealed, inspected);
    let report: serde_json::Value = serde_json::from_str(&sealed).unwrap();
    assert_eq!(report["manifest"], serde_json::to_value(schema).unwrap());
    let bytes = fs::read(&output).unwrap();
    assert_eq!(report["digest"], crate::profile::sha256(&bytes));
    assert!(crate::cli::run(args).is_err());
    assert_eq!(fs::read(&output).unwrap(), bytes);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn sealing_rejects_non_core_inputs_and_competing_cell_sections() {
    let manifest = sample_manifest(vec![]);
    assert!(seal_node_v2_module(b"\0asm\x0d\0\x01\0", &manifest).is_err());
    let mut module = minimal_module(None, &[], UNIFIED_NODE_V2_ABI_VERSION);
    module.section(&CustomSection {
        name: crate::section::SECTION_NAME.into(),
        data: (&b"{}"[..]).into(),
    });
    assert!(seal_node_v2_module(&module.finish(), &manifest).is_err());
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native-backend"))]
#[test]
fn native_executor_rejects_a_v2_guest_reporting_the_v1_abi() {
    let bytes = build_minimal_v2_wasm(&sample_manifest(vec![]), None, &[], 1);
    let validated = ValidatedNodeV2Module::validate(bytes.into()).unwrap();
    let executor = native_executor::UnifiedV2Executor::new().unwrap();
    let error = executor
        .invoke_host_free(
            &validated,
            0,
            &[FrameValue::Int(42)],
            native_executor::DEFAULT_FUEL,
        )
        .unwrap_err();
    assert_eq!(error.0, "expected ABI version 2, got 1");
}

#[test]
fn unified_node_module_cannot_be_used_as_a_v1_callable_module() {
    let bytes = build_minimal_v2_wasm(
        &sample_manifest(vec![]),
        None,
        &[],
        UNIFIED_NODE_V2_ABI_VERSION,
    );
    let validated = ValidatedNodeV2Module::validate(bytes.into()).unwrap();
    assert_eq!(
        crate::ValidatedModule::validate(validated.bytes().clone())
            .unwrap_err()
            .kind,
        ModuleErrorKind::Section
    );
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native-backend"))]
#[test]
fn native_executor_roundtrips_real_wasm_v2_binary_frame() {
    let expected = NodeCallOutcome::Ok(vec![FrameValue::Int(1234)]);
    let canned = encode_response_frame(&expected, FrameLimits::default()).unwrap();
    let bytes = build_minimal_v2_wasm(
        &sample_manifest(vec![]),
        None,
        &canned,
        UNIFIED_NODE_V2_ABI_VERSION,
    );
    let validated = ValidatedNodeV2Module::validate(Arc::from(bytes)).unwrap();

    let executor = native_executor::UnifiedV2Executor::new().unwrap();
    let outcome = executor
        .invoke_host_free(
            &validated,
            0,
            &[FrameValue::Int(42)],
            native_executor::DEFAULT_FUEL,
        )
        .unwrap();
    assert_eq!(outcome, expected);
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native-backend"))]
#[test]
fn native_executor_wires_bound_object_capability_gate_end_to_end() {
    let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    struct RecordingGate {
        calls: std::sync::Arc<std::sync::Mutex<Vec<(String, Vec<FrameValue>)>>>,
    }
    impl CapabilityGate for RecordingGate {
        fn on_bound_object_call(
            &mut self,
            operation: &str,
            args: &[FrameValue],
        ) -> Result<Vec<FrameValue>, String> {
            self.calls
                .lock()
                .unwrap()
                .push((operation.to_owned(), args.to_vec()));
            Ok(vec![])
        }
    }

    let op_name = b"animator.seek";
    let call_args = cell_blueprint_function::node_v2::encode_request_frame(
        &[FrameValue::Float(1.25)],
        FrameLimits::default(),
    )
    .unwrap();
    let expected = NodeCallOutcome::Ok(vec![FrameValue::Bool(true)]);
    let canned = encode_response_frame(&expected, FrameLimits::default()).unwrap();

    let mut module = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([], [ValType::I32]); // 0: abi_version
    types.ty().function([ValType::I32], [ValType::I32]); // 1: alloc
    types.ty().function(
        [ValType::I32, ValType::I32, ValType::I32, ValType::I32],
        [ValType::I32],
    ); // 2: invoke / object.call
    module.section(&types);

    let mut imports = ImportSection::new();
    imports.import(
        "cell.cap.object",
        "call",
        wasm_encoder::EntityType::Function(2),
    );
    module.section(&imports);

    let mut funcs = FunctionSection::new();
    funcs.function(0);
    funcs.function(1);
    funcs.function(2);
    module.section(&funcs);

    let mut memories = MemorySection::new();
    memories.memory(MemoryType {
        minimum: 1,
        maximum: Some(4),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    module.section(&memories);

    let mut exports = ExportSection::new();
    exports.export("memory", ExportKind::Memory, 0);
    exports.export("cell_node_v2_abi_version", ExportKind::Func, 1);
    exports.export("cell_node_v2_alloc", ExportKind::Func, 2);
    exports.export("cell_node_v2_invoke", ExportKind::Func, 3);
    module.section(&exports);

    let mut code = CodeSection::new();
    let mut f0 = Function::new([]);
    f0.instruction(&Instruction::I32Const(UNIFIED_NODE_V2_ABI_VERSION));
    f0.instruction(&Instruction::End);
    code.function(&f0);

    let mut f1 = Function::new([(1, ValType::I32)]);
    f1.instruction(&Instruction::I32Const(0));
    f1.instruction(&Instruction::I32Load(wasm_encoder::MemArg {
        offset: 0,
        align: 2,
        memory_index: 0,
    }));
    f1.instruction(&Instruction::LocalTee(1));
    f1.instruction(&Instruction::I32Eqz);
    f1.instruction(&Instruction::If(wasm_encoder::BlockType::Empty));
    f1.instruction(&Instruction::I32Const(1024));
    f1.instruction(&Instruction::LocalSet(1));
    f1.instruction(&Instruction::End);
    f1.instruction(&Instruction::I32Const(0));
    f1.instruction(&Instruction::LocalGet(1));
    f1.instruction(&Instruction::LocalGet(0));
    f1.instruction(&Instruction::I32Add);
    f1.instruction(&Instruction::I32Store(wasm_encoder::MemArg {
        offset: 0,
        align: 2,
        memory_index: 0,
    }));
    f1.instruction(&Instruction::LocalGet(1));
    f1.instruction(&Instruction::End);
    code.function(&f1);

    let mut f2 = Function::new([]);
    // Write op_name at 64, call_args at 128, canned response at 512
    for (i, b) in op_name.iter().enumerate() {
        f2.instruction(&Instruction::I32Const(64 + i as i32));
        f2.instruction(&Instruction::I32Const(*b as i32));
        f2.instruction(&Instruction::I32Store8(wasm_encoder::MemArg {
            offset: 0,
            align: 0,
            memory_index: 0,
        }));
    }
    for (i, b) in call_args.iter().enumerate() {
        f2.instruction(&Instruction::I32Const(128 + i as i32));
        f2.instruction(&Instruction::I32Const(*b as i32));
        f2.instruction(&Instruction::I32Store8(wasm_encoder::MemArg {
            offset: 0,
            align: 0,
            memory_index: 0,
        }));
    }
    // Call imported `cell.cap.object::call(64, op_len, 128, args_len)` -> func 0
    f2.instruction(&Instruction::I32Const(64));
    f2.instruction(&Instruction::I32Const(op_name.len() as i32));
    f2.instruction(&Instruction::I32Const(128));
    f2.instruction(&Instruction::I32Const(call_args.len() as i32));
    f2.instruction(&Instruction::Call(0));
    f2.instruction(&Instruction::Drop);

    for (i, b) in canned.iter().enumerate() {
        f2.instruction(&Instruction::I32Const(512 + i as i32));
        f2.instruction(&Instruction::I32Const(*b as i32));
        f2.instruction(&Instruction::I32Store8(wasm_encoder::MemArg {
            offset: 0,
            align: 0,
            memory_index: 0,
        }));
    }
    f2.instruction(&Instruction::LocalGet(3));
    f2.instruction(&Instruction::I32Const(512));
    f2.instruction(&Instruction::I32Store(wasm_encoder::MemArg {
        offset: 0,
        align: 2,
        memory_index: 0,
    }));
    f2.instruction(&Instruction::LocalGet(3));
    f2.instruction(&Instruction::I32Const(canned.len() as i32));
    f2.instruction(&Instruction::I32Store(wasm_encoder::MemArg {
        offset: 4,
        align: 2,
        memory_index: 0,
    }));
    f2.instruction(&Instruction::I32Const(0));
    f2.instruction(&Instruction::End);
    code.function(&f2);
    module.section(&code);

    let mut manifest = NodeModuleManifestV2 {
        profile: UNIFIED_NODE_V2_PROFILE.into(),
        capabilities: vec![Capability::BoundObject(
            blueprint_definition::function_library::HostContextObjectKind::Animator,
        )],
        nodes: vec![NodeContractV2 {
            id: "com.acme.animator_v2".into(),
            category: "Scene".into(),
            mode: ExecutionMode::SyncWrite,
            capabilities: vec![Capability::BoundObject(
                blueprint_definition::function_library::HostContextObjectKind::Animator,
            )],
            inputs: vec![],
            outputs: vec![PortDescriptor {
                name: "ok".into(),
                kind: PortValueKind::Bool,
            }],
            error_codes: vec![],
        }],
    };
    let mut sibling = manifest.nodes[0].clone();
    sibling.id.push_str("_no_access");
    sibling.capabilities.clear();
    manifest.nodes.push(sibling);
    let sealed = seal_node_v2_module(&module.finish(), &manifest).unwrap();
    let executor = native_executor::UnifiedV2Executor::new().unwrap();
    let denied = executor
        .invoke_with_gate(
            &sealed,
            1,
            &[],
            native_executor::DEFAULT_FUEL,
            RecordingGate {
                calls: calls.clone(),
            },
        )
        .unwrap_err();
    assert!(denied.0.contains("not declared by selected node"));
    assert!(calls.lock().unwrap().is_empty());
    let gate = RecordingGate {
        calls: std::sync::Arc::clone(&calls),
    };
    let outcome = executor
        .invoke_with_gate(&sealed, 0, &[], native_executor::DEFAULT_FUEL, gate)
        .unwrap();
    assert_eq!(outcome, expected);
    assert_eq!(
        *calls.lock().unwrap(),
        vec![("animator.seek".into(), vec![FrameValue::Float(1.25)])]
    );
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native-backend"))]
#[test]
fn native_executor_wires_bytes_capability_gate_end_to_end() {
    let written = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Vec<u8>>::new()));
    struct BytesGate {
        input: Vec<u8>,
        written: std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>,
    }
    impl CapabilityGate for BytesGate {
        fn on_bytes_read(&mut self, handle: u32, offset: u32, len: u32) -> Result<Vec<u8>, String> {
            if handle != 7 {
                return Err("unknown handle".into());
            }
            let start = offset as usize;
            let end = start.saturating_add(len as usize).min(self.input.len());
            Ok(self.input[start..end].to_vec())
        }
        fn on_bytes_write(&mut self, data: &[u8]) -> Result<u32, String> {
            self.written.lock().unwrap().push(data.to_vec());
            Ok(42)
        }
    }

    let expected = NodeCallOutcome::Ok(vec![FrameValue::Int(42)]);
    let canned = encode_response_frame(&expected, FrameLimits::default()).unwrap();

    let mut module = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([], [ValType::I32]); // 0: abi_version
    types.ty().function([ValType::I32], [ValType::I32]); // 1: alloc
    types.ty().function(
        [ValType::I32, ValType::I32, ValType::I32, ValType::I32],
        [ValType::I32],
    ); // 2: invoke / bytes.read
    types
        .ty()
        .function([ValType::I32, ValType::I32], [ValType::I32]); // 3: bytes.write
    module.section(&types);

    let mut imports = ImportSection::new();
    imports.import(
        "cell.cap.bytes",
        "read",
        wasm_encoder::EntityType::Function(2),
    );
    imports.import(
        "cell.cap.bytes",
        "write",
        wasm_encoder::EntityType::Function(3),
    );
    module.section(&imports);

    let mut funcs = FunctionSection::new();
    funcs.function(0); // func 2: abi_version
    funcs.function(1); // func 3: alloc
    funcs.function(2); // func 4: invoke
    module.section(&funcs);

    let mut memories = MemorySection::new();
    memories.memory(MemoryType {
        minimum: 1,
        maximum: Some(4),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    module.section(&memories);

    let mut exports = ExportSection::new();
    exports.export("memory", ExportKind::Memory, 0);
    exports.export("cell_node_v2_abi_version", ExportKind::Func, 2);
    exports.export("cell_node_v2_alloc", ExportKind::Func, 3);
    exports.export("cell_node_v2_invoke", ExportKind::Func, 4);
    module.section(&exports);

    let mut code = CodeSection::new();
    let mut f0 = Function::new([]);
    f0.instruction(&Instruction::I32Const(
        cell_blueprint_function::node_v2::UNIFIED_NODE_V2_ABI_VERSION,
    ));
    f0.instruction(&Instruction::End);
    code.function(&f0);

    let mut f1 = Function::new([(1, ValType::I32)]);
    f1.instruction(&Instruction::I32Const(0));
    f1.instruction(&Instruction::I32Load(wasm_encoder::MemArg {
        offset: 0,
        align: 2,
        memory_index: 0,
    }));
    f1.instruction(&Instruction::LocalTee(1));
    f1.instruction(&Instruction::I32Eqz);
    f1.instruction(&Instruction::If(wasm_encoder::BlockType::Empty));
    f1.instruction(&Instruction::I32Const(1024));
    f1.instruction(&Instruction::LocalSet(1));
    f1.instruction(&Instruction::End);
    f1.instruction(&Instruction::I32Const(0));
    f1.instruction(&Instruction::LocalGet(1));
    f1.instruction(&Instruction::LocalGet(0));
    f1.instruction(&Instruction::I32Add);
    f1.instruction(&Instruction::I32Store(wasm_encoder::MemArg {
        offset: 0,
        align: 2,
        memory_index: 0,
    }));
    f1.instruction(&Instruction::LocalGet(1));
    f1.instruction(&Instruction::End);
    code.function(&f1);

    let mut f2 = Function::new([]);
    // bytes.read(handle=7, offset=0, len=4, out_ptr=256) -> func 0
    f2.instruction(&Instruction::I32Const(7));
    f2.instruction(&Instruction::I32Const(0));
    f2.instruction(&Instruction::I32Const(4));
    f2.instruction(&Instruction::I32Const(256));
    f2.instruction(&Instruction::Call(0));
    // bytes.write(data_ptr=256, data_len=read_len) -> func 1
    f2.instruction(&Instruction::I32Const(256));
    f2.instruction(&Instruction::I32Const(4));
    f2.instruction(&Instruction::Call(1));
    f2.instruction(&Instruction::Drop);
    f2.instruction(&Instruction::Drop);

    for (i, b) in canned.iter().enumerate() {
        f2.instruction(&Instruction::I32Const(512 + i as i32));
        f2.instruction(&Instruction::I32Const(*b as i32));
        f2.instruction(&Instruction::I32Store8(wasm_encoder::MemArg {
            offset: 0,
            align: 0,
            memory_index: 0,
        }));
    }
    f2.instruction(&Instruction::LocalGet(3));
    f2.instruction(&Instruction::I32Const(512));
    f2.instruction(&Instruction::I32Store(wasm_encoder::MemArg {
        offset: 0,
        align: 2,
        memory_index: 0,
    }));
    f2.instruction(&Instruction::LocalGet(3));
    f2.instruction(&Instruction::I32Const(canned.len() as i32));
    f2.instruction(&Instruction::I32Store(wasm_encoder::MemArg {
        offset: 4,
        align: 2,
        memory_index: 0,
    }));
    f2.instruction(&Instruction::I32Const(0));
    f2.instruction(&Instruction::End);
    code.function(&f2);
    module.section(&code);

    let manifest = NodeModuleManifestV2 {
        profile: UNIFIED_NODE_V2_PROFILE.into(),
        capabilities: vec![Capability::Bytes],
        nodes: vec![NodeContractV2 {
            id: "com.acme.bytes_v2".into(),
            category: "Data".into(),
            mode: ExecutionMode::SyncPure,
            capabilities: vec![Capability::Bytes],
            inputs: vec![],
            outputs: vec![PortDescriptor {
                name: "handle".into(),
                kind: PortValueKind::Int,
            }],
            error_codes: vec![],
        }],
    };
    let sealed = seal_node_v2_module(&module.finish(), &manifest).unwrap();
    let executor = native_executor::UnifiedV2Executor::new().unwrap();
    let gate = BytesGate {
        input: b"CELL".to_vec(),
        written: std::sync::Arc::clone(&written),
    };
    let outcome = executor
        .invoke_with_gate(&sealed, 0, &[], native_executor::DEFAULT_FUEL, gate)
        .unwrap();
    assert_eq!(outcome, expected);
    assert_eq!(*written.lock().unwrap(), vec![b"CELL".to_vec()]);
}

fn object_api() -> ObjectApi {
    use cell_blueprint_function::{LibraryIdentity, ScalarConstraints, ScalarType, object::*};
    ObjectApi {
        library: LibraryIdentity {
            id: "org.test".into(),
            version: "1.0.0".into(),
            namespace: "9bfd35be-f288-4be4-8ab9-b4a61a80fc37".parse().unwrap(),
        },
        key: "counter".into(),
        constructor: "create".into(),
        fields: vec![Field {
            key: "count".into(),
            ty: ScalarType::Integer,
            constraints: ScalarConstraints::Integer {
                min: Some(0),
                max: None,
            },
        }],
        events: vec!["changed".into()],
        methods: vec![Method {
            id: "increment".into(),
            receiver: Receiver::Write,
            inputs: vec![],
            outputs: vec![],
            emits: vec!["changed".into()],
            errors: vec![],
        }],
    }
}

#[test]
fn object_table_budget_is_checked_before_packaging() {
    let api = object_api();
    let seal = |maxima: &[Option<u64>]| {
        let raw = module_with_tables(None, &[], 2, maxima).finish();
        seal_object_module(&raw, &api)
    };
    seal(&[Some(4096)]).unwrap();
    for maximum in [None, Some(4097)] {
        assert_eq!(seal(&[maximum]).unwrap_err().kind, ModuleErrorKind::Budget);
    }
    assert!(seal(&[Some(1), Some(1)]).is_err());
}

#[test]
fn object_inspection_matches_exact_slots_without_invoking_guest() {
    let api = object_api();
    let raw = minimal_module(None, &[], 999).finish();
    let sealed = seal_object_module(&raw, &api).unwrap();
    assert_eq!(sealed.object_api(), Some(&api));
    assert_eq!(sealed.manifest().nodes[1].inputs[0].name, "state");
    let mut tampered = sealed.bytes().to_vec();
    let idx = tampered.windows(9).position(|s| s == b"increment").unwrap();
    tampered[idx] = b'x';
    assert!(ValidatedNodeV2Module::validate(tampered.into()).is_err());
    let mut twice = sealed.bytes().to_vec();
    let mut extra = Module::new();
    extra.section(&CustomSection {
        name: OBJECT_SECTION.into(),
        data: serde_json_canonicalizer::to_vec(&api).unwrap().into(),
    });
    twice.extend_from_slice(&extra.finish()[8..]);
    assert!(ValidatedNodeV2Module::validate(twice.into()).is_err());
}

#[test]
fn object_rejects_invalid_receivers_payloads_and_event_ids() {
    let mut api = object_api();
    let state = FrameValue::Struct(vec![("count".into(), FrameValue::Int(1))]);
    let event = |i| FrameValue::Array(vec![FrameValue::Int(i)]);
    assert!(api.check_request(0, &[FrameValue::Int(-1)]).is_err());
    assert!(
        api.check_request(
            1,
            &[FrameValue::Struct(vec![(
                "other".into(),
                FrameValue::Int(1)
            )])]
        )
        .is_err()
    );
    api.check_success(1, &[state.clone(), event(0)]).unwrap();
    assert!(api.check_success(1, &[state, event(1)]).is_err());
    api.methods[0].receiver = cell_blueprint_function::object::Receiver::Read;
    assert!(api.nodes().is_err());
    api.methods[0].emits.clear();
    api.methods[0].id = api.constructor.clone();
    assert!(api.nodes().is_err());
}
