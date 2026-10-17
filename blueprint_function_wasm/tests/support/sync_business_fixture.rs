#![allow(dead_code)]
//! One sealed release builder/oracle for Native and browser signal gates.
use cell_blueprint_function::{
    sync_number::{SyncNumberOp as Op, SyncNumberProgram},
    sync_number_errors::SyncNumberFallibleProgram,
    *,
};
use cell_blueprint_function_wasm::{
    ModuleEntry, ModuleSection,
    pack::pack_library,
    package::{PackageFile, ValidatedPackage},
    section::SYNC_NUMBER_ERRORS_PROFILE,
    sync_guest,
    sync_policy::{CertifiedSyncModule, SyncBudget},
};
use wasm_encoder::*;

#[derive(Clone, Copy)]
pub enum Mode {
    SdkGuard,
    UnknownNegative,
    UnknownHigh,
    OrdinaryTrap,
    SignalThenTrap,
    NanOutput,
}
pub struct Fixture {
    pub package: ValidatedPackage,
    pub cert: CertifiedSyncModule,
    pub section: ModuleSection,
    pub oracle: SyncNumberFallibleProgram,
}
pub fn fixture(mode: Mode, reverse: bool) -> Fixture {
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    let spec = &mut library.functions[0];
    spec.inputs.truncate(1);
    spec.inputs[0].key = "value".into();
    spec.inputs[0].default = None;
    spec.outputs[0].key = "result".into();
    spec.errors = [
        ("org.example.math.z_negative", "Frozen negative rejection"),
        ("org.example.math.a_other", "Frozen other rejection"),
    ]
    .into_iter()
    .map(|(code, message)| CallableErrorSpec {
        code: code.into(),
        name: code.rsplit('.').next().unwrap().into(),
        description: message.into(),
        retryable: false,
    })
    .collect();
    if reverse {
        spec.errors.reverse();
    }
    let contract = contract_digest(&library, "lerp").unwrap();
    let section = ModuleSection {
        schema_version: 1,
        abi_version: 1,
        profile: SYNC_NUMBER_ERRORS_PROFILE.into(),
        library,
        entries: vec![ModuleEntry {
            function_id: "lerp".into(),
            contract_version: "1.0.0".into(),
            contract_digest: contract,
            entry_key: 0,
        }],
    };
    let operations = if matches!(mode, Mode::NanOutput) {
        vec![Op::Input, Op::Input, Op::Divide]
    } else {
        vec![
            Op::Input,
            Op::Constant(2.0),
            Op::Multiply,
            Op::Constant(1.0),
            Op::Add,
        ]
    };
    let oracle = SyncNumberFallibleProgram::new(
        SyncNumberProgram::new(operations).unwrap(),
        "org.example.math.z_negative",
    )
    .unwrap();
    let bytes = if matches!(mode, Mode::SdkGuard | Mode::NanOutput) {
        sync_guest::generate_fallible(&section, &oracle)
            .unwrap()
            .bytes()
            .clone()
    } else {
        let mut module = Module::new();
        let mut types = TypeSection::new();
        types.ty().function([ValType::I32], []);
        types.ty().function([ValType::F64], [ValType::F64]);
        module.section(&types);
        let mut imports = ImportSection::new();
        imports.import("cell_sync_business", "fail", EntityType::Function(0));
        module.section(&imports);
        let mut functions = FunctionSection::new();
        functions.function(1);
        module.section(&functions);
        let mut exports = ExportSection::new();
        exports.export("run", ExportKind::Func, 1);
        module.section(&exports);
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0))
            .instruction(&Instruction::F64Const(0.0.into()))
            .instruction(&Instruction::F64Lt)
            .instruction(&Instruction::If(BlockType::Empty));
        if matches!(mode, Mode::OrdinaryTrap) {
            f.instruction(&Instruction::Unreachable);
        } else {
            let index = match mode {
                Mode::UnknownNegative => -1,
                Mode::UnknownHigh => 2,
                _ => 1,
            };
            f.instruction(&Instruction::I32Const(index))
                .instruction(&Instruction::Call(0));
            if matches!(mode, Mode::SignalThenTrap) {
                f.instruction(&Instruction::Unreachable);
            }
        }
        f.instruction(&Instruction::End)
            .instruction(&Instruction::LocalGet(0))
            .instruction(&Instruction::F64Const(2.0.into()))
            .instruction(&Instruction::F64Mul)
            .instruction(&Instruction::F64Const(1.0.into()))
            .instruction(&Instruction::F64Add)
            .instruction(&Instruction::End);
        let mut code = CodeSection::new();
        code.function(&f);
        module.section(&code);
        module.section(&CustomSection {
            name: "cell.blueprint.functions.v1".into(),
            data: section.canonical_bytes().unwrap().into(),
        });
        std::sync::Arc::from(module.finish())
    };
    let package = pack_library(
        vec![PackageFile::new("code/number.wasm", bytes)],
        PackageFile::new(
            "license.txt",
            b"Cell D4 same-source indexed-signal fixture.\n".to_vec(),
        ),
        vec![],
    )
    .unwrap();
    let cert = CertifiedSyncModule::validate(&package, "lerp", SyncBudget::default()).unwrap();
    Fixture {
        package,
        cert,
        section,
        oracle,
    }
}
pub fn identity(
    cert: &CertifiedSyncModule,
) -> cell_blueprint_function_wasm::sync_execution::CallIdentity {
    cell_blueprint_function_wasm::sync_execution::CallIdentity::new(cert, [1; 96], [2; 48], 1)
        .unwrap()
}
pub fn ledger(cert: &CertifiedSyncModule) -> cell_blueprint_function_wasm::sync_execution::Ledger {
    cell_blueprint_function_wasm::sync_execution::Ledger::new(
        u64::from(cert.initialization_units()) * 64,
        100_000,
        512,
    )
    .unwrap()
}
pub fn assert_business(
    fixture: &Fixture,
    error: &cell_blueprint_function_wasm::sync_execution::SyncError,
    input: f64,
) {
    use cell_blueprint_function_wasm::sync_execution::FailureKind;
    let expected = fixture
        .oracle
        .evaluate(&fixture.section.library, "lerp", input)
        .unwrap_err();
    assert_eq!(expected.kind(), NodeErrorKind::Business);
    assert_eq!(error.kind, FailureKind::Business);
    let index = error.business_index.expect("typed verified catalog index");
    assert_eq!(index, 1);
    let declared = &fixture.cert.business_errors()[index as usize];
    assert_eq!(expected.code(), declared.code);
    assert_eq!(expected.message(), declared.description);
    assert_eq!(expected.field(), None);
}
