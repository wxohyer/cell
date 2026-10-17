use super::*;
use cell_id::{IdGenerator, IdGeneratorExt};
fn owner(run: RunId) -> OwnerHandle {
    OwnerHandle {
        run,
        owner: cell_id::SystemIdGenerator.generate(),
        generation: 1,
    }
}
fn issuer() -> (BytesIssuer, OwnerHandle) {
    let run = cell_id::SystemIdGenerator.generate();
    let issuer = BytesIssuer::new(run, BytesLimits::default()).unwrap();
    let owner = owner(run);
    issuer.register_owner(owner).unwrap();
    (issuer, owner)
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn foreign_authority_and_complete_owner_identity_cannot_be_forged() {
    let (a, owner) = issuer();
    let b = BytesIssuer::new(owner.run, Default::default()).unwrap();
    b.register_owner(owner).unwrap();
    let lease = a.input(owner, b"secret").unwrap();
    assert_eq!(b.validate(owner, &lease), Err(BytesError::ForeignAuthority));
    let newer = OwnerHandle {
        generation: 2,
        ..owner
    };
    a.register_owner(newer).unwrap();
    assert_eq!(a.validate(newer, &lease), Err(BytesError::InvalidOwner));
    assert_eq!(a.pin(newer, &lease).unwrap_err(), BytesError::InvalidOwner);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn aliases_share_entity_and_retired_owner_keeps_only_existing_pins_readable() {
    let (a, owner) = issuer();
    let base = a.stats();
    let lease = a.input(owner, b"secret").unwrap();
    let copy = lease.clone();
    assert_eq!(a.stats().resident_bytes, 6);
    assert_eq!(a.stats().objects, 1);
    assert_eq!(a.stats().leases, 2);
    assert_eq!(lease, copy);
    assert_ne!(lease, a.input(owner, b"secret").unwrap());
    let pin = a.pin(owner, &lease).unwrap();
    a.retire_owner(owner);
    assert_eq!(a.validate(owner, &lease), Err(BytesError::Retired));
    assert_eq!(a.pin(owner, &lease).unwrap_err(), BytesError::Retired);
    assert_eq!(a.register_owner(owner), Err(BytesError::Retired));
    drop(lease);
    drop(copy);
    assert_eq!(a.stats().leases, 0);
    assert_eq!(a.stats().resident_bytes, 6);
    assert_eq!(pin.as_slice(), b"secret");
    drop(pin);
    assert_eq!(a.stats(), base);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn issuer_drop_retires_domain_without_freeing_running_guest_backing() {
    let (a, owner) = issuer();
    let lease = a.input(owner, b"running").unwrap();
    let pin = a.pin(owner, &lease).unwrap();
    let authority = Arc::downgrade(&a.authority);
    drop(a);
    drop(lease);
    let core = authority.upgrade().unwrap();
    assert!(!core.lock().active);
    assert_eq!(core.lock().stats.resident_bytes, 7);
    assert_eq!(pin.as_slice(), b"running");
    drop(pin);
    assert_eq!(core.lock().stats.resident_bytes, 0);
    drop(core);
    assert!(authority.upgrade().is_none());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn atomic_batch_failure_preserves_all_staging_then_retry_transfers_once() {
    let run = cell_id::SystemIdGenerator.generate();
    let owner = owner(run);
    let a = BytesIssuer::new(
        run,
        BytesLimits {
            resident_bytes: 4,
            ..Default::default()
        },
    )
    .unwrap();
    a.register_owner(owner).unwrap();
    let prior = a.input(owner, b"x").unwrap();
    let mut first = a.reserve_staging(owner, 2).unwrap();
    first.write(b"ab").unwrap();
    first.seal().unwrap();
    let mut second = a.reserve_staging(owner, 2).unwrap();
    second.write(b"cd").unwrap();
    second.seal().unwrap();
    let mut stages = vec![first, second];
    let before = a.stats();
    assert_eq!(
        a.transfer_batch(owner, &mut stages).unwrap_err(),
        BytesError::Limit("resident")
    );
    assert_eq!(a.stats(), before);
    assert_eq!(stages.len(), 2);
    drop(prior);
    let output = a.transfer_batch(owner, &mut stages).unwrap();
    assert!(stages.is_empty());
    assert_eq!(a.stats().resident_bytes, 4);
    assert_eq!(a.stats().staging_bytes, 0);
    assert_eq!(a.pin(owner, &output[1]).unwrap().as_slice(), b"cd");
    drop(output);
    assert_eq!(a.stats().objects, 0);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn second_invalid_output_and_retirement_do_not_partially_transfer() {
    let (a, owner) = issuer();
    let (b, foreign) = issuer();
    let mut x = a.reserve_staging(owner, 1).unwrap();
    x.write(b"a").unwrap();
    x.seal().unwrap();
    let mut y = b.reserve_staging(foreign, 1).unwrap();
    y.seal().unwrap();
    let mut stages = vec![x, y];
    let before = a.stats();
    assert_eq!(
        a.transfer_batch(owner, &mut stages).unwrap_err(),
        BytesError::ForeignAuthority
    );
    assert_eq!(a.stats(), before);
    stages.pop();
    a.retire_owner(owner);
    assert_eq!(
        a.transfer_batch(owner, &mut stages).unwrap_err(),
        BytesError::Retired
    );
    assert_eq!(a.stats(), before);
    drop(stages);
    assert_eq!(a.stats().staging_bytes, 0);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn staging_growth_bomb_copy_peak_and_pin_caps_are_preallocation_checks() {
    let run = cell_id::SystemIdGenerator.generate();
    let owner = owner(run);
    let a = BytesIssuer::new(
        run,
        BytesLimits {
            block_bytes: 4,
            staging_bytes: 4,
            peak_bytes: 1024,
            pins: 1,
            ..Default::default()
        },
    )
    .unwrap();
    a.register_owner(owner).unwrap();
    let baseline = a.stats();
    assert_eq!(
        a.reserve_staging(owner, 5).unwrap_err(),
        BytesError::Limit("block")
    );
    assert_eq!(a.stats(), baseline);
    let mut stage = a.reserve_staging(owner, 4).unwrap();
    assert_eq!(
        stage.write(b"12345"),
        Err(BytesError::Limit("staging write"))
    );
    assert_eq!(stage.len(), 0);
    stage.write(b"1234").unwrap();
    stage.seal().unwrap();
    assert!(stage.write(b"x").is_err());
    let lease = a
        .transfer_batch(owner, &mut vec![stage])
        .unwrap()
        .pop()
        .unwrap();
    let pin = a.pin(owner, &lease).unwrap();
    assert_eq!(a.pin(owner, &lease).unwrap_err(), BytesError::Limit("pins"));
    let before = a.stats();
    assert_eq!(
        a.reserve_copy(usize::MAX).unwrap_err(),
        BytesError::Limit("copy")
    );
    assert_eq!(a.stats(), before);
    assert_eq!(a.reserve_copy(1024).unwrap_err(), BytesError::Limit("peak"));
    let copy = a.reserve_copy(100).unwrap();
    assert_eq!(a.stats().copy_bytes, 100);
    drop(copy);
    assert_eq!(a.stats(), before);
    drop(pin);
    drop(lease);
    assert_eq!(a.stats(), baseline);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn bytes_values_never_cast_to_dynamic_or_scalar_and_debug_is_content_free() {
    let (a, owner) = issuer();
    let value = crate::Value::Bytes(a.input(owner, b"secret body").unwrap());
    for ty in [
        crate::ValueType::Any,
        crate::ValueType::None,
        crate::ValueType::Str,
        crate::ValueType::Text,
        crate::ValueType::Object,
        crate::ValueType::Int,
    ] {
        assert!(!ty.can_cast_from(&crate::ValueType::Bytes));
        assert_eq!(value.cast_to(&ty), None);
    }
    assert!(value.cast_to(&crate::ValueType::Bytes).is_some());
    assert!(!format!("{value:?}").contains("secret"));
    assert_eq!(value.to_string_lossy(), "<bytes: 11 bytes>");
    let cost = crate::visit_value(&value, Default::default(), |_| Ok(())).unwrap();
    assert_eq!(cost.logical_bytes, 11);
    assert_eq!(cost.bytes, std::mem::size_of::<crate::Value>());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn exact_eight_mebibyte_input_and_finite_default_store_are_enforced() {
    let (a, owner) = issuer();
    let data = vec![0; 8 * 1024 * 1024];
    let mut leases = Vec::new();
    for _ in 0..4 {
        leases.push(a.input(owner, &data).unwrap());
    }
    assert_eq!(a.stats().resident_bytes, 32 * 1024 * 1024);
    let before = a.stats();
    assert_eq!(
        a.input(owner, b"x").unwrap_err(),
        BytesError::Limit("resident")
    );
    assert_eq!(a.stats(), before);
    drop(leases);
    assert_eq!(a.stats().resident_bytes, 0);
    assert_eq!(
        a.reserve_staging(owner, data.len() + 1).unwrap_err(),
        BytesError::Limit("block")
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn zero_length_objects_and_unsealed_batch_are_still_bounded_and_atomic() {
    let run = cell_id::SystemIdGenerator.generate();
    let owner = owner(run);
    let a = BytesIssuer::new(
        run,
        BytesLimits {
            objects: 1,
            ..Default::default()
        },
    )
    .unwrap();
    a.register_owner(owner).unwrap();
    let baseline = a.stats();
    let stage = a.reserve_staging(owner, 0).unwrap();
    assert_eq!(
        a.reserve_staging(owner, 0).unwrap_err(),
        BytesError::Limit("objects")
    );
    let mut stages = vec![stage];
    let staged = a.stats();
    assert_eq!(
        a.transfer_batch(owner, &mut stages).unwrap_err(),
        BytesError::Unsealed
    );
    assert_eq!(a.stats(), staged);
    stages[0].seal().unwrap();
    let lease = a.transfer_batch(owner, &mut stages).unwrap().pop().unwrap();
    assert!(lease.is_empty());
    assert_eq!(a.stats().objects, 1);
    assert_eq!(a.stats().metadata_bytes, staged.metadata_bytes);
    drop(lease);
    assert_eq!(a.stats(), baseline);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn compound_aliases_charge_each_processing_visit_but_one_resident_payload() {
    use crate::*;
    let (a, owner) = issuer();
    let source = DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: owner.owner.into_raw(),
            resource: cell_id::SystemIdGenerator.next_raw(),
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [1; 32],
            },
        },
        definition: cell_id::SystemIdGenerator.generate(),
    };
    let ty = TypeKey {
        source: source.into(),
        id: cell_id::SystemIdGenerator.generate(),
    };
    let table = TypeTable::from([(
        ty.clone(),
        CompiledTypeDeclaration::Array {
            element_numeric: None,
            element: ValueType::Bytes,
            max_items: 4,
        },
    )]);
    let data = vec![7; 8 * 1024 * 1024];
    let lease = a.input(owner, &data).unwrap();
    let value = Value::Array(
        TypedArrayValue::new(
            &table,
            ty.clone(),
            vec![Value::Bytes(lease.clone()), Value::Bytes(lease.clone())],
        )
        .unwrap(),
    );
    let cost = visit_value(&value, Default::default(), |value| {
        if let Value::Bytes(bytes) = value {
            a.validate(owner, bytes).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(cost.logical_bytes, 16 * 1024 * 1024);
    assert!(cost.bytes < 1024);
    assert_eq!(a.stats().resident_bytes, 8 * 1024 * 1024);
    assert!(
        TypedArrayValue::new(
            &table,
            ty,
            vec![
                Value::Bytes(lease.clone()),
                Value::Bytes(lease.clone()),
                Value::Bytes(lease.clone())
            ]
        )
        .is_err()
    );
    let budget = crate::run_support::RunBudget::default();
    for _ in 0..8 {
        budget.process_value(&value).unwrap();
    }
    assert_eq!(budget.remaining_bytes_processing(), 0);
    assert!(budget.process_value(&Value::Bytes(lease)).is_err());
    assert_eq!(budget.remaining_bytes(), 16 * 1024 * 1024);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn nonfinite_or_oversize_configuration_is_rejected_before_issuer_install() {
    for limits in [
        BytesLimits {
            block_bytes: usize::MAX,
            ..Default::default()
        },
        BytesLimits {
            resident_bytes: usize::MAX,
            ..Default::default()
        },
        BytesLimits {
            staging_bytes: usize::MAX,
            ..Default::default()
        },
        BytesLimits {
            peak_bytes: usize::MAX,
            ..Default::default()
        },
        BytesLimits {
            objects: usize::MAX,
            ..Default::default()
        },
        BytesLimits {
            pins: usize::MAX,
            ..Default::default()
        },
        BytesLimits {
            block_bytes: 0,
            ..Default::default()
        },
        BytesLimits {
            peak_bytes: 1,
            ..Default::default()
        },
    ] {
        assert_eq!(
            BytesIssuer::new(cell_id::SystemIdGenerator.generate(), limits).unwrap_err(),
            BytesError::InvalidLimits
        );
    }
    let (a, owner) = issuer();
    let before = a.stats();
    assert_eq!(
        a.reserve_staging(owner, 8 * 1024 * 1024 + 1).unwrap_err(),
        BytesError::Limit("block")
    );
    assert_eq!(a.stats(), before);
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn cancelled_fake_worker_retains_input_until_acknowledged_exit() {
    let (a, owner) = issuer();
    let lease = a.input(owner, b"worker data").unwrap();
    let pin = a.pin(owner, &lease).unwrap();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let (stop_tx, stop_rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        ready_tx.send(()).unwrap();
        stop_rx.recv().unwrap();
        assert_eq!(pin.as_slice(), b"worker data");
    });
    ready_rx.recv().unwrap();
    a.retire();
    drop(lease);
    assert_eq!(a.stats().resident_bytes, 11);
    assert_eq!(a.stats().pins, 1);
    stop_tx.send(()).unwrap();
    worker.join().unwrap();
    assert_eq!(a.stats().resident_bytes, 0);
    assert_eq!(a.stats().pins, 0);
}
