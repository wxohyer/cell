use cell_blueprint_function::{
    wire::{self, WireLimits},
    *,
};
use serde_json::{Value, json};

fn spec() -> CallableSpec {
    CallableSpec {
        host_context: None,
        id: "task".into(),
        version: "1.0.0".into(),
        name: "Task".into(),
        category: "Tests".into(),
        description: String::new(),
        effect: CallableEffect::Compute,
        call_kind: CallableKind::Task,
        determinism: CallableDeterminism::InputDeterministic,
        query_epoch: QueryEpoch::None,
        state_model: CallableStateModel::Invocation,
        inputs: vec![
            CallablePortSpec {
                key: "value".into(),
                name: "Value".into(),
                value_type: ScalarType::Integer,
                default: None,
                constraints: ScalarConstraints::None,
            },
            CallablePortSpec {
                key: "text".into(),
                name: "Text".into(),
                value_type: ScalarType::String,
                default: Some(blueprint_definition::AuthorValue::String("默认".into())),
                constraints: ScalarConstraints::String { max_bytes: 32 },
            },
            CallablePortSpec {
                key: "ratio".into(),
                name: "Ratio".into(),
                value_type: ScalarType::Number,
                default: Some(blueprint_definition::AuthorValue::Number(-0.0)),
                constraints: ScalarConstraints::Number {
                    min: Some(0.0),
                    max: Some(1.0),
                },
            },
        ],
        parameters: vec![CallableParameterSpec {
            key: "count".into(),
            name: "Count".into(),
            value_type: ScalarType::Integer,
            default: Some(blueprint_definition::AuthorValue::Integer(2)),
            constraints: ScalarConstraints::Integer {
                min: Some(0),
                max: Some(10),
            },
        }],
        outputs: vec![
            CallablePortSpec {
                key: "original".into(),
                name: "Original".into(),
                value_type: ScalarType::Integer,
                default: None,
                constraints: ScalarConstraints::None,
            },
            CallablePortSpec {
                key: "ratio_result".into(),
                name: "Ratio".into(),
                value_type: ScalarType::Number,
                default: None,
                constraints: ScalarConstraints::None,
            },
            CallablePortSpec {
                key: "text_result".into(),
                name: "Text".into(),
                value_type: ScalarType::String,
                default: None,
                constraints: ScalarConstraints::String { max_bytes: 32 },
            },
        ],
        capabilities: vec![],
        errors: vec![CallableErrorSpec {
            code: "org.example.test.rejected".into(),
            name: "Rejected".into(),
            description: String::new(),
            retryable: false,
        }],
    }
}

fn arguments(value: i64) -> CallArguments {
    CallArguments {
        inputs: [("value".into(), ScalarValue::Integer(value))].into(),
        parameters: Default::default(),
    }
}
fn request() -> Vec<u8> {
    wire::encode_request(&spec(), &arguments(1), Default::default()).unwrap()
}

#[test]
fn host_expands_defaults_and_guest_requires_the_exact_complete_grouped_set() {
    let spec = spec();
    for value in [
        i64::MIN,
        i64::MAX,
        9_007_199_254_740_993,
        -9_007_199_254_740_993,
    ] {
        let encoded = wire::encode_request(&spec, &arguments(value), Default::default()).unwrap();
        let tree: Value = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(tree["inputs"]["value"]["value"], value.to_string());
        let decoded = wire::decode_request(&spec, &encoded, Default::default()).unwrap();
        assert_eq!(decoded.inputs["value"], ScalarValue::Integer(value));
        assert_eq!(decoded.inputs["text"], ScalarValue::String("默认".into()));
        assert_eq!(decoded.parameters["count"], ScalarValue::Integer(2));
        let ScalarValue::Number(ratio) = decoded.inputs["ratio"] else {
            panic!()
        };
        assert_eq!(ratio.to_bits(), 0);
        let mut incomplete = tree;
        incomplete["inputs"].as_object_mut().unwrap().remove("text");
        assert!(
            wire::decode_request(
                &spec,
                &serde_json::to_vec(&incomplete).unwrap(),
                Default::default()
            )
            .is_err()
        );
    }
}

#[test]
fn duplicate_unknown_sequence_null_and_numeric_aliases_are_rejected_without_value_tree() {
    let valid = String::from_utf8(request()).unwrap();
    let cases = [
        valid.replacen(
            "\"wire_version\":1",
            "\"wire_version\":1,\"wire_version\":1",
            1,
        ),
        valid.replacen(
            "\"inputs\":{",
            "\"inputs\":{\"value\":{\"kind\":\"integer\",\"value\":\"1\"},",
            1,
        ),
        valid.replacen(
            "\"parameters\":{",
            "\"parameters\":{\"count\":{\"kind\":\"integer\",\"value\":\"2\"},",
            1,
        ),
        valid.replacen(
            "\"kind\":\"integer\"",
            "\"kind\":\"integer\",\"kind\":\"integer\"",
            1,
        ),
        valid.replacen("\"wire_version\":1", "\"wire_version\":2", 1),
        valid.replacen("\"wire_version\":1", "\"wire_version\":1.0", 1),
        valid.replacen("\"wire_version\":1", "\"wire_version\":\"1\"", 1),
        valid.replacen("\"wire_version\":1", "\"unknown\":0,\"wire_version\":1", 1),
        valid.replacen("\"value\":\"1\"", "\"value\":1", 1),
        valid.replacen("\"value\":\"1\"", "\"value\":\"01\"", 1),
        valid.replacen("\"value\":\"1\"", "\"value\":\"+1\"", 1),
        valid.replacen("\"value\":\"1\"", "\"value\":\"-0\"", 1),
        valid.replacen("\"value\":\"1\"", "\"value\":null", 1),
        "[1,{},{}]".into(),
        "{\"wire_version\":1,\"inputs\":[],\"parameters\":{}}".into(),
    ];
    for case in cases {
        assert!(
            wire::decode_request(&spec(), case.as_bytes(), Default::default()).is_err(),
            "accepted {case}"
        );
    }
    let mut wrong_group: Value = serde_json::from_slice(valid.as_bytes()).unwrap();
    let value = wrong_group["parameters"]
        .as_object_mut()
        .unwrap()
        .remove("count")
        .unwrap();
    wrong_group["inputs"]["count"] = value;
    assert!(
        wire::decode_request(
            &spec(),
            &serde_json::to_vec(&wrong_group).unwrap(),
            Default::default()
        )
        .is_err()
    );
}

#[test]
fn response_roundtrip_checks_every_output_and_normalizes_negative_zero() {
    let spec = spec();
    let outputs = OwnedOutputs::from_return(
        (i64::MAX, -0.0, "你好".to_owned()),
        &["original", "ratio_result", "text_result"],
    )
    .unwrap();
    let (status, bytes) = wire::encode_response(&spec, Ok(outputs), Default::default()).unwrap();
    assert_eq!(status, 0);
    let result = wire::decode_response(&spec, status, &bytes, Default::default()).unwrap();
    assert_eq!(result.values()["original"], ScalarValue::Integer(i64::MAX));
    let ScalarValue::Number(value) = result.values()["ratio_result"] else {
        panic!()
    };
    assert_eq!(value.to_bits(), 0);
    let mut partial: Value = serde_json::from_slice(&bytes).unwrap();
    partial["outputs"]
        .as_object_mut()
        .unwrap()
        .remove("text_result");
    assert!(
        wire::decode_response(
            &spec,
            0,
            &serde_json::to_vec(&partial).unwrap(),
            Default::default()
        )
        .is_err()
    );
    let mut wrong: Value = serde_json::from_slice(&bytes).unwrap();
    wrong["outputs"]["original"] = json!({"kind":"number","value":1});
    assert!(
        wire::decode_response(
            &spec,
            0,
            &serde_json::to_vec(&wrong).unwrap(),
            Default::default()
        )
        .is_err()
    );
    assert!(wire::decode_response(&spec, 2, &bytes, Default::default()).is_err());
    assert!(wire::decode_response(&spec, 1, &bytes, Default::default()).is_err());
}

#[test]
fn only_declared_business_codes_cross_the_error_wire_boundary() {
    let spec = spec();
    let result =
        Err(NodeError::business("org.example.test.rejected", "明确拒绝").with_field("count"));
    let (status, bytes) = wire::encode_response(&spec, result, Default::default()).unwrap();
    assert_eq!(status, 1);
    let error = wire::decode_response(&spec, status, &bytes, Default::default()).unwrap_err();
    assert_eq!(error.kind(), NodeErrorKind::Business);
    assert_eq!(error.field(), Some("count"));
    for error in [
        json!({"code":"cell.sdk.permission_denied","message":"claim"}),
        json!({"code":"org.example.test.rejected","message":"claim","kind":"permission_denied"}),
        json!({"code":"org.example.test.rejected","message":"claim","field":null}),
        json!({"code":"org.example.test.rejected","message":"claim","field":"foreign"}),
    ] {
        let bytes = serde_json::to_vec(&json!({"wire_version":1,"error":error})).unwrap();
        let error = wire::decode_response(&spec, 1, &bytes, Default::default()).unwrap_err();
        assert_ne!(error.kind(), NodeErrorKind::Business);
        assert_ne!(error.kind(), NodeErrorKind::PermissionDenied);
    }
    assert!(
        wire::encode_response(
            &spec,
            Err(NodeError::invalid_input("SDK failure")),
            Default::default()
        )
        .is_err()
    );
}

#[test]
fn byte_depth_utf8_and_string_limits_are_enforced_before_acceptance() {
    let bytes = request();
    assert!(
        wire::decode_request(
            &spec(),
            &bytes,
            WireLimits {
                request_bytes: bytes.len() - 1,
                ..Default::default()
            }
        )
        .is_err()
    );
    assert!(
        wire::decode_request(
            &spec(),
            &bytes,
            WireLimits {
                max_depth: 2,
                ..Default::default()
            }
        )
        .is_err()
    );
    assert!(wire::decode_request(&spec(), &[0xff], Default::default()).is_err());
    let mut arguments = arguments(1);
    arguments
        .inputs
        .insert("text".into(), ScalarValue::String("你好".into()));
    assert!(
        wire::encode_request(
            &spec(),
            &arguments,
            WireLimits {
                string_bytes: 5,
                ..Default::default()
            }
        )
        .is_err()
    );
    let bytes = wire::encode_request(&spec(), &arguments, Default::default()).unwrap();
    assert!(
        wire::decode_request(
            &spec(),
            &bytes,
            WireLimits {
                string_bytes: 5,
                ..Default::default()
            }
        )
        .is_err()
    );
    let outputs = OwnedOutputs::from_return(
        (1i64, 0.0, String::new()),
        &["original", "ratio_result", "text_result"],
    )
    .unwrap();
    assert!(
        wire::encode_response(
            &spec(),
            Ok(outputs),
            WireLimits {
                response_bytes: 16,
                ..Default::default()
            }
        )
        .is_err()
    );
}

#[test]
fn protocol_does_not_reclassify_functions_or_grant_host_capabilities() {
    let mut function = spec();
    function.call_kind = CallableKind::Function;
    assert!(wire::encode_request(&function, &arguments(1), Default::default()).is_err());
    let mut query = spec();
    query.effect = CallableEffect::Query;
    query.capabilities.push("ui.get_value".into());
    assert!(wire::decode_request(&query, &request(), Default::default()).is_err());
}

#[test]
fn malformed_payload_cannot_amplify_unbounded_parser_diagnostics() {
    let mut value: Value = serde_json::from_slice(&request()).unwrap();
    value["wire_version"] = Value::String("untrusted-header-".repeat(256));
    let bytes = serde_json::to_vec(&value).unwrap();
    let error = wire::decode_request(
        &spec(),
        &bytes,
        WireLimits {
            error_bytes: 128,
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(error.message().len() < 128);
    assert_ne!(error.kind(), NodeErrorKind::Business);
}

#[test]
fn guest_cannot_declare_reserved_sdk_errors_as_business_codes() {
    let mut spec = spec();
    spec.errors[0].code = "cell.sdk.permission_denied".into();
    let bytes =
        br#"{"wire_version":1,"error":{"code":"cell.sdk.permission_denied","message":"claim"}}"#;
    let error = wire::decode_response(&spec, 1, bytes, Default::default()).unwrap_err();
    assert_eq!(error.kind(), NodeErrorKind::InvalidOutput);
    assert!(
        wire::encode_response(
            &spec,
            Err(NodeError::business("cell.sdk.permission_denied", "claim")),
            Default::default()
        )
        .is_err()
    );
}
