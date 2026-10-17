use cell_blueprint_function::{
    host_task::{self, GuestCall, GuestRequest, GuestStep, HostReply},
    *,
};
use std::collections::BTreeMap;
#[blueprint_function(
    id = "fold",
    version = "1.0.0",
    pure,
    call = "task",
    observations = true,
    capabilities("cell.host.progress"),
    inputs(n(id = "n")),
    outputs(value(id = "value"))
)]
fn fold(ctx: OwnedTaskContext, n: i64) -> BlueprintTask<i64> {
    ctx.finite_fold(
        n as u64,
        0i64,
        |_, s, _| {
            *s += 1;
            Ok(())
        },
        |s| s,
    )
    .with_progress("fold")
}
blueprint_library! {id:"org.cell.test.host_task",namespace:"61927cbb-a97d-4467-9577-fe230e3c92ca",version:"1.0.0",guest:true,profile:"cell.host.task.v1",functions:[fold]}
fn args() -> CallArguments {
    CallArguments {
        inputs: BTreeMap::from([("n".into(), ScalarValue::Integer(100))]),
        parameters: BTreeMap::new(),
    }
}
#[test]
fn actual_factory_acknowledgements_and_completion() {
    let l = blueprint_guest_library().unwrap();
    let mut c = GuestCall::start(&l, 0, args()).unwrap();
    let mut reply = None;
    let mut count = 0;
    loop {
        match c.step(reply.take()).unwrap() {
            GuestStep::Yield(r) => {
                count += 1;
                assert_eq!(r.seq, count);
                assert_eq!(r.total, 100);
                reply = Some(HostReply {
                    seq: r.seq,
                    status: 0,
                    ack_completed: r.completed,
                });
            }
            GuestStep::Ready(result) => {
                assert_eq!(
                    result.unwrap().values().get("value"),
                    Some(&ScalarValue::Integer(100))
                );
                break;
            }
        }
    }
    assert_eq!(count, 32);
    assert!(c.step(None).is_err());
}
#[test]
fn deny_duplicate_wrong_reply_are_terminal() {
    for mode in 0..4 {
        let l = blueprint_guest_library().unwrap();
        let mut c = GuestCall::start(&l, 0, args()).unwrap();
        let GuestStep::Yield(r) = c.step(None).unwrap() else {
            panic!()
        };
        let reply = match mode {
            0 => None,
            1 => Some(HostReply {
                seq: r.seq,
                status: 1,
                ack_completed: r.completed,
            }),
            2 => Some(HostReply {
                seq: r.seq + 1,
                status: 0,
                ack_completed: r.completed,
            }),
            _ => Some(HostReply {
                seq: r.seq,
                status: 0,
                ack_completed: r.completed + 1,
            }),
        };
        assert!(c.step(reply).is_err());
        assert!(c.step(None).is_err());
    }
}
#[test]
fn strict_layout_bounds() {
    let request = GuestRequest {
        seq: 1,
        op: 1,
        completed: 0,
        total: 100,
    };
    assert_eq!(GuestRequest::decode(&request.encode()).unwrap(), request);
    for r in [
        GuestRequest { seq: 0, ..request },
        GuestRequest { seq: 33, ..request },
        GuestRequest { op: 2, ..request },
        GuestRequest {
            total: 0,
            ..request
        },
        GuestRequest {
            completed: 101,
            ..request
        },
    ] {
        assert!(GuestRequest::decode(&r.encode()).is_err());
    }
    assert!(GuestRequest::decode(&[0; 25]).is_err());
    assert!(HostReply::decode(&[0; 16]).is_err());
}
#[test]
fn raw_and_wire_preserve_explicit_authority() {
    let raw = blueprint_guest_record();
    assert!(guest::decode_raw_library(raw).is_err());
    let decoded = host_task::decode_raw_library(raw).unwrap();
    let spec = &decoded.library.functions[0];
    assert_eq!(spec.capabilities, [HOST_PROGRESS_CAPABILITY]);
    assert!(wire::encode_request(spec, &args(), Default::default()).is_err());
    let encoded = host_task::encode_request(spec, &args(), Default::default()).unwrap();
    host_task::decode_request(spec, &encoded, Default::default()).unwrap();
    for profile in [SCALAR_WASM_PROFILE, BUFFER_WASM_PROFILE, TYPED_WASM_PROFILE] {
        assert!(validate_wasm_library_profile(&decoded.library, profile).is_err());
    }
    validate_wasm_library_profile(&decoded.library, HOST_TASK_WASM_PROFILE).unwrap();
    let mut library = decoded.library;
    for cap in [
        "cell.diagnostic.log",
        "cell.diagnostic.progress",
        "ui.public_property.write",
    ] {
        library.functions[0].capabilities = vec![cap.into()];
        assert!(validate_wasm_library_profile(&library, HOST_TASK_WASM_PROFILE).is_err());
    }
}
