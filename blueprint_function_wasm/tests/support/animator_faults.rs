//! Actual Core WASM Scene Animator fault vectors, exported unchanged for browser QA.
use cell_blueprint_function::{animator_host as sdk, contract_digest};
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
    section.profile = "cell.host.animator.task.v1".into();
    let write = mode.starts_with("seek");
    let spec = &mut section.library.functions[0];
    let mut value = spec.outputs[0].clone();
    value.key = "seconds".into();
    value.value_type = cell_blueprint_function::ScalarType::Number;
    spec.id = if write {
        "seek_seconds"
    } else {
        "read_seconds"
    }
    .into();
    spec.inputs = if write { vec![value.clone()] } else { vec![] };
    spec.outputs = if write { vec![] } else { vec![value] };
    spec.parameters.clear();
    spec.effect = cell_blueprint_function::CallableEffect::Write;
    spec.determinism = cell_blueprint_function::CallableDeterminism::Unspecified;
    spec.query_epoch = cell_blueprint_function::QueryEpoch::None;
    spec.host_context = Some(cell_blueprint_function::HostContextSpec::BoundObject {
        object_kind: cell_blueprint_function::HostContextObjectKind::Animator,
    });
    spec.capabilities = vec![
        if write {
            "animator.seek"
        } else {
            "animator.get_phase"
        }
        .into(),
    ];
    spec.errors.clear();
    section.entries[0].function_id = spec.id.clone();
    section.entries[0].contract_digest =
        contract_digest(&section.library, &section.entries[0].function_id).unwrap();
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
    let response: &[u8] = if write {
        br#"{"wire_version":1,"outputs":{}}"#
    } else {
        br#"{"wire_version":1,"outputs":{"seconds":{"kind":"number","value":0.5}}}"#
    };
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
    if mode.ends_with("repeat") {
        descriptor(&mut step, 1024, 24);
        step.instruction(&Instruction::I32Const(2));
    } else if mode.ends_with("trap_after_ack") {
        step.instruction(&Instruction::Unreachable)
            .instruction(&Instruction::I32Const(0));
    } else {
        descriptor(&mut step, 2048, response.len() as i32);
        step.instruction(&Instruction::I32Const(0));
    }
    step.instruction(&Instruction::End);
    code.function(&step);
    m.section(&code);
    let op = if write { sdk::SEEK_OP } else { sdk::READ_OP };
    let value = if mode.ends_with("range") {
        -1.0
    } else if mode.ends_with("wrong_op") {
        if write { 0.0 } else { 0.75 }
    } else if mode.ends_with("nan") {
        f64::NAN
    } else if mode.ends_with("negative_zero") {
        -0.0
    } else if write {
        0.75
    } else {
        0.0
    };
    let mut progress = sdk::GuestAnimatorRequest {
        seq: if mode.ends_with("sequence") { 2 } else { 1 },
        op: if mode.ends_with("wrong_op") {
            if write { sdk::READ_OP } else { sdk::SEEK_OP }
        } else {
            op
        },
        value,
    }
    .encode();
    if mode.ends_with("reserved") {
        progress[23] = 1;
    }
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
