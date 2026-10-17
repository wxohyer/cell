//! Actual stateless WASM source generation from the SDK's closed Number IR.
use crate::section::{ModuleSection, SECTION_NAME, SYNC_NUMBER_PROFILE};
use crate::{ModuleError, ModuleErrorKind, ValidatedModule};
use cell_blueprint_function::sync_number::{SyncNumberOp as Op, SyncNumberProgram};
use std::{borrow::Cow, sync::Arc};
use wasm_encoder::{
    CodeSection, CustomSection, ExportKind, ExportSection, Function, FunctionSection,
    Instruction as I, Module, TypeSection,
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
