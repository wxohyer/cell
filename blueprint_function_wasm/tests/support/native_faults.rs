//! Real Core WASM fault vectors shared by Native tests and the browser exporter.
use super::{ModuleEntry, ModuleSection};
use cell_blueprint_function::{CallableErrorSpec, CallableKind, LibrarySpec, contract_digest};
use std::borrow::Cow;
use wasm_encoder::{
    BlockType, CodeSection, ConstExpr, CustomSection, DataSection, ExportKind, ExportSection,
    Function, FunctionSection, GlobalSection, GlobalType, Instruction as I, MemArg, MemorySection,
    MemoryType, Module, TypeSection, ValType,
};

#[derive(Clone, Copy, Debug)]
pub enum Fault {
    None,
    BadVersion,
    VersionLoop,
    AllocationLoop,
    InvokeLoop,
    BulkLoop,
    ZeroAllocation,
    Overlap,
    Overflow,
    OutOfBounds,
    ResponseOverlap,
    MetadataAlias,
    ResponseOverflow,
    ResponseOutOfBounds,
    Business,
    UndeclaredError,
    StatusMismatch,
    ResponseTooLarge,
    InvalidUtf8,
    DuplicateKey,
    ExtraOutput,
    PartialTuple,
    WrongStatus,
    Grow,
    ExhaustMemory,
    DeepRecursion,
    FreshState,
}
pub fn build(fault: Fault) -> Vec<u8> {
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    library.functions[0].call_kind = CallableKind::Task;
    if matches!(fault, Fault::PartialTuple) {
        let mut other = library.functions[0].outputs[0].clone();
        other.key = "other".into();
        library.functions[0].outputs.push(other);
    }
    if matches!(fault, Fault::Business) {
        library.functions[0].errors.push(CallableErrorSpec {
            code: "org.example.math.invalid_input".into(),
            name: "Invalid".into(),
            description: String::new(),
            retryable: false,
        });
    }
    let spec = &library.functions[0];
    let section = ModuleSection {
        schema_version: 1,
        abi_version: 1,
        profile: "cell.scalar.v1".into(),
        entries: vec![ModuleEntry {
            function_id: spec.id.clone(),
            contract_version: spec.version.clone(),
            contract_digest: contract_digest(&library, &spec.id).unwrap(),
            entry_key: 0,
        }],
        library,
    };
    let response:Vec<u8>=match fault {
        Fault::InvalidUtf8=>vec![0xff],
        Fault::Business|Fault::UndeclaredError=>br#"{"wire_version":1,"error":{"code":"org.example.math.invalid_input","message":"invalid input","field":"a"}}"#.to_vec(),
        Fault::DuplicateKey=>br#"{"wire_version":1,"outputs":{"result":{"kind":"number","value":1},"result":{"kind":"number","value":2}}}"#.to_vec(),
        Fault::ExtraOutput=>br#"{"wire_version":1,"outputs":{"result":{"kind":"number","value":1},"extra":{"kind":"number","value":2}}}"#.to_vec(),
        Fault::FreshState=>br#"{"wire_version":1,"outputs":{"result":{"kind":"number","value":0}}}"#.to_vec(),
        _=>br#"{"wire_version":1,"outputs":{"result":{"kind":"number","value":12.5}}}"#.to_vec(),
    };
    let mut module = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([], [ValType::I32]);
    types.ty().function([ValType::I32], [ValType::I32]);
    types.ty().function([ValType::I32; 4], [ValType::I32]);
    module.section(&types);
    let mut funcs = FunctionSection::new();
    funcs.function(0).function(1).function(2);
    module.section(&funcs);
    let mut memories = MemorySection::new();
    memories.memory(MemoryType {
        minimum: if matches!(fault, Fault::BulkLoop) {
            512
        } else {
            1
        },
        maximum: Some(if matches!(fault, Fault::BulkLoop) {
            512
        } else {
            2
        }),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    module.section(&memories);
    let mut globals = GlobalSection::new();
    let ty = GlobalType {
        val_type: ValType::I32,
        mutable: true,
        shared: false,
    };
    globals.global(ty, &ConstExpr::i32_const(64));
    globals.global(ty, &ConstExpr::i32_const(0));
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
    if matches!(fault, Fault::VersionLoop) {
        forever(&mut version);
    }
    version
        .instruction(&I::I32Const(if matches!(fault, Fault::BadVersion) {
            2
        } else {
            1
        }))
        .instruction(&I::End);
    code.function(&version);
    let mut alloc = Function::new([]);
    match fault {
        Fault::AllocationLoop => {
            forever(&mut alloc);
            alloc.instruction(&I::I32Const(64));
        }
        Fault::ZeroAllocation => {
            alloc.instruction(&I::I32Const(0));
        }
        Fault::Overlap => {
            alloc.instruction(&I::I32Const(64));
        }
        Fault::Overflow => {
            alloc.instruction(&I::I32Const(-8));
        }
        Fault::OutOfBounds => {
            alloc.instruction(&I::I32Const(65532));
        }
        _ => {
            alloc
                .instruction(&I::GlobalGet(0))
                .instruction(&I::GlobalGet(0))
                .instruction(&I::LocalGet(0))
                .instruction(&I::I32Add)
                .instruction(&I::GlobalSet(0));
        }
    }
    alloc.instruction(&I::End);
    code.function(&alloc);
    let mut invoke = Function::new([]);
    if matches!(fault, Fault::BulkLoop) {
        invoke
            .instruction(&I::Loop(BlockType::Empty))
            .instruction(&I::I32Const(0))
            .instruction(&I::I32Const(0))
            .instruction(&I::I32Const(32 * 1024 * 1024))
            .instruction(&I::MemoryFill(0))
            .instruction(&I::Br(0))
            .instruction(&I::End);
    }
    if matches!(fault, Fault::InvokeLoop) {
        forever(&mut invoke);
    }
    if matches!(fault, Fault::DeepRecursion) {
        for i in 0..4 {
            invoke.instruction(&I::LocalGet(i));
        }
        invoke.instruction(&I::Call(2)).instruction(&I::Drop);
    }
    if matches!(fault, Fault::Grow) {
        invoke
            .instruction(&I::I32Const(1))
            .instruction(&I::MemoryGrow(0))
            .instruction(&I::Drop)
            .instruction(&I::I32Const(65536))
            .instruction(&I::I32Const(1024))
            .instruction(&I::I32Const(response.len() as i32))
            .instruction(&I::MemoryCopy {
                src_mem: 0,
                dst_mem: 0,
            });
    }
    if matches!(fault, Fault::ExhaustMemory) {
        invoke
            .instruction(&I::I32Const(512))
            .instruction(&I::MemoryGrow(0))
            .instruction(&I::I32Const(-1))
            .instruction(&I::I32Eq)
            .instruction(&I::If(BlockType::Empty))
            .instruction(&I::Unreachable)
            .instruction(&I::End);
    }
    if matches!(fault, Fault::FreshState) {
        let pos = response.iter().rposition(|byte| *byte == b'0').unwrap();
        invoke
            .instruction(&I::GlobalGet(1))
            .instruction(&I::I32Const(1))
            .instruction(&I::I32Add)
            .instruction(&I::GlobalSet(1))
            .instruction(&I::I32Const((1024 + pos) as i32))
            .instruction(&I::GlobalGet(1))
            .instruction(&I::I32Const(48))
            .instruction(&I::I32Add)
            .instruction(&I::I32Store8(MemArg {
                offset: 0,
                align: 0,
                memory_index: 0,
            }));
    }
    invoke.instruction(&I::LocalGet(3));
    if matches!(fault, Fault::ResponseOverlap) {
        invoke.instruction(&I::LocalGet(1));
    } else if matches!(fault, Fault::MetadataAlias) {
        invoke.instruction(&I::LocalGet(3));
    } else {
        invoke.instruction(&I::I32Const(match fault {
            Fault::Grow => 65536,
            Fault::ResponseOverflow => -1,
            Fault::ResponseOutOfBounds => 65532,
            _ => 1024,
        }));
    }
    invoke.instruction(&I::I32Store(MemArg {
        offset: 0,
        align: 2,
        memory_index: 0,
    }));
    invoke
        .instruction(&I::LocalGet(3))
        .instruction(&I::I32Const(if matches!(fault, Fault::ResponseTooLarge) {
            65537
        } else {
            response.len() as i32
        }))
        .instruction(&I::I32Store(MemArg {
            offset: 4,
            align: 2,
            memory_index: 0,
        }));
    invoke
        .instruction(&I::I32Const(if matches!(fault, Fault::WrongStatus) {
            3
        } else if matches!(
            fault,
            Fault::Business | Fault::UndeclaredError | Fault::StatusMismatch
        ) {
            1
        } else {
            0
        }))
        .instruction(&I::End);
    code.function(&invoke);
    module.section(&code);
    let mut data = DataSection::new();
    data.active(0, &ConstExpr::i32_const(1024), response);
    module.section(&data);
    module.section(&CustomSection {
        name: Cow::Borrowed("cell.blueprint.functions.v1"),
        data: Cow::Owned(section.canonical_bytes().unwrap()),
    });
    module.finish()
}
fn forever(function: &mut Function) {
    function
        .instruction(&I::Loop(BlockType::Empty))
        .instruction(&I::Br(0))
        .instruction(&I::End);
}
