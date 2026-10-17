use cell_blueprint_function_wasm::{ValidatedModule, profile::BUFFER_IMPORTS};
use std::{borrow::Cow, sync::Arc};
use wasm_encoder::*;
#[path = "../common/mod.rs"]
mod common;
pub const RESPONSE: &str = r#"{"wire_version":1,"outputs":{"result":{"kind":"scalar","value":{"kind":"number","value":0.5}}}}"#;
pub fn module(mode: &str) -> Arc<ValidatedModule> {
    let bytes = mode.starts_with("bytes_");
    let response = if bytes {
        if mode == "bytes_duplicate" {
            r#"{"wire_version":1,"outputs":{"result":{"kind":"bytes","slot":1,"length":3},"second":{"kind":"bytes","slot":1,"length":3}}}"#
        } else {
            r#"{"wire_version":1,"outputs":{"result":{"kind":"bytes","slot":1,"length":3}}}"#
        }
    } else {
        RESPONSE
    };
    let mut m = Module::new();
    let mut ty = TypeSection::new();
    for n in 0..=4 {
        ty.ty().function(vec![ValType::I32; n], [ValType::I32]);
    }
    m.section(&ty);
    let mut im = ImportSection::new();
    for (name, count) in BUFFER_IMPORTS {
        im.import("cell.buffer.v1", name, EntityType::Function(count as u32));
    }
    m.section(&im);
    let mut fs = FunctionSection::new();
    fs.function(0).function(1);
    m.section(&fs);
    let mut ms = MemorySection::new();
    ms.memory(MemoryType {
        minimum: 1,
        maximum: Some(512),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    m.section(&ms);
    let mut es = ExportSection::new();
    es.export("memory", ExportKind::Memory, 0)
        .export("cell_buffer_abi_version", ExportKind::Func, 8)
        .export("cell_buffer_invoke", ExportKind::Func, 9);
    m.section(&es);
    let mut code = CodeSection::new();
    let mut version = Function::new([]);
    version
        .instruction(&Instruction::I32Const(1))
        .instruction(&Instruction::End);
    code.function(&version);
    let mut f = Function::new([]);
    match mode {
        "fuel" => {
            f.instruction(&Instruction::Loop(BlockType::Empty))
                .instruction(&Instruction::Br(0))
                .instruction(&Instruction::End);
        }
        "input" => {
            f.instruction(&Instruction::I32Const(1))
                .instruction(&Instruction::Call(2))
                .instruction(&Instruction::Drop);
        }
        "host_capacity" => {
            f.instruction(&Instruction::I32Const(8388609))
                .instruction(&Instruction::Call(4))
                .instruction(&Instruction::Drop);
        }
        "negative" => {
            f.instruction(&Instruction::I32Const(-1))
                .instruction(&Instruction::Call(4))
                .instruction(&Instruction::Drop);
        }
        "overflow" => {
            f.instruction(&Instruction::I32Const(-1))
                .instruction(&Instruction::I32Const(65536))
                .instruction(&Instruction::Call(1))
                .instruction(&Instruction::Drop);
        }
        "calls" => {
            for _ in 0..4097 {
                f.instruction(&Instruction::Call(0))
                    .instruction(&Instruction::Drop);
            }
        }
        _ => {}
    }
    if mode == "bytes_twocap" {
        for _ in 0..2 {
            f.instruction(&Instruction::I32Const(8388608))
                .instruction(&Instruction::Call(4))
                .instruction(&Instruction::Drop);
        }
    }
    if bytes && !matches!(mode, "bytes_input" | "bytes_twocap") {
        f.instruction(&Instruction::I32Const(if mode == "bytes_capacity" {
            8388608
        } else {
            3
        }))
        .instruction(&Instruction::Call(4))
        .instruction(&Instruction::Drop);
        f.instruction(&Instruction::I32Const(1))
            .instruction(&Instruction::I32Const(2048))
            .instruction(&Instruction::I32Const(if mode == "bytes_bomb" {
                65537
            } else {
                3
            }))
            .instruction(&Instruction::Call(5))
            .instruction(&Instruction::Drop);
        if mode != "bytes_unsealed" {
            f.instruction(&Instruction::I32Const(1))
                .instruction(&Instruction::Call(6))
                .instruction(&Instruction::Drop);
        }
    }
    let pointer = if mode == "grow" {
        f.instruction(&Instruction::I32Const(1))
            .instruction(&Instruction::MemoryGrow(0))
            .instruction(&Instruction::Drop)
            .instruction(&Instruction::I32Const(65536))
            .instruction(&Instruction::I32Const(128))
            .instruction(&Instruction::I32Const(response.len() as i32))
            .instruction(&Instruction::MemoryCopy {
                src_mem: 0,
                dst_mem: 0,
            });
        65536
    } else {
        128
    };
    if !matches!(mode, "fuel" | "missing" | "bytes_twocap") {
        for _ in 0..if mode == "double" { 2 } else { 1 } {
            f.instruction(&Instruction::I32Const(0))
                .instruction(&Instruction::I32Const(pointer))
                .instruction(&Instruction::I32Const(response.len() as i32))
                .instruction(&Instruction::Call(7))
                .instruction(&Instruction::Drop);
        }
    }
    f.instruction(&Instruction::I32Const(if mode == "bytes_twocap" {
        2
    } else if mode == "status" {
        1
    } else {
        0
    }))
    .instruction(&Instruction::End);
    code.function(&f);
    m.section(&code);
    let mut ds = DataSection::new();
    ds.active(
        0,
        &ConstExpr::i32_const(128),
        response.as_bytes().iter().copied(),
    );
    if bytes {
        ds.active(0, &ConstExpr::i32_const(2048), [97, 98, 99]);
    }
    m.section(&ds);
    let mut section = common::section();
    section.profile = "cell.buffer.v1".into();
    if bytes {
        use cell_blueprint_function::{ScalarConstraints, ScalarType, contract_digest};
        let f = &mut section.library.functions[0];
        f.inputs.truncate(1);
        f.inputs[0].key = "input".into();
        f.inputs[0].value_type = ScalarType::Bytes;
        f.inputs[0].default = None;
        f.inputs[0].constraints = ScalarConstraints::Bytes { max_bytes: 8388608 };
        f.outputs[0].value_type = ScalarType::Bytes;
        f.outputs[0].constraints = ScalarConstraints::Bytes {
            max_bytes: if mode == "bytes_small_capacity" {
                2
            } else {
                8388608
            },
        };
        if mode == "bytes_duplicate" {
            let mut output = f.outputs[0].clone();
            output.key = "second".into();
            f.outputs.push(output);
        }
        section.entries[0].contract_digest = contract_digest(&section.library, "lerp").unwrap();
    }
    let section = section.canonical_bytes().unwrap();
    m.section(&CustomSection {
        name: Cow::Borrowed("cell.blueprint.functions.v1"),
        data: Cow::Borrowed(&section),
    });
    Arc::new(ValidatedModule::validate(m.finish().into()).unwrap())
}
