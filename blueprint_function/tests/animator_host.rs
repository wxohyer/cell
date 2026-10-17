use cell_blueprint_function::{
    animator_host::{self as host, GuestAnimatorRequest, GuestCall, GuestStep, HostAnimatorReply},
    *,
};
#[blueprint_function(
    id = "read",
    version = "1.0.0",
    impure,
    call = "task",
    host_context = "animator",
    capabilities("animator.get_phase"),
    outputs(value(id = "value"))
)]
fn read(ctx: OwnedTaskContext) -> BlueprintTask<f64> {
    ctx.animator_read()
}
#[blueprint_function(
    id = "write",
    version = "1.0.0",
    impure,
    call = "task",
    host_context = "animator",
    capabilities("animator.seek"),
    inputs(value(id = "value"))
)]
fn write(ctx: OwnedTaskContext, value: f64) -> BlueprintTask<()> {
    ctx.animator_seek(value)
}
blueprint_library! {id:"org.cell.test.animator_host",namespace:"8f2b2d63-63d0-4128-b466-d2b52bf95585",version:"1.0.0",guest:true,profile:"cell.host.animator.task.v1",functions:[read,write]}
fn args(value: Option<f64>) -> CallArguments {
    CallArguments {
        inputs: value
            .map(|v| [("value".into(), ScalarValue::Number(v))].into())
            .unwrap_or_default(),
        parameters: Default::default(),
    }
}
#[test]
fn real_factory_read_waits_for_typed_number_and_write_waits_for_ack() {
    let l = blueprint_guest_library().unwrap();
    for (entry, value) in [(0, None), (1, Some(0.75))] {
        let mut call = GuestCall::start(&l, entry, args(value)).unwrap();
        let GuestStep::Yield(req) = call.step(None).unwrap() else {
            panic!()
        };
        assert_eq!(req.seq, 1);
        assert_eq!(req.op, if entry == 0 { 4 } else { 5 });
        assert_eq!(req.value, value.unwrap_or(0.0));
        let GuestStep::Ready(result) = call
            .step(Some(HostAnimatorReply {
                seq: 1,
                status: 0,
                value: if entry == 0 { 0.75 } else { 0.0 },
            }))
            .unwrap()
        else {
            panic!()
        };
        let values = result.unwrap();
        if entry == 0 {
            assert_eq!(values.values()["value"], ScalarValue::Number(0.75));
        } else {
            assert!(values.values().is_empty());
        }
        assert!(call.step(None).is_err());
    }
}
#[test]
fn parent_system_failure_cannot_become_guest_business_or_success() {
    let l = blueprint_guest_library().unwrap();
    for status in 1..=6 {
        for entry in 0..=1 {
            let mut call = GuestCall::start(&l, entry, args((entry == 1).then_some(1.0))).unwrap();
            assert!(matches!(call.step(None).unwrap(), GuestStep::Yield(_)));
            let GuestStep::Ready(result) = call
                .step(Some(HostAnimatorReply {
                    seq: 1,
                    status,
                    value: 0.0,
                }))
                .unwrap()
            else {
                panic!()
            };
            let expected = match status {
                1 => NodeErrorKind::PermissionDenied,
                2 => NodeErrorKind::BudgetExceeded,
                3 => NodeErrorKind::Cancelled,
                4 => NodeErrorKind::ContextUnavailable,
                5 => NodeErrorKind::InvalidInput,
                _ => NodeErrorKind::InvalidContract,
            };
            assert_eq!(result.unwrap_err().kind(), expected);
        }
    }
}
#[test]
fn exact_capability_and_closed_wire_reject_target_smuggling() {
    let l = blueprint_guest_library().unwrap();
    let read = &l.spec().functions[0];
    let write = GuestAnimatorRequest {
        seq: 1,
        op: 5,
        value: 1.0,
    };
    assert!(host::validate_request(read, &write).is_err());
    for value in [f64::NAN, f64::INFINITY, -0.0] {
        assert!(
            GuestAnimatorRequest::decode(&GuestAnimatorRequest { value, ..write }.encode())
                .is_err()
        );
    }
    let mut bytes = write.encode();
    bytes[16] = 1;
    assert!(GuestAnimatorRequest::decode(&bytes).is_err());
    assert!(GuestAnimatorRequest::decode(&[0; 25]).is_err());
    let request = GuestAnimatorRequest {
        seq: 1,
        op: 4,
        value: 0.0,
    };
    assert!(
        host::validate_reply(
            &request,
            &HostAnimatorReply {
                seq: 1,
                status: 1,
                value: 1.0
            }
        )
        .is_err()
    );
    assert!(
        host::validate_reply(
            &write,
            &HostAnimatorReply {
                seq: 1,
                status: 0,
                value: 1.0
            }
        )
        .is_err()
    );
}
#[test]
fn raw_and_wire_are_distinct_from_progress_and_old_profiles() {
    let raw = blueprint_guest_record();
    let decoded = host::decode_raw_library(raw).unwrap();
    assert!(guest::decode_raw_library(raw).is_err());
    assert!(host_task::decode_raw_library(raw).is_err());
    assert!(public_number_host::decode_raw_library(raw).is_err());
    validate_wasm_library_profile(&decoded.library, ANIMATOR_TASK_WASM_PROFILE).unwrap();
    for profile in [
        SCALAR_WASM_PROFILE,
        BUFFER_WASM_PROFILE,
        TYPED_WASM_PROFILE,
        HOST_TASK_WASM_PROFILE,
    ] {
        assert!(validate_wasm_library_profile(&decoded.library, profile).is_err());
    }
    let spec = &decoded.library.functions[0];
    assert!(wire::encode_request(spec, &args(None), Default::default()).is_err());
    let wire = host::encode_request(spec, &args(None), Default::default()).unwrap();
    host::decode_request(spec, &wire, Default::default()).unwrap();
}
