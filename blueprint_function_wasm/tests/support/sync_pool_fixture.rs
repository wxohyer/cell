#![allow(dead_code)]
//! Shared Native/Chrome exact release and independent primitive oracle. No executor code.
use cell_blueprint_function::{LibrarySpec, contract_digest};
use cell_blueprint_function_wasm::{
    ModuleEntry, ModuleSection,
    pack::pack_library,
    package::{PackageFile, ValidatedPackage, write_zip},
    sync_policy::{CertifiedSyncModule, SyncBudget, digest},
};
use serde_json::{Value, json};
use wasm_encoder::*;

#[derive(Clone, Copy)]
pub enum Program {
    Identity,
    ConditionalTrap,
    ConditionalLoop,
    DivideSelf,
}
pub struct Release {
    pub package: ValidatedPackage,
    pub certificate: CertifiedSyncModule,
    pub module_digest: String,
    pub archive: Vec<u8>,
}
pub fn release(program: Program) -> Release {
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    let spec = &mut library.functions[0];
    spec.inputs.truncate(1);
    spec.inputs[0].key = "value".into();
    spec.inputs[0].default = None;
    spec.outputs[0].key = "result".into();
    let id = spec.id.clone();
    let version = spec.version.clone();
    let contract = contract_digest(&library, &id).unwrap();
    let section = ModuleSection {
        schema_version: 1,
        abi_version: 1,
        profile: "cell.sync-number.v1".into(),
        library,
        entries: vec![ModuleEntry {
            function_id: id,
            contract_version: version,
            contract_digest: contract,
            entry_key: 0,
        }],
    };
    let mut module = Module::new();
    let mut ty = TypeSection::new();
    ty.ty().function([ValType::F64], [ValType::F64]);
    module.section(&ty);
    let mut functions = FunctionSection::new();
    functions.function(0);
    module.section(&functions);
    let mut exports = ExportSection::new();
    exports.export("run", ExportKind::Func, 0);
    module.section(&exports);
    let mut f = Function::new([]);
    if matches!(program, Program::ConditionalTrap | Program::ConditionalLoop) {
        f.instruction(&Instruction::LocalGet(0))
            .instruction(&Instruction::F64Const(0.0.into()))
            .instruction(&Instruction::F64Lt)
            .instruction(&Instruction::If(BlockType::Empty));
        if matches!(program, Program::ConditionalTrap) {
            f.instruction(&Instruction::Unreachable);
        } else {
            f.instruction(&Instruction::Loop(BlockType::Empty))
                .instruction(&Instruction::Br(0))
                .instruction(&Instruction::End);
        }
        f.instruction(&Instruction::End);
    }
    f.instruction(&Instruction::LocalGet(0));
    if matches!(program, Program::DivideSelf) {
        f.instruction(&Instruction::LocalGet(0))
            .instruction(&Instruction::F64Div);
    }
    f.instruction(&Instruction::End);
    let mut code = CodeSection::new();
    code.function(&f);
    module.section(&code);
    module.section(&CustomSection {
        name: "cell.blueprint.functions.v1".into(),
        data: section.canonical_bytes().unwrap().into(),
    });
    let raw = module.finish();
    let module_digest = digest(&raw);
    let package = pack_library(
        vec![PackageFile::new("code/number.wasm", raw)],
        PackageFile::new(
            "license.txt",
            b"Cell E3 stateless numeric instance fixture; repository license applies.\n".to_vec(),
        ),
        vec![],
    )
    .unwrap();
    let certificate =
        CertifiedSyncModule::validate(&package, "lerp", SyncBudget::default()).unwrap();
    let archive = write_zip(&package).unwrap();
    Release {
        package,
        certificate,
        module_digest,
        archive,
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
        u64::from(cert.initialization_units()) * 128,
        100_000,
        1024,
    )
    .unwrap()
}
pub fn independent_identity_oracle(input: f64) -> f64 {
    assert!(input.is_finite());
    if input == 0.0 { 0.0 } else { input }
}
pub fn release_identity(release: &Release) -> Value {
    json!({"profile":"cell.sync-number.v1","package_digest":release.package.digest(),"module_digest":release.module_digest,
        "archive_sha256":digest(&release.archive),"certificate_binding":release.certificate.binding_digest(),
        "oracle":"independent Rust finite identity / canonical zero; compare complete f64 IEEE754 bits","work_units":1,"work_unit":"one synchronous numeric call"})
}
pub fn sample(
    index: usize,
    mode: &str,
    input: f64,
    result: Result<
        cell_blueprint_function_wasm::sync_execution::SyncOutput,
        cell_blueprint_function_wasm::sync_execution::SyncError,
    >,
) -> Value {
    let expected = independent_identity_oracle(input).to_bits();
    match result {
        Ok(output) => {
            json!({"index":index,"warmup":index==0,"mode":mode,"passed":output.value().to_bits()==expected,
            "input_bits":format!("{:016x}",input.to_bits()),"expected_bits":format!("{expected:016x}"),"actual_bits":format!("{:016x}",output.value().to_bits()),
            "instance_id":output.metrics.instance_id,"reused":output.metrics.reused,
            "total_ms":output.metrics.total.as_secs_f64()*1000.0,"instantiate_ms":output.metrics.instantiate.as_secs_f64()*1000.0,"execution_ms":output.metrics.execution.as_secs_f64()*1000.0,
            "gas_used":output.metrics.gas_used,"gas_remaining":output.metrics.gas_remaining,"initialization_units":output.metrics.initialization_units,"initialization_remaining":output.metrics.initialization_remaining,
            "output_remaining_bytes":output.metrics.output_remaining_bytes})
        }
        Err(error) => {
            json!({"index":index,"warmup":index==0,"mode":mode,"passed":false,"input_bits":format!("{:016x}",input.to_bits()),"expected_bits":format!("{expected:016x}"),"error":format!("{:?}",error.kind),"gas_used":error.gas_used})
        }
    }
}
pub fn summary(rows: &[Value], mode: &str, key: &str) -> Value {
    let mut samples: Vec<_> = rows
        .iter()
        .filter(|r| r["mode"] == mode && r["warmup"] == false && r["passed"] == true)
        .filter_map(|r| r[key].as_f64())
        .collect();
    samples.sort_by(f64::total_cmp);
    if samples.is_empty() {
        return Value::Null;
    }
    let rank = |p: f64| samples[((samples.len() as f64 * p).ceil() as usize) - 1];
    json!({"count":samples.len(),"p50":rank(0.5),"p95":rank(0.95),"min":samples[0],"max":samples[samples.len()-1],"unit":"ms","method":"nearest-rank; successful non-warmup only; failures retained"})
}
