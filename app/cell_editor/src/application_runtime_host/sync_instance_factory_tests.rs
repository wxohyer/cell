//! Factory ownership tests use actual certified Native instances, no mock executor.
use super::*;
use cell_blueprint_function_wasm::sync_execution::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
#[path = "../../../../blueprint_function_wasm/tests/support/sync_pool_fixture.rs"]
mod e3;
fn owner() -> OwnerHandle {
    let mut ids = SequenceIdGenerator::new(931_000);
    OwnerHandle {
        run: ids.generate(),
        owner: ids.generate(),
        generation: 1,
    }
}
fn invoke(
    factory: &mut SyncInstanceFactory,
    code: Arc<PlatformCode>,
    identity: &CallIdentity,
    grant: FunctionExecutionGrant,
    cancel: Cancellation,
) -> Result<f64, FailureKind> {
    let mut lease = factory.checkout(code, identity, owner(), grant).unwrap();
    let result = lease.runtime.invoke(
        CallAdmission::begin(),
        identity,
        1.125,
        CallBudget::default(),
        &mut Ledger::new(50_000_000, 100_000, 1024).unwrap(),
        cancel,
        Arc::new(|_| true),
        |_, _| Ok(()),
        Box::new(()),
        Box::new(()),
    );
    factory.finish(lease, result.is_ok());
    result.map(|out| out.value()).map_err(|error| error.kind)
}
#[test]
fn invocation_changes_reuse_but_every_scope_dimension_and_grant_change_retires() {
    let release = e3::release(e3::Program::Identity);
    let code = Arc::new(PlatformCode::compile(&release.certificate).unwrap());
    let grant = FunctionExecutionGrant::approved();
    let initial =
        CallIdentity::new(&release.certificate, [1; 96], [2; 48], grant.generation()).unwrap();
    let mut factory = SyncInstanceFactory::new(ReuseMode::QualifiedOneSlot);
    invoke(
        &mut factory,
        code.clone(),
        &initial,
        grant.clone(),
        Cancellation::default(),
    )
    .unwrap();
    let mut invocation = *initial.owner();
    invocation[64..].fill(3);
    let next = CallIdentity::new(
        &release.certificate,
        invocation,
        *initial.source(),
        grant.generation(),
    )
    .unwrap();
    invoke(
        &mut factory,
        code.clone(),
        &next,
        grant.clone(),
        Cancellation::default(),
    )
    .unwrap();
    assert_eq!(
        (
            factory.statistics().instances_created,
            factory.statistics().instances_reused
        ),
        (1, 1)
    );
    let mut created = 1;
    // All Run/Owner/Instance IDs and both generations are retained, plus source48.
    for offset in [0, 16, 32, 40, 56] {
        let mut changed = invocation;
        changed[offset] = 7;
        let identity = CallIdentity::new(
            &release.certificate,
            changed,
            *initial.source(),
            grant.generation(),
        )
        .unwrap();
        invoke(
            &mut factory,
            code.clone(),
            &identity,
            grant.clone(),
            Cancellation::default(),
        )
        .unwrap();
        created += 1;
        assert_eq!(factory.statistics().instances_created, created);
    }
    for offset in [0, 16, 32] {
        let mut changed = *initial.source();
        changed[offset] = 8;
        let identity = CallIdentity::new(
            &release.certificate,
            invocation,
            changed,
            grant.generation(),
        )
        .unwrap();
        invoke(
            &mut factory,
            code.clone(),
            &identity,
            grant.clone(),
            Cancellation::default(),
        )
        .unwrap();
        created += 1;
        assert_eq!(factory.statistics().instances_created, created);
    }
    let renewed = FunctionExecutionGrant::approved();
    let identity = CallIdentity::new(
        &release.certificate,
        invocation,
        *initial.source(),
        renewed.generation(),
    )
    .unwrap();
    invoke(
        &mut factory,
        code,
        &identity,
        renewed.clone(),
        Cancellation::default(),
    )
    .unwrap();
    assert_eq!(factory.statistics().instances_created, created + 1);
    renewed.revoke();
    factory.retire_revoked();
    assert_eq!(factory.statistics().idle_instances, 0);
    assert_eq!(
        factory.statistics().instances_created,
        factory.statistics().instances_discarded
    );
}
#[test]
fn cancellation_cannot_put_a_borrowed_instance_back_in_the_app_slot() {
    let release = e3::release(e3::Program::Identity);
    let code = Arc::new(PlatformCode::compile(&release.certificate).unwrap());
    let grant = FunctionExecutionGrant::approved();
    let identity =
        CallIdentity::new(&release.certificate, [1; 96], [2; 48], grant.generation()).unwrap();
    let mut factory = SyncInstanceFactory::new(ReuseMode::QualifiedOneSlot);
    invoke(
        &mut factory,
        code.clone(),
        &identity,
        grant.clone(),
        Cancellation::default(),
    )
    .unwrap();
    assert_eq!(factory.statistics().idle_instances, 1);
    let cancelled = Cancellation::default();
    cancelled.cancel();
    assert_eq!(
        invoke(
            &mut factory,
            code.clone(),
            &identity,
            grant.clone(),
            cancelled
        ),
        Err(FailureKind::Cancelled)
    );
    assert_eq!(factory.statistics().idle_instances, 0);
    invoke(
        &mut factory,
        code,
        &identity,
        grant,
        Cancellation::default(),
    )
    .unwrap();
    assert_eq!(factory.statistics().instances_created, 2);
    factory.retire_owner(owner());
    assert_eq!(factory.statistics().idle_instances, 0);
}
