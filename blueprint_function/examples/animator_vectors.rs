//! Independent parent Number/ack constants; expected results bypass guest Task
//! factory and continuation scheduling. Actual endpoints are tested in the App.
#[path = "animator_guest.rs"]
mod guest;
use cell_blueprint_function::{animator_host as host, *};
fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}
fn main() {
    let library = guest::blueprint_guest_library().unwrap();
    print!("{{\"profile\":\"{ANIMATOR_TASK_WASM_PROFILE}\",\"vectors\":[");
    for entry in 0..=1 {
        let read = entry == 0;
        let spec = &library.spec().functions[entry];
        let args = CallArguments {
            inputs: if read {
                Default::default()
            } else {
                [("seconds".into(), ScalarValue::Number(0.75))].into()
            },
            parameters: Default::default(),
        };
        let request = host::encode_request(spec, &args, Default::default()).unwrap();
        let host_request = host::GuestAnimatorRequest {
            seq: 1,
            op: if read { 4 } else { 5 },
            value: if read { 0.0 } else { 0.75 },
        };
        let reply = host::HostAnimatorReply {
            seq: 1,
            status: 0,
            value: if read { 0.25 } else { 0.0 },
        };
        let output = if read {
            OwnedOutputs::from_return(0.25f64, &["seconds"])
        } else {
            OwnedOutputs::from_return((), &[])
        }
        .unwrap();
        let (status, wire) = host::encode_response(spec, Ok(output), Default::default()).unwrap();
        if entry > 0 {
            print!(",")
        }
        print!(
            "{{\"entry_key\":{entry},\"request_hex\":\"{}\",\"host_request_hex\":\"{}\",\"host_reply_hex\":\"{}\",\"expected_status\":{status},\"expected_response_hex\":\"{}\"}}",
            hex(&request),
            hex(&host_request.encode()),
            hex(&reply.encode()),
            hex(&wire)
        );
    }
    println!("]}}");
}
