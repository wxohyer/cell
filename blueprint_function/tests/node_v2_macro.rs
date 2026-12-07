#![cfg(feature = "macros")]

use cell_blueprint_function::{
    blueprint_node,
    node_v2::{
        ExecutionMode, FrameLimits, FrameValue, NodeBusinessError, NodeCallOutcome, PortValueKind,
        decode_response_frame, encode_request_frame,
    },
};

#[blueprint_node(
    id = "com.acme.pid_step",
    category = "Control",
    mode = "sync_pure",
    errors = ["invalid_gain"]
)]
fn pid_step(target: f64, current: f64, kp: f64) -> Result<f64, NodeBusinessError> {
    if kp <= 0.0 {
        return Err(NodeBusinessError::new("invalid_gain", "kp must be > 0"));
    }
    Ok((target - current) * kp)
}

#[test]
fn blueprint_node_macro_generates_contract_and_binary_frame_invoker() {
    let contract = pid_step_contract();
    contract.validate().unwrap();
    assert_eq!(contract.id, "com.acme.pid_step");
    assert_eq!(contract.category, "Control");
    assert_eq!(contract.mode, ExecutionMode::SyncPure);
    assert_eq!(contract.inputs.len(), 3);
    assert_eq!(contract.inputs[0].name, "target");
    assert_eq!(contract.inputs[0].kind, PortValueKind::Float);
    assert_eq!(contract.outputs.len(), 1);
    assert_eq!(contract.error_codes, vec!["invalid_gain"]);

    let limits = FrameLimits::default();
    let ok_req = encode_request_frame(
        &[
            FrameValue::Float(10.0),
            FrameValue::Float(4.0),
            FrameValue::Float(0.5),
        ],
        limits,
    )
    .unwrap();
    let ok_resp = pid_step_invoke_frame(&ok_req).unwrap();
    assert_eq!(
        decode_response_frame(&ok_resp, limits).unwrap(),
        NodeCallOutcome::Ok(vec![FrameValue::Float(3.0)])
    );

    let err_req = encode_request_frame(
        &[
            FrameValue::Float(10.0),
            FrameValue::Float(4.0),
            FrameValue::Float(-1.0),
        ],
        limits,
    )
    .unwrap();
    let err_resp = pid_step_invoke_frame(&err_req).unwrap();
    assert_eq!(
        decode_response_frame(&err_resp, limits).unwrap(),
        NodeCallOutcome::BusinessError(NodeBusinessError::new("invalid_gain", "kp must be > 0"))
    );
}
