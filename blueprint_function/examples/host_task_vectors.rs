#[path = "host_task_guest.rs"]
mod guest;
use cell_blueprint_function::{host_task, *};
use std::collections::BTreeMap;
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn main() {
    let library = guest::blueprint_guest_library().unwrap();
    let spec = &library.spec().functions[0];
    print!(
        "{{\"profile\":\"{HOST_TASK_WASM_PROFILE}\",\"library\":\"org.cell.probe.host_task\",\"vectors\":["
    );
    for (i, n) in [1, 2, 31, 32, 100, 4096].into_iter().enumerate() {
        let args = CallArguments {
            inputs: BTreeMap::from([("iterations".into(), ScalarValue::Integer(n))]),
            parameters: BTreeMap::new(),
        };
        let request = host_task::encode_request(spec, &args, Default::default()).unwrap();
        let (sum, iterations) = guest::direct_sum(n);
        let result =
            OwnedOutputs::from_return((sum, iterations), &["sum", "completed_iterations"]).unwrap();
        let (status, response) =
            host_task::encode_response(spec, Ok(result), Default::default()).unwrap();
        if i > 0 {
            print!(",")
        }
        print!(
            "{{\"entry_key\":0,\"iterations\":{n},\"sum\":{sum},\"request_hex\":\"{}\",\"expected_status\":{status},\"expected_response_hex\":\"{}\"}}",
            hex(&request),
            hex(&response)
        );
    }
    println!("]}}");
}
