#![cfg(all(not(target_arch = "wasm32"), feature = "native-backend"))]
//! Real Wasmtime instances, formal package qualification, no arena runtime dependency.
use cell_blueprint_function::{LibrarySpec, contract_digest};
use cell_blueprint_function_wasm::{
    ModuleEntry, ModuleSection,
    pack::pack_library,
    package::{PackageFile, ValidatedPackage},
    sync_policy::{CertifiedSyncModule, SyncBudget},
    sync_reuse::*,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use wasm_encoder::*;
#[allow(dead_code)]
#[path = "support/native_faults.rs"]
mod legacy;

#[derive(Clone, Copy)]
enum Program {
    Identity,
    ConditionalTrap,
    ConditionalLoop,
    DivideSelf,
}
fn package(
    program: Program,
    license: &str,
    input_range: bool,
    output_range: bool,
) -> ValidatedPackage {
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    let spec = &mut library.functions[0];
    spec.inputs.truncate(1);
    spec.inputs[0].key = "value".into();
    spec.inputs[0].default = None;
    spec.outputs[0].key = "result".into();
    if input_range {
        spec.inputs[0].constraints = cell_blueprint_function::ScalarConstraints::Number {
            min: Some(0.0),
            max: Some(10.0),
        };
    }
    if output_range {
        spec.outputs[0].constraints = cell_blueprint_function::ScalarConstraints::Number {
            min: Some(0.0),
            max: Some(1.0),
        };
    }
    let function_id = spec.id.clone();
    let version = spec.version.clone();
    let digest = contract_digest(&library, &function_id).unwrap();
    let section = ModuleSection {
        schema_version: 1,
        abi_version: 1,
        profile: "cell.sync-number.v1".into(),
        entries: vec![ModuleEntry {
            function_id,
            contract_version: version,
            contract_digest: digest,
            entry_key: 0,
        }],
        library,
    };
    let mut module = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([ValType::F64], [ValType::F64]);
    module.section(&types);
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
    pack_library(
        vec![PackageFile::new("code/number.wasm", module.finish())],
        PackageFile::new("license.txt", license.as_bytes().to_vec()),
        vec![],
    )
    .unwrap()
}
fn certificate(program: Program) -> CertifiedSyncModule {
    CertifiedSyncModule::validate(
        &package(program, "E2 fixture", false, false),
        "lerp",
        SyncBudget::default(),
    )
    .unwrap()
}
fn identity(cert: &CertifiedSyncModule) -> CallIdentity {
    CallIdentity::new(cert, [1; 96], [2; 48], 1).unwrap()
}
fn ledger(cert: &CertifiedSyncModule) -> Ledger {
    Ledger::new(u64::from(cert.initialization_units()) * 32, 100_000, 256).unwrap()
}
fn runtime(cert: &CertifiedSyncModule, mode: ReuseMode) -> NativeSyncRuntime {
    NativeSyncRuntime::compile(cert, identity(cert), mode).unwrap()
}
fn invoke(
    runtime: &mut NativeSyncRuntime,
    identity: &CallIdentity,
    input: f64,
    ledger: &mut Ledger,
) -> Result<SyncOutput, SyncError> {
    runtime.invoke(
        CallAdmission::begin(),
        identity,
        input,
        CallBudget::default(),
        ledger,
        Cancellation::default(),
        Arc::new(|_| true),
        |_, _| Ok(()),
        Box::new(()),
        Box::new(()),
    )
}
struct Credit(Arc<AtomicUsize>);
impl Drop for Credit {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }
}

#[test]
fn actual_instance_reuse_is_opt_in_and_numeric_outputs_keep_their_own_credit() {
    let cert = certificate(Program::Identity);
    let id = identity(&cert);
    let mut ledger = ledger(&cert);
    let mut rt = runtime(&cert, ReuseMode::QualifiedOneSlot);
    let exec = Arc::new(AtomicUsize::new(0));
    let output = Arc::new(AtomicUsize::new(0));
    let first = rt
        .invoke(
            CallAdmission::begin(),
            &id,
            3.0,
            CallBudget::default(),
            &mut ledger,
            Cancellation::default(),
            Arc::new(|_| true),
            |_, _| Ok(()),
            Box::new(Credit(exec.clone())),
            Box::new(Credit(output.clone())),
        )
        .unwrap();
    assert_eq!(exec.load(Ordering::Acquire), 1);
    assert_eq!(output.load(Ordering::Acquire), 0);
    let second = invoke(&mut rt, &id, 7.0, &mut ledger).unwrap();
    assert_eq!(first.value(), 3.0);
    assert_eq!(second.value(), 7.0);
    assert!(second.metrics.reused);
    assert_eq!(first.metrics.instance_id, second.metrics.instance_id);
    assert_eq!(rt.statistics().instances_created, 1);
    drop(first);
    assert_eq!(output.load(Ordering::Acquire), 1);
    rt.set_reuse_mode(ReuseMode::Fresh);
    assert_eq!(rt.statistics().idle_instances, 0);
    let third = invoke(&mut rt, &id, 8.0, &mut ledger).unwrap();
    let fourth = invoke(&mut rt, &id, 9.0, &mut ledger).unwrap();
    assert!(!third.metrics.reused && !fourth.metrics.reused);
    assert_ne!(third.metrics.instance_id, fourth.metrics.instance_id);
    assert_eq!(rt.statistics().idle_instances, 0);
    assert_eq!(ReuseMode::default(), ReuseMode::Fresh);
}

#[test]
fn each_borrow_uses_new_meter_frame_and_cumulative_initialization_execution_output() {
    let cert = certificate(Program::Identity);
    let id = identity(&cert);
    let mut ledger = ledger(&cert);
    let initial = ledger.initialization_remaining();
    let gas = ledger.gas_remaining();
    let out = ledger.output_remaining_bytes();
    let mut rt = runtime(&cert, ReuseMode::QualifiedOneSlot);
    let mut used = 0;
    for value in [1.0, 2.0] {
        let init = Arc::new(AtomicUsize::new(0));
        let execution = Arc::new(AtomicUsize::new(0));
        let output = Arc::new(AtomicUsize::new(0));
        let dropped = Arc::new(AtomicUsize::new(0));
        let (i, e, o) = (init.clone(), execution.clone(), output.clone());
        let marker = Credit(dropped.clone());
        let hook: ChargeHook = Arc::new(move |charge| {
            let _ = &marker;
            match charge {
                SyncCharge::Initialize(n) => {
                    i.fetch_add(n as usize, Ordering::AcqRel);
                }
                SyncCharge::Output(n) => {
                    o.fetch_add(n as usize, Ordering::AcqRel);
                }
                SyncCharge::Execution(n) => {
                    e.fetch_add(n as usize, Ordering::AcqRel);
                }
            }
            true
        });
        let result = rt
            .invoke(
                CallAdmission::begin(),
                &id,
                value,
                CallBudget::default(),
                &mut ledger,
                Cancellation::default(),
                hook,
                |_, _| Ok(()),
                Box::new(()),
                Box::new(()),
            )
            .unwrap();
        assert_eq!(
            init.load(Ordering::Acquire),
            cert.initialization_units() as usize
        );
        assert_eq!(output.load(Ordering::Acquire), 8);
        assert_eq!(
            execution.load(Ordering::Acquire),
            result.metrics.gas_used as usize
        );
        assert_eq!(
            dropped.load(Ordering::Acquire),
            1,
            "idle Store must not retain prior VM meter"
        );
        used += result.metrics.gas_used;
    }
    assert_eq!(
        ledger.initialization_remaining(),
        initial - 2 * u64::from(cert.initialization_units())
    );
    assert_eq!(ledger.gas_remaining(), gas - used);
    assert_eq!(ledger.output_remaining_bytes(), out - 16);
    assert_eq!(rt.statistics().instances_created, 1);
    assert_eq!(rt.statistics().instances_reused, 1);
}

#[test]
fn trap_then_valid_call_never_reborrows_the_trapped_instance() {
    let cert = certificate(Program::ConditionalTrap);
    let id = identity(&cert);
    let mut ledger = ledger(&cert);
    let mut rt = runtime(&cert, ReuseMode::QualifiedOneSlot);
    let first = invoke(&mut rt, &id, 1.0, &mut ledger).unwrap();
    let failed = invoke(&mut rt, &id, -1.0, &mut ledger).unwrap_err();
    assert_eq!(failed.kind, FailureKind::Trap);
    assert!(failed.gas_used > 0);
    assert_eq!(rt.statistics().idle_instances, 0);
    let next = invoke(&mut rt, &id, 2.0, &mut ledger).unwrap();
    assert_ne!(first.metrics.instance_id, next.metrics.instance_id);
    assert_eq!(ledger.output_remaining_bytes(), 256 - 24);
}

#[test]
fn protocol_nonfinite_and_output_constraint_failures_retire_instances() {
    let cert = certificate(Program::DivideSelf);
    let id = identity(&cert);
    let mut nonfinite_ledger = ledger(&cert);
    let mut rt = runtime(&cert, ReuseMode::QualifiedOneSlot);
    let first = invoke(&mut rt, &id, 2.0, &mut nonfinite_ledger).unwrap();
    assert_eq!(first.value(), 1.0);
    assert_eq!(
        invoke(&mut rt, &id, 0.0, &mut nonfinite_ledger)
            .unwrap_err()
            .kind,
        FailureKind::Protocol
    );
    assert_eq!(rt.statistics().idle_instances, 0);
    assert_ne!(
        invoke(&mut rt, &id, 3.0, &mut nonfinite_ledger)
            .unwrap()
            .metrics
            .instance_id,
        first.metrics.instance_id
    );
    let constrained = CertifiedSyncModule::validate(
        &package(Program::Identity, "range", true, true),
        "lerp",
        SyncBudget::default(),
    )
    .unwrap();
    let id = identity(&constrained);
    let mut ledger = ledger(&constrained);
    let mut rt = runtime(&constrained, ReuseMode::QualifiedOneSlot);
    assert_eq!(
        invoke(&mut rt, &id, -1.0, &mut ledger).unwrap_err().kind,
        FailureKind::Input
    );
    assert_eq!(rt.statistics().instances_created, 0);
    assert_eq!(
        invoke(&mut rt, &id, 2.0, &mut ledger).unwrap_err().kind,
        FailureKind::Protocol
    );
    assert_eq!(rt.statistics().idle_instances, 0);
}

#[test]
fn cancellation_during_real_metered_loop_and_at_acceptance_retire() {
    let cert = certificate(Program::ConditionalLoop);
    let id = identity(&cert);
    let mut ledger = ledger(&cert);
    let mut rt = runtime(&cert, ReuseMode::QualifiedOneSlot);
    let first = invoke(&mut rt, &id, 1.0, &mut ledger).unwrap();
    let cancel = Cancellation::default();
    let trigger = cancel.clone();
    let calls = AtomicUsize::new(0);
    let hook: ChargeHook = Arc::new(move |charge| {
        if matches!(charge, SyncCharge::Execution(_)) && calls.fetch_add(1, Ordering::AcqRel) == 12
        {
            trigger.cancel();
        }
        true
    });
    let failure = rt
        .invoke(
            CallAdmission::begin(),
            &id,
            -1.0,
            CallBudget::default(),
            &mut ledger,
            cancel,
            hook,
            |_, _| Ok(()),
            Box::new(()),
            Box::new(()),
        )
        .unwrap_err();
    assert_eq!(failure.kind, FailureKind::Cancelled);
    assert_eq!(rt.statistics().idle_instances, 0);
    assert_ne!(
        invoke(&mut rt, &id, 2.0, &mut ledger)
            .unwrap()
            .metrics
            .instance_id,
        first.metrics.instance_id
    );
    let cancel = Cancellation::default();
    let trigger = cancel.clone();
    let failure = rt
        .invoke(
            CallAdmission::begin(),
            &id,
            2.0,
            CallBudget::default(),
            &mut ledger,
            cancel,
            Arc::new(|_| true),
            move |_, stage| {
                if stage == AuthorizationStage::BeforeAcceptance {
                    trigger.cancel();
                }
                Ok(())
            },
            Box::new(()),
            Box::new(()),
        )
        .unwrap_err();
    assert_eq!(failure.kind, FailureKind::Cancelled);
    assert_eq!(rt.statistics().idle_instances, 0);
}

#[test]
fn authorization_is_rechecked_after_execution_and_all_identity_dimensions_are_exact() {
    let cert = certificate(Program::Identity);
    let changed = CertifiedSyncModule::validate(
        &package(
            Program::Identity,
            "changed license exact package",
            false,
            false,
        ),
        "lerp",
        SyncBudget::default(),
    )
    .unwrap();
    let id = identity(&cert);
    let identities = [
        CallIdentity::new(&cert, [3; 96], [2; 48], 1).unwrap(),
        CallIdentity::new(&cert, [1; 96], [3; 48], 1).unwrap(),
        CallIdentity::new(&cert, [1; 96], [2; 48], 2).unwrap(),
        identity(&changed),
    ];
    for wrong in identities {
        let mut ledger = ledger(&cert);
        let mut rt = runtime(&cert, ReuseMode::QualifiedOneSlot);
        invoke(&mut rt, &id, 1.0, &mut ledger).unwrap();
        let before = ledger.gas_remaining();
        assert_eq!(
            invoke(&mut rt, &wrong, 1.0, &mut ledger).unwrap_err().kind,
            FailureKind::Identity
        );
        assert_eq!(rt.statistics().idle_instances, 0);
        assert_eq!(ledger.gas_remaining(), before);
    }
    let mut ledger = ledger(&cert);
    let mut rt = runtime(&cert, ReuseMode::QualifiedOneSlot);
    invoke(&mut rt, &id, 1.0, &mut ledger).unwrap();
    let failed = rt
        .invoke(
            CallAdmission::begin(),
            &id,
            1.0,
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
    assert_eq!(failed.kind, FailureKind::Permission);
    assert!(failed.gas_used > 0);
    assert_eq!(rt.statistics().idle_instances, 0);
}

#[test]
fn local_and_shared_vm_budget_denials_stop_work_and_retire() {
    let cert = certificate(Program::ConditionalLoop);
    let id = identity(&cert);
    let mut ledger = ledger(&cert);
    let mut rt = runtime(&cert, ReuseMode::QualifiedOneSlot);
    invoke(&mut rt, &id, 1.0, &mut ledger).unwrap();
    let failure = rt
        .invoke(
            CallAdmission::begin(),
            &id,
            -1.0,
            CallBudget {
                gas: 32,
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
    assert_eq!(failure.kind, FailureKind::Budget);
    assert_eq!(failure.gas_used, 32);
    assert_eq!(rt.statistics().idle_instances, 0);
    let created = rt.statistics().instances_created;
    let failure = rt
        .invoke(
            CallAdmission::begin(),
            &id,
            1.0,
            CallBudget::default(),
            &mut ledger,
            Cancellation::default(),
            Arc::new(|charge| !matches!(charge, SyncCharge::Initialize(_))),
            |_, _| Ok(()),
            Box::new(()),
            Box::new(()),
        )
        .unwrap_err();
    assert_eq!(failure.kind, FailureKind::Budget);
    assert_eq!(
        rt.statistics().instances_created,
        created,
        "shared VM initialization denial must precede instantiate"
    );
    let charged = AtomicUsize::new(0);
    let failure = rt
        .invoke(
            CallAdmission::begin(),
            &id,
            -1.0,
            CallBudget::default(),
            &mut ledger,
            Cancellation::default(),
            Arc::new(move |charge| {
                !matches!(charge, SyncCharge::Execution(_))
                    || charged.fetch_add(1, Ordering::AcqRel) < 3
            }),
            |_, _| Ok(()),
            Box::new(()),
            Box::new(()),
        )
        .unwrap_err();
    assert_eq!(failure.kind, FailureKind::Budget);
    assert_eq!(failure.gas_used, 3);
    assert_eq!(rt.statistics().idle_instances, 0);
}

#[test]
fn original_deadline_consumed_cancel_and_initialization_output_ledgers_do_not_reset() {
    let cert = certificate(Program::Identity);
    let id = identity(&cert);
    let mut rt = runtime(&cert, ReuseMode::QualifiedOneSlot);
    let mut ledger = ledger(&cert);
    let admission = CallAdmission::begin();
    std::thread::sleep(Duration::from_millis(3));
    assert_eq!(
        rt.invoke(
            admission,
            &id,
            1.0,
            CallBudget {
                wall: Duration::from_millis(1),
                ..Default::default()
            },
            &mut ledger,
            Cancellation::default(),
            Arc::new(|_| true),
            |_, _| Ok(()),
            Box::new(()),
            Box::new(())
        )
        .unwrap_err()
        .kind,
        FailureKind::Deadline
    );
    let cancel = Cancellation::default();
    rt.invoke(
        CallAdmission::begin(),
        &id,
        -0.0,
        CallBudget::default(),
        &mut ledger,
        cancel.clone(),
        Arc::new(|_| true),
        |_, _| Ok(()),
        Box::new(()),
        Box::new(()),
    )
    .map(|o| assert_eq!(o.value().to_bits(), 0))
    .unwrap();
    assert_eq!(
        rt.invoke(
            CallAdmission::begin(),
            &id,
            1.0,
            CallBudget::default(),
            &mut ledger,
            cancel,
            Arc::new(|_| true),
            |_, _| Ok(()),
            Box::new(()),
            Box::new(())
        )
        .unwrap_err()
        .kind,
        FailureKind::Protocol
    );
    for (initialization_calls, output) in [(1, 16), (3, 8)] {
        let mut ledger = Ledger::new(
            u64::from(cert.initialization_units()) * initialization_calls,
            1000,
            output,
        )
        .unwrap();
        invoke(&mut rt, &id, 1.0, &mut ledger).unwrap();
        let remaining = ledger.gas_remaining();
        assert_eq!(
            invoke(&mut rt, &id, 1.0, &mut ledger).unwrap_err().kind,
            FailureKind::Budget
        );
        assert_eq!(ledger.gas_remaining(), remaining);
        assert_eq!(rt.statistics().idle_instances, 0);
    }
}

#[test]
fn unwinding_authorizer_drops_slot_frame_and_never_returns_unknown_instance() {
    let cert = certificate(Program::Identity);
    let id = identity(&cert);
    let mut ledger = ledger(&cert);
    let mut rt = runtime(&cert, ReuseMode::QualifiedOneSlot);
    let first = invoke(&mut rt, &id, 1.0, &mut ledger).unwrap();
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = rt.invoke(
            CallAdmission::begin(),
            &id,
            1.0,
            CallBudget::default(),
            &mut ledger,
            Cancellation::default(),
            Arc::new(|_| true),
            |_, stage| {
                if stage == AuthorizationStage::BeforeAcceptance {
                    panic!("unknown acceptance");
                }
                Ok(())
            },
            Box::new(()),
            Box::new(()),
        );
    }));
    assert!(panic.is_err());
    assert_eq!(rt.statistics().idle_instances, 0);
    assert_eq!(rt.statistics().instances_discarded, 1);
    assert_ne!(
        invoke(&mut rt, &id, 2.0, &mut ledger)
            .unwrap()
            .metrics
            .instance_id,
        first.metrics.instance_id
    );
}

#[test]
fn old_arena_memory_and_mutable_global_profile_cannot_obtain_reuse_certificate() {
    let package = pack_library(
        vec![PackageFile::new(
            "code/legacy.wasm",
            legacy::build(legacy::Fault::FreshState),
        )],
        PackageFile::new("license.txt", b"legacy fixture".to_vec()),
        vec![],
    )
    .unwrap();
    assert!(CertifiedSyncModule::validate(&package, "lerp", SyncBudget::default()).is_err());
}

#[test]
fn code_is_prepared_without_fake_owner_and_invocation_task_identity_is_checked_each_borrow() {
    let cert = certificate(Program::Identity);
    let prepared = Arc::new(PreparedSyncCode::compile(&cert).unwrap());
    let first = identity(&cert);
    let mut owner = *first.owner();
    owner[64..80].fill(4);
    owner[80..96].fill(5);
    let current = CallIdentity::new(&cert, owner, [2; 48], 1).unwrap();
    let mut rt = NativeSyncRuntime::from_prepared(
        prepared.clone(),
        first.clone(),
        ReuseMode::QualifiedOneSlot,
    )
    .unwrap();
    assert_eq!(
        rt.statistics().instances_created,
        0,
        "binding is not compilation or instantiation"
    );
    let mut other = NativeSyncRuntime::from_prepared(
        prepared,
        CallIdentity::new(&cert, [9; 96], [2; 48], 1).unwrap(),
        ReuseMode::Fresh,
    )
    .unwrap();
    assert_eq!(other.statistics().instances_created, 0);
    other.retire_idle();
    let mut ledger = ledger(&cert);
    let initial = invoke(&mut rt, &first, 1.0, &mut ledger).unwrap();
    let mut checks = 0;
    let next = rt
        .invoke(
            CallAdmission::begin(),
            &current,
            2.0,
            CallBudget::default(),
            &mut ledger,
            Cancellation::default(),
            Arc::new(|_| true),
            |received, _| {
                checks += 1;
                assert_eq!(received, &current);
                Ok(())
            },
            Box::new(()),
            Box::new(()),
        )
        .unwrap();
    assert_eq!(checks, 2);
    assert_eq!(initial.metrics.instance_id, next.metrics.instance_id);
    let stale = rt
        .invoke(
            CallAdmission::begin(),
            &first,
            3.0,
            CallBudget::default(),
            &mut ledger,
            Cancellation::default(),
            Arc::new(|_| true),
            |received, _| {
                if received == &current {
                    Ok(())
                } else {
                    Err(())
                }
            },
            Box::new(()),
            Box::new(()),
        )
        .unwrap_err();
    assert_eq!(stale.kind, FailureKind::Permission);
    assert_eq!(rt.statistics().idle_instances, 0);
}

#[test]
fn engine_fuel_is_reset_and_exhausted_instance_is_retired() {
    let cert = certificate(Program::Identity);
    let id = identity(&cert);
    let mut ledger = ledger(&cert);
    let mut rt = runtime(&cert, ReuseMode::QualifiedOneSlot);
    let first = invoke(&mut rt, &id, 1.0, &mut ledger).unwrap();
    let failure = rt
        .invoke(
            CallAdmission::begin(),
            &id,
            1.0,
            CallBudget {
                engine_fuel: 1,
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
    assert_eq!(failure.kind, FailureKind::Fuel);
    assert_eq!(rt.statistics().idle_instances, 0);
    assert_ne!(
        invoke(&mut rt, &id, 2.0, &mut ledger)
            .unwrap()
            .metrics
            .instance_id,
        first.metrics.instance_id
    );
}

#[test]
fn formal_profile_name_does_not_qualify_hidden_memory_global_table_or_data() {
    let cert = certificate(Program::Identity);
    for kind in 0..4 {
        let mut rewritten = Module::new();
        for payload in wasmparser::Parser::new(0).parse_all(cert.original_bytes()) {
            let payload = payload.unwrap();
            if let Some((id, range)) = payload.as_section() {
                let start = usize::try_from(range.start).expect("section start fits usize");
                let end = usize::try_from(range.end).expect("section end fits usize");
                let data = cert
                    .original_bytes()
                    .get(start..end)
                    .expect("section range is inside the original module");
                rewritten.section(&RawSection { id, data });
                if id == 3 {
                    match kind {
                        0 => {
                            let mut memories = MemorySection::new();
                            memories.memory(MemoryType {
                                minimum: 1,
                                maximum: Some(1),
                                memory64: false,
                                shared: false,
                                page_size_log2: None,
                            });
                            rewritten.section(&memories);
                        }
                        1 => {
                            let mut globals = GlobalSection::new();
                            globals.global(
                                GlobalType {
                                    val_type: ValType::I32,
                                    mutable: true,
                                    shared: false,
                                },
                                &ConstExpr::i32_const(0),
                            );
                            rewritten.section(&globals);
                        }
                        2 => {
                            let mut tables = TableSection::new();
                            tables.table(TableType {
                                element_type: RefType::FUNCREF,
                                table64: false,
                                minimum: 1,
                                maximum: Some(1),
                                shared: false,
                            });
                            rewritten.section(&tables);
                        }
                        _ => {}
                    }
                }
            }
        }
        if kind == 3 {
            let mut data = DataSection::new();
            data.passive([1, 2, 3]);
            rewritten.section(&data);
        }
        assert!(
            pack_library(
                vec![PackageFile::new("code/number.wasm", rewritten.finish())],
                PackageFile::new("license.txt", b"stateful rejection".to_vec()),
                vec![]
            )
            .is_err(),
            "hidden state kind {kind} must be rejected by shared static authority"
        );
    }
}

#[test]
fn cancellation_inside_output_admission_never_constructs_or_enters_a_guest() {
    let cert = certificate(Program::Identity);
    let id = identity(&cert);
    let mut ledger = ledger(&cert);
    let mut rt = runtime(&cert, ReuseMode::QualifiedOneSlot);
    let cancel = Cancellation::default();
    let trigger = cancel.clone();
    let entered = Arc::new(AtomicUsize::new(0));
    let calls = entered.clone();
    let dropped = Arc::new(AtomicUsize::new(0));
    let marker = Credit(dropped.clone());
    let initial = ledger.initialization_remaining();
    let output = ledger.output_remaining_bytes();
    let failure = rt
        .invoke(
            CallAdmission::begin(),
            &id,
            1.0,
            CallBudget::default(),
            &mut ledger,
            cancel,
            Arc::new(move |charge| {
                let _ = &marker;
                match charge {
                    SyncCharge::Output(_) => trigger.cancel(),
                    SyncCharge::Execution(_) => {
                        calls.fetch_add(1, Ordering::AcqRel);
                    }
                    _ => {}
                }
                true
            }),
            |_, _| Ok(()),
            Box::new(()),
            Box::new(()),
        )
        .unwrap_err();
    assert_eq!(failure.kind, FailureKind::Cancelled);
    assert_eq!(failure.gas_used, 0);
    assert_eq!(entered.load(Ordering::Acquire), 0);
    assert_eq!(
        rt.statistics().instances_created,
        0,
        "closed original gate must stop before Store/Instance construction"
    );
    assert_eq!(dropped.load(Ordering::Acquire), 1);
    assert_eq!(rt.statistics().idle_instances, 0);
    assert_eq!(
        ledger.initialization_remaining(),
        initial - u64::from(cert.initialization_units())
    );
    assert_eq!(
        ledger.output_remaining_bytes(),
        output - 8,
        "prepaid work/output is not refunded"
    );
}

#[test]
fn shared_prelinked_code_keeps_fresh_instances_and_scopes_independent() {
    let cert = certificate(Program::Identity);
    let prepared = Arc::new(PreparedSyncCode::compile(&cert).unwrap());
    let first = identity(&cert);
    let second = CallIdentity::new(&cert, [9; 96], [8; 48], 2).unwrap();
    let mut a = NativeSyncRuntime::from_prepared(prepared.clone(), first.clone(), ReuseMode::Fresh)
        .unwrap();
    let mut b =
        NativeSyncRuntime::from_prepared(prepared, second.clone(), ReuseMode::Fresh).unwrap();
    assert_eq!(a.statistics().instances_created, 0);
    assert_eq!(b.statistics().instances_created, 0);
    let mut a_ledger = ledger(&cert);
    let mut b_ledger = ledger(&cert);
    let a_first = invoke(&mut a, &first, 3.0, &mut a_ledger).unwrap();
    let b_first = invoke(&mut b, &second, 7.0, &mut b_ledger).unwrap();
    let a_second = invoke(&mut a, &first, 4.0, &mut a_ledger).unwrap();
    let b_second = invoke(&mut b, &second, 8.0, &mut b_ledger).unwrap();
    assert_eq!([a_first.value(), a_second.value()], [3.0, 4.0]);
    assert_eq!([b_first.value(), b_second.value()], [7.0, 8.0]);
    assert_ne!(a_first.metrics.instance_id, a_second.metrics.instance_id);
    assert_ne!(b_first.metrics.instance_id, b_second.metrics.instance_id);
    for result in [&a_first, &a_second, &b_first, &b_second] {
        assert!(!result.metrics.reused);
    }
    assert_eq!(
        invoke(&mut a, &second, 5.0, &mut a_ledger)
            .unwrap_err()
            .kind,
        FailureKind::Identity
    );
    assert_eq!(
        invoke(&mut b, &first, 9.0, &mut b_ledger).unwrap_err().kind,
        FailureKind::Identity
    );
    for runtime in [&a, &b] {
        assert_eq!(runtime.statistics().instances_created, 2);
        assert_eq!(runtime.statistics().instances_discarded, 2);
        assert_eq!(runtime.statistics().idle_instances, 0);
    }
}

#[test]
fn shared_prelinked_callbacks_use_only_the_current_store_meter_frame() {
    let cert = certificate(Program::Identity);
    let prepared = Arc::new(PreparedSyncCode::compile(&cert).unwrap());
    let first = identity(&cert);
    let second = CallIdentity::new(&cert, [9; 96], [8; 48], 2).unwrap();
    let mut a = NativeSyncRuntime::from_prepared(prepared.clone(), first.clone(), ReuseMode::Fresh)
        .unwrap();
    let mut b =
        NativeSyncRuntime::from_prepared(prepared, second.clone(), ReuseMode::Fresh).unwrap();
    let rejected_charges = Arc::new(AtomicUsize::new(0));
    let released_meter = Arc::new(AtomicUsize::new(0));
    let rejected = rejected_charges.clone();
    let marker = Credit(released_meter.clone());
    let mut a_ledger = ledger(&cert);
    let denied = a
        .invoke(
            CallAdmission::begin(),
            &first,
            3.0,
            CallBudget::default(),
            &mut a_ledger,
            Cancellation::default(),
            Arc::new(move |charge| {
                let _ = &marker;
                if matches!(charge, SyncCharge::Execution(_)) {
                    rejected.fetch_add(1, Ordering::AcqRel);
                    false
                } else {
                    true
                }
            }),
            |_, _| Ok(()),
            Box::new(()),
            Box::new(()),
        )
        .unwrap_err();
    assert_eq!(denied.kind, FailureKind::Budget);
    assert_eq!(rejected_charges.load(Ordering::Acquire), 1);
    assert_eq!(
        released_meter.load(Ordering::Acquire),
        1,
        "prepared imports must not retain the failed invocation's meter"
    );
    let accepted_charges = Arc::new(AtomicUsize::new(0));
    let accepted = accepted_charges.clone();
    let mut b_ledger = ledger(&cert);
    let result = b
        .invoke(
            CallAdmission::begin(),
            &second,
            7.0,
            CallBudget::default(),
            &mut b_ledger,
            Cancellation::default(),
            Arc::new(move |charge| {
                if let SyncCharge::Execution(n) = charge {
                    accepted.fetch_add(n as usize, Ordering::AcqRel);
                }
                true
            }),
            |_, _| Ok(()),
            Box::new(()),
            Box::new(()),
        )
        .unwrap();
    assert_eq!(result.value(), 7.0);
    assert_eq!(
        accepted_charges.load(Ordering::Acquire),
        result.metrics.gas_used as usize
    );
    assert!(result.metrics.gas_used > 0);
    let recovered = invoke(&mut a, &first, 4.0, &mut a_ledger).unwrap();
    assert_eq!(recovered.value(), 4.0);
    assert_eq!(
        rejected_charges.load(Ordering::Acquire),
        1,
        "neither another scope nor a later call may invoke the old meter"
    );
    assert_eq!(a.statistics().instances_created, 2);
    assert_eq!(b.statistics().instances_created, 1);
    assert_eq!(a.statistics().idle_instances, 0);
    assert_eq!(b.statistics().idle_instances, 0);
}
