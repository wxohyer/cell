//! Actual stateless WASM source generation from the SDK's closed Number IR.
use crate::section::{ModuleSection, SECTION_NAME, SYNC_NUMBER_PROFILE};
use crate::{ModuleError, ModuleErrorKind, ValidatedModule};
use cell_blueprint_function::sync_number::{SyncNumberOp as Op, SyncNumberProgram};
use cell_blueprint_function::sync_number_errors::SyncNumberFallibleProgram;
use std::{borrow::Cow, sync::Arc};
use wasm_encoder::{
    BlockType, CodeSection, CustomSection, EntityType, ExportKind, ExportSection, Function,
    FunctionSection, ImportSection, Instruction as I, Module, TypeSection, ValType,
};

/// Generate a real direct `run(f64)->f64` module, then use the exact same static
/// profile gate as imported bytes. The sealed metadata is the only custom section.
pub fn generate(
    section: &ModuleSection,
    program: &SyncNumberProgram,
) -> Result<ValidatedModule, ModuleError> {
    section.validate()?;
    if section.profile != SYNC_NUMBER_PROFILE
        || section.entries.len() != 1
        || section.entries[0].entry_key != 0
    {
        return Err(ModuleError::new(
            ModuleErrorKind::Contract,
            "Number generator requires the single sync entry at key zero",
        ));
    }
    let mut types = TypeSection::new();
    types
        .ty()
        .function([wasm_encoder::ValType::F64], [wasm_encoder::ValType::F64]);
    let mut functions = FunctionSection::new();
    functions.function(0);
    let mut exports = ExportSection::new();
    exports.export("run", ExportKind::Func, 0);
    let mut body = Function::new([]);
    for operation in program.operations() {
        body.instruction(&match *operation {
            Op::Input => I::LocalGet(0),
            Op::Constant(v) => I::F64Const(v.into()),
            Op::Add => I::F64Add,
            Op::Subtract => I::F64Sub,
            Op::Multiply => I::F64Mul,
            Op::Divide => I::F64Div,
            Op::Negate => I::F64Neg,
            Op::Abs => I::F64Abs,
            Op::Min => I::F64Min,
            Op::Max => I::F64Max,
        });
    }
    body.instruction(&I::End);
    let mut code = CodeSection::new();
    code.function(&body);
    let mut module = Module::new();
    module
        .section(&types)
        .section(&functions)
        .section(&exports)
        .section(&code);
    module.section(&CustomSection {
        name: Cow::Borrowed(SECTION_NAME),
        data: Cow::Owned(section.canonical_bytes()?),
    });
    ValidatedModule::validate(Arc::from(module.finish()))
}

/// Generate the explicit indexed-error Function ABI. The imported failure hook
/// terminates execution in the Host; it cannot carry arbitrary guest error text.
pub fn generate_fallible(
    section: &ModuleSection,
    program: &SyncNumberFallibleProgram,
) -> Result<ValidatedModule, ModuleError> {
    section.validate()?;
    if section.profile != cell_blueprint_function::definition::SYNC_NUMBER_ERRORS_WASM_PROFILE
        || section.entries.len() != 1
        || section.entries[0].entry_key != 0
    {
        return Err(ModuleError::new(
            ModuleErrorKind::Contract,
            "fallible Number generator requires the single indexed-error sync entry at key zero",
        ));
    }
    let index = program
        .business_error_index(&section.library, &section.entries[0].function_id)
        .map_err(|error| ModuleError::new(ModuleErrorKind::Contract, error.to_string()))?;
    let mut types = TypeSection::new();
    types.ty().function([ValType::I32], []);
    types.ty().function([ValType::F64], [ValType::F64]);
    let mut imports = ImportSection::new();
    imports.import("cell_sync_business", "fail", EntityType::Function(0));
    let mut functions = FunctionSection::new();
    functions.function(1);
    let mut exports = ExportSection::new();
    exports.export("run", ExportKind::Func, 1);
    let mut body = Function::new([]);
    body.instruction(&I::LocalGet(0));
    body.instruction(&I::F64Const(0.0.into()));
    body.instruction(&I::F64Lt);
    body.instruction(&I::If(BlockType::Empty));
    body.instruction(&I::I32Const(index as i32));
    body.instruction(&I::Call(0));
    body.instruction(&I::End);
    for operation in program.program().operations() {
        body.instruction(&match *operation {
            Op::Input => I::LocalGet(0),
            Op::Constant(v) => I::F64Const(v.into()),
            Op::Add => I::F64Add,
            Op::Subtract => I::F64Sub,
            Op::Multiply => I::F64Mul,
            Op::Divide => I::F64Div,
            Op::Negate => I::F64Neg,
            Op::Abs => I::F64Abs,
            Op::Min => I::F64Min,
            Op::Max => I::F64Max,
        });
    }
    body.instruction(&I::End);
    let mut code = CodeSection::new();
    code.function(&body);
    let mut module = Module::new();
    module
        .section(&types)
        .section(&imports)
        .section(&functions)
        .section(&exports)
        .section(&code);
    module.section(&CustomSection {
        name: Cow::Borrowed(SECTION_NAME),
        data: Cow::Owned(section.canonical_bytes()?),
    });
    ValidatedModule::validate(Arc::from(module.finish()))
}
