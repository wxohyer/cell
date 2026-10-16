use cell_blueprint_function::{buffer::*, *};
use std::collections::BTreeMap;
fn spec() -> CallableSpec {
    CallableSpec {
        host_context: None,
        id: "buffer".into(),
        version: "1.0.0".into(),
        name: "Buffer".into(),
        category: "Test".into(),
        description: "".into(),
        effect: CallableEffect::Compute,
        call_kind: CallableKind::Task,
        determinism: CallableDeterminism::InputDeterministic,
        query_epoch: QueryEpoch::None,
        state_model: CallableStateModel::Invocation,
        inputs: vec![CallablePortSpec {
            key: "input".into(),
            name: "Input".into(),
            value_type: ScalarType::Bytes,
            default: None,
            constraints: ScalarConstraints::Bytes { max_bytes: 16 },
        }],
        parameters: vec![],
        outputs: vec![CallablePortSpec {
            key: "output".into(),
            name: "Output".into(),
            value_type: ScalarType::Bytes,
            default: None,
            constraints: ScalarConstraints::Bytes { max_bytes: 16 },
        }],
        capabilities: vec![],
        errors: vec![CallableErrorSpec {
            code: "org.example.buffer.codec".into(),
            name: "Codec".into(),
            description: "".into(),
            retryable: false,
        }],
    }
}
fn args(data: Vec<u8>) -> cell_blueprint_function::buffer::CallArguments {
    cell_blueprint_function::buffer::CallArguments {
        inputs: [("input".into(), InputValue::Bytes(data))].into(),
        parameters: BTreeMap::new(),
    }
}
#[test]
fn contexts_reject_foreign_tokens_and_keep_inputs_readonly_outputs_owned_sealed() {
    let mut a = HostCall::prepare(&spec(), args(vec![0, 1, 255]), Default::default()).unwrap();
    let mut b = HostCall::prepare(&spec(), args(vec![4]), Default::default()).unwrap();
    let (mut ctx_a, values_a) = BufferContext::for_host(&mut a).unwrap();
    let (mut ctx_b, _) = BufferContext::for_host(&mut b).unwrap();
    let input = values_a.get::<Bytes>("input").unwrap();
    assert!(ctx_b.len(&input).is_err());
    assert!(ctx_b.read(&input, 0, &mut [0]).is_err());
    assert!(ctx_a.write(&input, &[3]).is_err());
    assert!(ctx_a.seal(&input).is_err());
    let output = ctx_a.create(3).unwrap();
    assert!(ctx_a.read(&output, 0, &mut [0]).is_err());
    ctx_a.write(&output, &[0, 1, 255]).unwrap();
    assert!(ctx_a.write(&output, &[2]).is_err());
    ctx_a.seal(&output).unwrap();
    assert!(ctx_a.write(&output, &[]).is_err());
    assert!(ctx_a.seal(&output).is_err());
    assert!(ctx_b.write(&output, &[1]).is_err());
    let other = ctx_b.create(0).unwrap();
    ctx_b.write(&other, &[]).unwrap();
    ctx_b.seal(&other).unwrap();
}
#[test]
fn complete_tuple_validation_is_atomic_exact_and_single_use() {
    let mut host = HostCall::prepare(&spec(), args(vec![]), Default::default()).unwrap();
    let slot = host.create_output(3).unwrap();
    host.write_output(slot, &[0, 255, 1]).unwrap();
    host.seal_output(slot).unwrap();
    let control =
        br#"{"wire_version":1,"outputs":{"output":{"kind":"bytes","slot":1,"length":3}}}"#;
    assert_eq!(
        host.complete(0, control).unwrap().buffers["output"],
        vec![0, 255, 1]
    );
    assert!(host.complete(0, control).is_err());
    for control in [br#"{"wire_version":1,"outputs":{"output":{"kind":"bytes","slot":0,"length":0}}}"#.as_slice(),br#"{"wire_version":1,"outputs":{"output":{"kind":"bytes","slot":257,"length":0}}}"#,br#"{"wire_version":1,"outputs":{"output":{"kind":"bytes","slot":1,"length":2}}}"#,br#"{"wire_version":1,"outputs":{"output":{"kind":"bytes","slot":1,"length":0},"extra":{"kind":"scalar","value":{"kind":"integer","value":"1"}}}}"#]{assert!(validate_completed(&spec(),0,control,[(1,vec![])].into(),Default::default()).is_err());}
}
#[test]
fn business_failure_drops_partial_buffers_without_requiring_seal_and_never_mints_system_kind() {
    let mut host = HostCall::prepare(&spec(), args(vec![]), Default::default()).unwrap();
    host.create_output(8).unwrap();
    let control =
        br#"{"wire_version":1,"error":{"code":"org.example.buffer.codec","message":"corrupt"}}"#;
    let error = host.complete(1, control).unwrap_err();
    assert_eq!(error.kind(), NodeErrorKind::Business);
    assert!(host.create_output(0).is_err());
    for code in ["cell.sdk.budget_exceeded", "org.example.buffer.other"] {
        let bytes = serde_json::to_vec(
            &serde_json::json!({"wire_version":1,"error":{"code":code,"message":"bad"}}),
        )
        .unwrap();
        assert_ne!(
            validate_completed(&spec(), 1, &bytes, BTreeMap::new(), Default::default())
                .unwrap_err()
                .kind(),
            NodeErrorKind::Business
        );
    }
}
#[test]
fn strict_requests_refuse_aliases_duplicate_fields_nulls_sequences_and_incomplete_groups() {
    let good = HostCall::prepare(&spec(), args(vec![]), Default::default()).unwrap();
    let text = String::from_utf8(good.control().to_vec()).unwrap();
    for bad in [
        text.replacen(
            "\"wire_version\":1",
            "\"wire_version\":1,\"wire_version\":1",
            1,
        ),
        text.replace("\"slot\":1", "\"slot\":0"),
        text.replace("\"slot\":1", "\"slot\":4294967295"),
        text.replace("\"length\":0", "\"length\":null"),
        "[1,{},{}]".into(),
        "{\"wire_version\":1,\"inputs\":{},\"parameters\":{}}".into(),
    ] {
        assert!(
            HostCall::from_wire(
                &spec(),
                bad.as_bytes(),
                [(1, vec![])].into(),
                Default::default()
            )
            .is_err()
        );
    }
    let mut extra = good.inputs().clone();
    extra.insert(2, vec![]);
    assert!(HostCall::from_wire(&spec(), good.control(), extra, Default::default()).is_err());
}
#[test]
fn physical_capacity_and_finite_copy_processing_calls_are_enforced() {
    let mut large_capacity = Vec::with_capacity(32);
    large_capacity.push(1);
    let limits = BufferLimits {
        block_bytes: 16,
        ..Default::default()
    };
    assert!(HostCall::prepare(&spec(), args(large_capacity), limits).is_err());
    let mut host = HostCall::prepare(
        &spec(),
        args(vec![1, 2, 3]),
        BufferLimits {
            chunk_bytes: 2,
            host_calls: 3,
            processing_bytes: 8,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(host.read_input(1, 0, &mut [0; 3]).is_err());
    assert_eq!(host.read_input(1, 1, &mut [0; 2]).unwrap(), 2);
    let slot = host.create_output(2).unwrap();
    host.write_output(slot, &[1, 2]).unwrap();
    assert!(host.seal_output(slot).is_err());
    assert!(
        BufferLimits {
            slots: 257,
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        BufferLimits {
            host_calls: 0,
            ..Default::default()
        }
        .validate()
        .is_err()
    );
}
#[test]
fn shared_completed_control_normalizes_number32_without_changing_buffer_identity() {
    let mut spec = spec();
    spec.outputs.push(CallablePortSpec {
        key: "rounded".into(),
        name: "Rounded".into(),
        value_type: ScalarType::Number32,
        default: None,
        constraints: ScalarConstraints::None,
    });
    let response=br#"{"wire_version":1,"outputs":{"output":{"kind":"bytes","slot":1,"length":0},"rounded":{"kind":"scalar","value":{"kind":"number","value":0.3}}}}"#;
    let validated =
        validate_completed_control(&spec, 0, response, &[(1, 0)].into(), Default::default())
            .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&validated).unwrap();
    assert_eq!(
        value["outputs"]["rounded"]["value"]["value"],
        f64::from(0.3f32)
    );
    assert_eq!(value["outputs"]["output"]["slot"], 1);
    assert_eq!(value["outputs"]["output"]["length"], 0);
}
