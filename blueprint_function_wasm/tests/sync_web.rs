//! Real browser engine tests. The centre must use an external browser supervisor;
//! preparation is async, while every invocation below returns an ordinary result.
#![cfg(all(target_arch = "wasm32", feature = "web-backend"))]
use cell_blueprint_function::{LibrarySpec, contract_digest, sync_number::*};
use cell_blueprint_function_wasm::{
    ModuleEntry, ModuleSection,
    pack::pack_library,
    package::PackageFile,
    sync_execution::*,
    sync_guest,
    sync_policy::{CertifiedSyncModule, SyncBudget},
    sync_web::*,
};
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};
use wasm_bindgen_test::*;
use wasm_encoder::*;
wasm_bindgen_test_configure!(run_in_browser);
fn certificate(infinite: bool) -> CertifiedSyncModule {
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    library.functions[0].inputs.truncate(1);
    let section = ModuleSection {
        schema_version: 1,
        abi_version: 1,
        profile: "cell.sync-number.v1".into(),
        entries: vec![ModuleEntry {
            function_id: "lerp".into(),
            contract_version: "1.0.0".into(),
            contract_digest: contract_digest(&library, "lerp").unwrap(),
            entry_key: 0,
        }],
        library,
    };
    let bytes = if infinite {
        let mut module = Module::new();
        let mut types = TypeSection::new();
        types.ty().function([ValType::F64], [ValType::F64]);
        let mut functions = FunctionSection::new();
        functions.function(0);
        let mut exports = ExportSection::new();
        exports.export("run", ExportKind::Func, 0);
        let mut body = Function::new([]);
        body.instruction(&Instruction::Loop(BlockType::Empty))
            .instruction(&Instruction::Br(0))
            .instruction(&Instruction::End)
            .instruction(&Instruction::LocalGet(0))
            .instruction(&Instruction::End);
        let mut code = CodeSection::new();
        code.function(&body);
        module
            .section(&types)
            .section(&functions)
            .section(&exports)
            .section(&code)
            .section(&CustomSection {
                name: "cell.blueprint.functions.v1".into(),
                data: section.canonical_bytes().unwrap().into(),
            });
        module.finish()
    } else {
        sync_guest::generate(
            &section,
            &SyncNumberProgram::new(vec![
                SyncNumberOp::Input,
                SyncNumberOp::Constant(2.0),
                SyncNumberOp::Multiply,
                SyncNumberOp::Constant(1.0),
                SyncNumberOp::Add,
            ])
            .unwrap(),
        )
        .unwrap()
        .bytes()
        .to_vec()
    };
    let package = pack_library(
        vec![PackageFile::new("code/number.wasm", bytes)],
        PackageFile::new("license.txt", b"sync browser fixture".to_vec()),
        vec![],
    )
    .unwrap();
    CertifiedSyncModule::validate(&package, "lerp", SyncBudget::default()).unwrap()
}
fn identity(certificate: &CertifiedSyncModule) -> CallIdentity {
    CallIdentity::new(certificate, [1; 96], [2; 48], 1).unwrap()
}
fn ledger(certificate: &CertifiedSyncModule) -> Ledger {
    Ledger::new(u64::from(certificate.initialization_units()) * 8, 1000, 64).unwrap()
}
#[wasm_bindgen_test]
async fn actual_browser_direct_function_returns_number_and_charges_shared_ledger() {
    let certificate = certificate(false);
    let prepared = Arc::new(PreparedSyncCode::compile(&certificate).await.unwrap());
    let identity = identity(&certificate);
    let mut runtime =
        WebSyncRuntime::from_prepared(prepared, identity.clone(), ReuseMode::Fresh).unwrap();
    let mut ledger = ledger(&certificate);
    let charges = Arc::new(AtomicU32::new(0));
    for (input, expected) in [(3.0, 7.0), (-2.0, -3.0)] {
        let count = charges.clone();
        let hook: ChargeHook = Arc::new(move |charge| {
            if let SyncCharge::Execution(units) = charge {
                count.fetch_add(units, Ordering::SeqCst);
            }
            true
        });
        // No await on invoke: this must complete within this ordinary Rust call.
        let result = runtime
            .invoke(
                CallAdmission::begin(),
                &identity,
                input,
                CallBudget::default(),
                &mut ledger,
                Cancellation::default(),
                hook,
                |_, _| Ok(()),
                Box::new(()),
                Box::new(()),
            )
            .unwrap();
        assert_eq!(result.value(), expected);
        assert_eq!(result.metrics.gas_used, 6);
        assert!(!result.metrics.reused);
    }
    assert_eq!(charges.load(Ordering::SeqCst), 12);
    assert_eq!(ledger.gas_remaining(), 988);
    assert_eq!(ledger.output_remaining_bytes(), 48);
    assert_eq!(
        ledger.initialization_remaining(),
        u64::from(certificate.initialization_units()) * 6
    );
}
#[wasm_bindgen_test]
async fn actual_browser_infinite_loop_exhausts_exact_audited_gas() {
    let certificate = certificate(true);
    let prepared = Arc::new(PreparedSyncCode::compile(&certificate).await.unwrap());
    let identity = identity(&certificate);
    let mut runtime =
        WebSyncRuntime::from_prepared(prepared, identity.clone(), ReuseMode::Fresh).unwrap();
    let mut ledger = ledger(&certificate);
    let result = runtime
        .invoke(
            CallAdmission::begin(),
            &identity,
            1.0,
            CallBudget {
                gas: 24,
                ..Default::default()
            },
            &mut ledger,
            Cancellation::default(),
            Arc::new(|_| true),
            |_, _| Ok(()),
            Box::new(()),
            Box::new(()),
        )
        .unwrap_err();
    assert_eq!(result.kind, FailureKind::Budget);
    assert_eq!(result.gas_used, 24);
    assert_eq!(ledger.gas_remaining(), 976);
    assert_eq!(ledger.output_remaining_bytes(), 56);
}
#[wasm_bindgen_test]
async fn actual_browser_permission_cancel_and_original_caller_budget_are_not_guest_success() {
    let certificate = certificate(false);
    let prepared = Arc::new(PreparedSyncCode::compile(&certificate).await.unwrap());
    let identity = identity(&certificate);
    let mut runtime =
        WebSyncRuntime::from_prepared(prepared, identity.clone(), ReuseMode::Fresh).unwrap();
    let mut ledger = ledger(&certificate);
    let error = runtime
        .invoke(
            CallAdmission::begin(),
            &identity,
            3.0,
            CallBudget::default(),
            &mut ledger,
            Cancellation::default(),
            Arc::new(|_| true),
            |_, stage| {
                if stage == AuthorizationStage::BeforeAcceptance {
                    Err(())
                } else {
                    Ok(())
                }
            },
            Box::new(()),
            Box::new(()),
        )
        .unwrap_err();
    assert_eq!(error.kind, FailureKind::Permission);
    assert_eq!(error.gas_used, 6);
    let cancel = Cancellation::default();
    cancel.cancel();
    let error = runtime
        .invoke(
            CallAdmission::begin(),
            &identity,
            3.0,
            CallBudget::default(),
            &mut ledger,
            cancel,
            Arc::new(|_| true),
            |_, _| Ok(()),
            Box::new(()),
            Box::new(()),
        )
        .unwrap_err();
    assert_eq!(error.kind, FailureKind::Cancelled);
    let counter = Arc::new(AtomicU32::new(0));
    let count = counter.clone();
    let error = runtime
        .invoke(
            CallAdmission::begin(),
            &identity,
            3.0,
            CallBudget::default(),
            &mut ledger,
            Cancellation::default(),
            Arc::new(move |charge| match charge {
                SyncCharge::Execution(_) => count.fetch_add(1, Ordering::SeqCst) < 2,
                _ => true,
            }),
            |_, _| Ok(()),
            Box::new(()),
            Box::new(()),
        )
        .unwrap_err();
    assert_eq!(error.kind, FailureKind::Budget);
    assert_eq!(error.gas_used, 2);
    assert_eq!(ledger.gas_remaining(), 992);
}
