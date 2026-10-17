//! Actual Core WASM yield/reply fault vectors, exported unchanged for browser QA.
use cell_blueprint_function::{contract_digest, host_task};
use cell_blueprint_function_wasm::ValidatedModule;
use std::sync::Arc;
use wasm_encoder::*;
#[path = "../common/mod.rs"]
mod common;
pub fn module(mode: &str) -> Arc<ValidatedModule> {
    Arc::new(ValidatedModule::validate(bytes(mode).into()).unwrap())
}
pub fn bytes(mode: &str) -> Vec<u8> {
    let mut section = common::section();
    section.profile = "cell.host.task.v1".into();
    section.library.functions[0].capabilities = vec!["cell.host.progress".into()];
    section.entries[0].contract_digest = contract_digest(&section.library, "lerp").unwrap();
    let mut m = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([], [ValType::I32]);
    types.ty().function([ValType::I32], [ValType::I32]);
    types.ty().function([ValType::I32; 6], [ValType::I32]);
    m.section(&types);
    let mut functions = FunctionSection::new();
    functions.function(0).function(1).function(2);
    m.section(&functions);
    let mut memory = MemorySection::new();
    memory.memory(MemoryType {
        minimum: 1,
        maximum: Some(512),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    m.section(&memory);
    let mut globals = GlobalSection::new();
    for initial in [8192, 0] {
        globals.global(
            GlobalType {
                val_type: ValType::I32,
                mutable: true,
                shared: false,
            },
            &ConstExpr::i32_const(initial),
        );
    }
    m.section(&globals);
    let mut exports = ExportSection::new();
    exports
        .export("memory", ExportKind::Memory, 0)
        .export("cell_abi_version", ExportKind::Func, 0)
        .export("cell_alloc", ExportKind::Func, 1)
        .export(
            if mode == "old_export" {
                "cell_invoke"
            } else {
                "cell_host_step"
            },
            ExportKind::Func,
            2,
        );
    m.section(&exports);
    let mut code = CodeSection::new();
    let mut version = Function::new([]);
    version
        .instruction(&Instruction::I32Const(1))
        .instruction(&Instruction::End);
    code.function(&version);
    let mut alloc = Function::new([]);
    alloc
        .instruction(&Instruction::GlobalGet(0))
        .instruction(&Instruction::GlobalGet(0))
        .instruction(&Instruction::LocalGet(0))
        .instruction(&Instruction::I32Add)
        .instruction(&Instruction::GlobalSet(0))
        .instruction(&Instruction::End);
    code.function(&alloc);
    let response = br#"{"wire_version":1,"outputs":{"result":{"kind":"number","value":0.5}}}"#;
    let mut step = Function::new([]);
    step.instruction(&Instruction::GlobalGet(1))
        .instruction(&Instruction::I32Eqz)
        .instruction(&Instruction::If(BlockType::Empty));
    step.instruction(&Instruction::I32Const(1))
        .instruction(&Instruction::GlobalSet(1));
    descriptor(&mut step, 1024, 24);
    step.instruction(&Instruction::I32Const(2))
        .instruction(&Instruction::Return)
        .instruction(&Instruction::End);
    // A real reply must name the original sequence and completed counter.
    step.instruction(&Instruction::LocalGet(4))
        .instruction(&Instruction::I32Const(16))
        .instruction(&Instruction::I32Ne)
        .instruction(&Instruction::If(BlockType::Empty))
        .instruction(&Instruction::Unreachable)
        .instruction(&Instruction::End);
    step.instruction(&Instruction::LocalGet(3))
        .instruction(&Instruction::I32Load(MemArg {
            offset: 0,
            align: 2,
            memory_index: 0,
        }))
        .instruction(&Instruction::I32Const(1))
        .instruction(&Instruction::I32Ne)
        .instruction(&Instruction::If(BlockType::Empty))
        .instruction(&Instruction::Unreachable)
        .instruction(&Instruction::End);
    if mode == "repeat" {
        descriptor(&mut step, 1024, 24);
        step.instruction(&Instruction::I32Const(2));
    } else if mode == "trap_after_ack" {
        step.instruction(&Instruction::Unreachable)
            .instruction(&Instruction::I32Const(0));
    } else {
        descriptor(&mut step, 2048, response.len() as i32);
        step.instruction(&Instruction::I32Const(0));
    }
    step.instruction(&Instruction::End);
    code.function(&step);
    m.section(&code);
    let progress = host_task::GuestRequest {
        seq: if mode == "sequence" { 2 } else { 1 },
        op: if mode == "operation" { 2 } else { 1 },
        completed: 1,
        total: if mode == "counter" { 0 } else { 1 },
    }
    .encode();
    let mut data = DataSection::new();
    data.active(0, &ConstExpr::i32_const(1024), progress);
    data.active(0, &ConstExpr::i32_const(2048), response.iter().copied());
    m.section(&data);
    m.section(&CustomSection {
        name: "cell.blueprint.functions.v1".into(),
        data: section.canonical_bytes().unwrap().into(),
    });
    m.finish()
}
fn descriptor(f: &mut Function, pointer: i32, length: i32) {
    for (offset, value) in [(0, pointer), (4, length)] {
        f.instruction(&Instruction::LocalGet(5))
            .instruction(&Instruction::I32Const(value))
            .instruction(&Instruction::I32Store(MemArg {
                offset,
                align: 2,
                memory_index: 0,
            }));
    }
}
