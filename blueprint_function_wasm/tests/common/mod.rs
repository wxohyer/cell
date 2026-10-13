#![allow(dead_code)]
use cell_blueprint_function::{CallableKind, contract_digest};
use cell_blueprint_function_wasm::{ModuleEntry, ModuleSection};
use std::borrow::Cow;
use wasm_encoder::*;

pub fn section() -> ModuleSection {
    let mut library: cell_blueprint_function::LibrarySpec = serde_json::from_str(include_str!(
        "../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    library.functions[0].call_kind = CallableKind::Task;
    let digest = contract_digest(&library, "lerp").unwrap();
    ModuleSection {
        schema_version: 1,
        abi_version: 1,
        profile: "cell.scalar.v1".into(),
        library,
        entries: vec![ModuleEntry {
            function_id: "lerp".into(),
            contract_version: "1.0.0".into(),
            contract_digest: digest,
            entry_key: 0,
        }],
    }
}
#[derive(Clone)]
pub struct Options {
    pub maximum: Option<u64>,
    pub memory64: bool,
    pub shared: bool,
    pub memories: usize,
    pub table: Option<(RefType, Option<u64>)>,
    pub import: bool,
    pub start: bool,
    pub extra_export: bool,
    pub omit_invoke: bool,
    pub wrong_signature: bool,
    pub externref: bool,
    pub simd: bool,
    pub local_count: u32,
    pub tail_call: bool,
    pub duplicate_section: bool,
    pub section_bytes: Option<Vec<u8>>,
    pub custom_name: String,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            maximum: Some(512),
            memory64: false,
            shared: false,
            memories: 1,
            table: None,
            import: false,
            start: false,
            extra_export: false,
            omit_invoke: false,
            wrong_signature: false,
            externref: false,
            simd: false,
            local_count: 0,
            tail_call: false,
            duplicate_section: false,
            section_bytes: None,
            custom_name: "cell.blueprint.functions.v1".into(),
        }
    }
}
pub fn module(options: Options) -> Vec<u8> {
    let mut module = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([], [ValType::I32]);
    types.ty().function(
        [ValType::I32],
        [if options.wrong_signature {
            ValType::I64
        } else {
            ValType::I32
        }],
    );
    types.ty().function([ValType::I32; 4], [ValType::I32]);
    if options.start {
        types.ty().function([], []);
    }
    if options.externref {
        types.ty().function([ValType::Ref(RefType::EXTERNREF)], []);
    }
    module.section(&types);
    if options.import {
        let mut imports = ImportSection::new();
        imports.import("env", "log", EntityType::Function(0));
        module.section(&imports);
    }
    let mut functions = FunctionSection::new();
    functions.function(0).function(1).function(2);
    if options.start {
        functions.function(3);
    }
    module.section(&functions);
    if let Some((ty, max)) = options.table {
        let mut tables = TableSection::new();
        tables.table(TableType {
            element_type: ty,
            table64: false,
            minimum: 0,
            maximum: max,
            shared: false,
        });
        module.section(&tables);
    }
    let mut memories = MemorySection::new();
    for _ in 0..options.memories {
        memories.memory(MemoryType {
            minimum: 1,
            maximum: options.maximum,
            memory64: options.memory64,
            shared: options.shared,
            page_size_log2: None,
        });
    }
    module.section(&memories);
    let function_offset = u32::from(options.import);
    let mut exports = ExportSection::new();
    exports
        .export("memory", ExportKind::Memory, 0)
        .export("cell_abi_version", ExportKind::Func, function_offset)
        .export("cell_alloc", ExportKind::Func, function_offset + 1);
    if !options.omit_invoke {
        exports.export("cell_invoke", ExportKind::Func, function_offset + 2);
    }
    if options.extra_export {
        exports.export("hidden", ExportKind::Func, function_offset);
    }
    module.section(&exports);
    if options.start {
        module.section(&StartSection {
            function_index: function_offset + 3,
        });
    }
    let mut code = CodeSection::new();
    for index in 0..(3 + usize::from(options.start)) {
        let mut function = Function::new(if index == 0 && options.local_count > 0 {
            vec![(options.local_count, ValType::I32)]
        } else {
            vec![]
        });
        if index == 0 && options.simd {
            function
                .instruction(&Instruction::V128Const(0))
                .instruction(&Instruction::Drop);
        }
        if index == 0 && options.tail_call {
            function.instruction(&Instruction::ReturnCall(function_offset));
        }
        if index == 1 && options.wrong_signature {
            function.instruction(&Instruction::I64Const(0));
        } else if index < 3 {
            function.instruction(&Instruction::I32Const(if index == 0 { 1 } else { 32 }));
        }
        function.instruction(&Instruction::End);
        code.function(&function);
    }
    module.section(&code);
    let bytes = options
        .section_bytes
        .unwrap_or_else(|| section().canonical_bytes().unwrap());
    let custom = CustomSection {
        name: Cow::Owned(options.custom_name),
        data: Cow::Owned(bytes),
    };
    module.section(&custom);
    if options.duplicate_section {
        module.section(&custom);
    }
    module.finish()
}

/// The same byte vectors are consumed by Rust tests and both backend probes.
/// None of these modules may reach instantiation, regardless of runtime engine.
pub struct StaticFault {
    pub name: &'static str,
    pub bytes: Vec<u8>,
    pub kind: Option<cell_blueprint_function_wasm::ModuleErrorKind>,
    pub message: Option<&'static str>,
}
impl StaticFault {
    fn options(name: &'static str, options: Options) -> Self {
        Self {
            name,
            bytes: module(options),
            kind: None,
            message: None,
        }
    }
}

pub fn profile_rejection_vectors() -> Vec<StaticFault> {
    let mut vectors = [
        (
            "memory-no-maximum",
            Options {
                maximum: None,
                ..Default::default()
            },
        ),
        (
            "memory-maximum-over-limit",
            Options {
                maximum: Some(513),
                ..Default::default()
            },
        ),
        (
            "memory64",
            Options {
                memory64: true,
                ..Default::default()
            },
        ),
        (
            "shared-memory",
            Options {
                shared: true,
                ..Default::default()
            },
        ),
        (
            "multiple-memories",
            Options {
                memories: 2,
                ..Default::default()
            },
        ),
        (
            "missing-memory",
            Options {
                memories: 0,
                ..Default::default()
            },
        ),
        (
            "table-no-maximum",
            Options {
                table: Some((RefType::FUNCREF, None)),
                ..Default::default()
            },
        ),
        (
            "table-over-limit",
            Options {
                table: Some((RefType::FUNCREF, Some(4097))),
                ..Default::default()
            },
        ),
        (
            "externref-table",
            Options {
                table: Some((RefType::EXTERNREF, Some(1))),
                ..Default::default()
            },
        ),
        (
            "imports",
            Options {
                import: true,
                ..Default::default()
            },
        ),
        (
            "start",
            Options {
                start: true,
                ..Default::default()
            },
        ),
        (
            "extra-export",
            Options {
                extra_export: true,
                ..Default::default()
            },
        ),
        (
            "missing-invoke",
            Options {
                omit_invoke: true,
                ..Default::default()
            },
        ),
        (
            "wrong-signature",
            Options {
                wrong_signature: true,
                ..Default::default()
            },
        ),
        (
            "externref-function",
            Options {
                externref: true,
                ..Default::default()
            },
        ),
        (
            "simd",
            Options {
                simd: true,
                ..Default::default()
            },
        ),
        (
            "tail-call",
            Options {
                tail_call: true,
                ..Default::default()
            },
        ),
    ]
    .into_iter()
    .map(|(name, options)| StaticFault::options(name, options))
    .collect::<Vec<_>>();
    vectors.push(StaticFault {
        name: "wat-text",
        bytes: b"(module)".to_vec(),
        kind: None,
        message: None,
    });
    vectors.push(StaticFault {
        name: "component-model",
        bytes: b"\0asm\x0d\0\x01\0".to_vec(),
        kind: None,
        message: None,
    });
    vectors
}

pub fn section_rejection_vectors() -> Vec<StaticFault> {
    let mut forged = section();
    forged.entries[0].contract_digest = format!("sha256:{}", "0".repeat(64));
    let mut duplicate_entry = section();
    duplicate_entry
        .entries
        .push(duplicate_entry.entries[0].clone());
    let mut pure_function = section();
    pure_function.library.functions[0].call_kind = CallableKind::Function;
    pure_function.entries[0].contract_digest =
        contract_digest(&pure_function.library, "lerp").unwrap();
    let mut unknown = serde_json::to_value(section()).unwrap();
    unknown["unknown"] = 1.into();
    let duplicated_key = String::from_utf8(section().canonical_bytes().unwrap())
        .unwrap()
        .replacen(
            "\"schema_version\":1",
            "\"schema_version\":1,\"schema_version\":1",
            1,
        );
    [
        (
            "bad-contract-digest",
            Options {
                section_bytes: Some(serde_json_canonicalizer::to_vec(&forged).unwrap()),
                ..Default::default()
            },
        ),
        (
            "duplicate-entry",
            Options {
                section_bytes: Some(serde_json_canonicalizer::to_vec(&duplicate_entry).unwrap()),
                ..Default::default()
            },
        ),
        (
            "function-not-task",
            Options {
                section_bytes: Some(serde_json_canonicalizer::to_vec(&pure_function).unwrap()),
                ..Default::default()
            },
        ),
        (
            "noncanonical-section",
            Options {
                section_bytes: Some(serde_json::to_vec_pretty(&section()).unwrap()),
                ..Default::default()
            },
        ),
        (
            "duplicate-section",
            Options {
                duplicate_section: true,
                ..Default::default()
            },
        ),
        (
            "unsealed-raw-section",
            Options {
                custom_name: "cell.blueprint.functions.raw.v1".into(),
                ..Default::default()
            },
        ),
        (
            "unknown-cell-section",
            Options {
                custom_name: "cell.unknown".into(),
                ..Default::default()
            },
        ),
        (
            "unknown-section-field",
            Options {
                section_bytes: Some(serde_json_canonicalizer::to_vec(&unknown).unwrap()),
                ..Default::default()
            },
        ),
        (
            "duplicate-json-key",
            Options {
                section_bytes: Some(duplicated_key.into_bytes()),
                ..Default::default()
            },
        ),
    ]
    .into_iter()
    .map(|(name, options)| StaticFault::options(name, options))
    .collect()
}

pub fn attacker_count_rejection_vectors() -> Vec<StaticFault> {
    use cell_blueprint_function_wasm::ModuleErrorKind;
    fn raw(section: u8, contents: Vec<u8>) -> Vec<u8> {
        let mut module = Module::new();
        module.section(&RawSection {
            id: section,
            data: &contents,
        });
        module.finish()
    }
    let mut max = Vec::new();
    u32::MAX.encode(&mut max);
    let mut vectors = [
        ("element-count-overflow", 9),
        ("data-count-overflow", 11),
        ("declared-data-count-overflow", 12),
    ]
    .into_iter()
    .map(|(name, id)| StaticFault {
        name,
        bytes: raw(id, max.clone()),
        kind: Some(ModuleErrorKind::Budget),
        message: None,
    })
    .collect::<Vec<_>>();
    let mut rec = vec![1, 0x4e];
    rec.extend_from_slice(&max);
    vectors.push(StaticFault {
        name: "recursive-type-count-overflow",
        bytes: raw(1, rec),
        kind: Some(ModuleErrorKind::Profile),
        message: Some("recursive"),
    });
    let mut params = vec![1, 0x60];
    params.extend_from_slice(&max);
    vectors.push(StaticFault {
        name: "parameter-count-overflow",
        bytes: raw(1, params),
        kind: None,
        message: Some("function params"),
    });
    let mut results = vec![1, 0x60, 0];
    results.extend_from_slice(&max);
    vectors.push(StaticFault {
        name: "result-count-overflow",
        bytes: raw(1, results),
        kind: None,
        message: Some("function returns"),
    });
    vectors.push(StaticFault {
        name: "locals-count-overflow",
        bytes: module(Options {
            local_count: u32::MAX,
            ..Default::default()
        }),
        kind: Some(ModuleErrorKind::Budget),
        message: None,
    });
    vectors
}

pub fn assert_static_rejection(vector: &StaticFault) -> cell_blueprint_function_wasm::ModuleError {
    let error =
        cell_blueprint_function_wasm::ValidatedModule::validate(vector.bytes.clone().into())
            .expect_err(vector.name);
    if let Some(kind) = vector.kind {
        assert_eq!(error.kind, kind, "{}", vector.name);
    }
    if let Some(message) = vector.message {
        assert!(
            error.message.contains(message),
            "{}: {}",
            vector.name,
            error.message
        );
    }
    error
}
