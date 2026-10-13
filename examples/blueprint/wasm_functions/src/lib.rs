//! The actual algorithms compiled once into the shared Native/Web guest.
//! Native vector generation calls these original Rust functions directly.

use cell_blueprint_function::{NodeError, NodeResult, blueprint_function, blueprint_library};

pub type ProbeInteger = i64;
pub type ProbeNumber = f64;
pub type ProbeText = String;
pub type ProbeBoolean = bool;
pub type PairResult = NodeResult<(ProbeInteger, ProbeInteger)>;

#[blueprint_function(
    id = "identity_i64",
    version = "1.0.0",
    name = "保留整数",
    category = "探针/数值",
    pure,
    call = "task",
    deterministic,
    inputs(value(id = "value")),
    outputs(result(id = "result"))
)]
pub fn identity_i64(value: ProbeInteger) -> ProbeInteger {
    value
}

#[blueprint_function(
    id = "lerp",
    version = "1.0.0",
    name = "线性插值",
    category = "探针/数值",
    pure,
    call = "task",
    deterministic,
    inputs(a(id = "a"), b(id = "b"), t(id = "t", default = 0.5)),
    outputs(result(id = "result"))
)]
pub fn lerp(a: ProbeNumber, b: ProbeNumber, t: ProbeNumber) -> ProbeNumber {
    a + (b - a) * t
}

#[blueprint_function(
    id = "concat",
    version = "1.0.0",
    name = "拼接文本",
    category = "探针/文本",
    pure,
    call = "task",
    deterministic,
    inputs(
        left(id = "left", max_bytes = 4096),
        right(id = "right", max_bytes = 4096)
    ),
    outputs(result(id = "result", max_bytes = 8192))
)]
pub fn concat(left: ProbeText, right: ProbeText) -> ProbeText {
    format!("{left}{right}")
}

#[blueprint_function(
    id = "pair",
    version = "1.0.0",
    name = "整数双输出",
    category = "探针/数值",
    pure,
    call = "task",
    deterministic,
    inputs(value(id = "value")),
    outputs(original(id = "original"), doubled(id = "doubled")),
    errors(integer_overflow(
        id = "integer_overflow",
        name = "整数溢出",
        description = "两倍结果超出 i64 范围。"
    ))
)]
pub fn pair(value: ProbeInteger) -> PairResult {
    let doubled = value.checked_mul(2).ok_or_else(|| {
        NodeError::business("org.cell.probe.integer_overflow", "两倍结果超出 i64 范围")
            .with_field("value")
    })?;
    Ok((value, doubled))
}

#[blueprint_function(
    id = "fail",
    version = "1.0.0",
    name = "声明失败",
    category = "探针/错误",
    pure,
    call = "task",
    deterministic,
    inputs(message(id = "message", max_bytes = 1024)),
    outputs(result(id = "result")),
    errors(rejected(
        id = "rejected",
        name = "预期拒绝",
        description = "用于验证声明业务错误的传递。"
    ))
)]
pub fn fail(message: ProbeText) -> NodeResult<ProbeText> {
    Err(NodeError::business("org.cell.probe.rejected", message).with_field("message"))
}

#[blueprint_function(
    id = "invert_bool",
    version = "1.0.0",
    name = "布尔取反",
    category = "探针/逻辑",
    pure,
    call = "task",
    deterministic,
    inputs(value(id = "value")),
    outputs(result(id = "result"))
)]
pub fn invert_bool(value: ProbeBoolean) -> ProbeBoolean {
    !value
}

#[blueprint_function(
    id = "unit",
    version = "1.0.0",
    name = "零输出任务",
    category = "探针/逻辑",
    pure,
    call = "task",
    deterministic
)]
pub fn unit() {}

// A tag alone does not export a function. The static record and dispatcher must
// contain exactly the explicit list below, not every tagged source item.
#[blueprint_function(
    id = "not_exported",
    version = "1.0.0",
    pure,
    call = "task",
    deterministic,
    outputs(result(id = "result"))
)]
pub fn not_exported() -> i64 {
    999
}

blueprint_library! {
    id: "org.cell.probe",
    namespace: "bb1f0127-d977-4f44-995a-82b5dba0f117",
    version: "1.0.0",
    name: "Cell 标量 WASM 探针",
    description: "相同算法与静态类型记录用于 Native/Web 实际执行验收。",
    guest: true,
    functions: [identity_i64,lerp,concat,pair,fail,invert_bool,unit],
}

#[cfg(not(target_arch = "wasm32"))]
pub fn probe_vectors() -> NodeResult<serde_json::Value> {
    use cell_blueprint_function::{CallArguments, OwnedOutputs, ScalarValue, wire};
    use serde_json::{Value, json};
    let library = blueprint_guest_library()?;
    let mut cases = Vec::new();
    let mut add = |name: &str,
                   function_id: &str,
                   inputs: Vec<(&str, ScalarValue)>,
                   direct: NodeResult<OwnedOutputs>|
     -> NodeResult<()> {
        let spec = library
            .spec()
            .functions
            .iter()
            .find(|spec| spec.id == function_id)
            .unwrap();
        let arguments = CallArguments {
            inputs: inputs
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value))
                .collect(),
            parameters: Default::default(),
        };
        let request = wire::encode_request(spec, &arguments, Default::default())?;
        let (status, expected) = wire::encode_response(spec, direct, Default::default())?;
        let request: Value = serde_json::from_slice(&request).unwrap();
        let expected: Value = serde_json::from_slice(&expected).unwrap();
        let mut case = json!({"name":name,"function_id":function_id,"request":request});
        if status == 0 {
            case["expected"] = expected;
        } else {
            case["expected_error"] = expected["error"]["code"].clone();
            case["expected_error_wire"] = expected;
        }
        cases.push(case);
        Ok(())
    };
    for (name, value) in [
        ("i64-min", i64::MIN),
        ("i64-max", i64::MAX),
        ("i64-before-js-boundary", 9_007_199_254_740_991),
        ("i64-after-js-boundary", 9_007_199_254_740_993),
        ("i64-negative-after-js-boundary", -9_007_199_254_740_993),
    ] {
        add(
            name,
            "identity_i64",
            vec![("value", ScalarValue::Integer(value))],
            OwnedOutputs::from_return(identity_i64(value), &["result"]),
        )?;
    }
    add(
        "lerp-default",
        "lerp",
        vec![
            ("a", ScalarValue::Number(2.0)),
            ("b", ScalarValue::Number(10.0)),
        ],
        OwnedOutputs::from_return(lerp(2.0, 10.0, 0.5), &["result"]),
    )?;
    add(
        "negative-zero",
        "lerp",
        vec![
            ("a", ScalarValue::Number(-0.0)),
            ("b", ScalarValue::Number(0.0)),
            ("t", ScalarValue::Number(0.0)),
        ],
        OwnedOutputs::from_return(lerp(-0.0, 0.0, 0.0), &["result"]),
    )?;
    add(
        "max-finite-number",
        "lerp",
        vec![
            ("a", ScalarValue::Number(f64::MAX)),
            ("b", ScalarValue::Number(f64::MAX)),
            ("t", ScalarValue::Number(0.0)),
        ],
        OwnedOutputs::from_return(lerp(f64::MAX, f64::MAX, 0.0), &["result"]),
    )?;
    for (name, left, right) in [("unicode", "你好，", "Cell 🧪"), ("empty-text", "", "")] {
        add(
            name,
            "concat",
            vec![
                ("left", ScalarValue::String(left.into())),
                ("right", ScalarValue::String(right.into())),
            ],
            OwnedOutputs::from_return(concat(left.into(), right.into()), &["result"]),
        )?;
    }
    add(
        "tuple",
        "pair",
        vec![("value", ScalarValue::Integer(7))],
        OwnedOutputs::from_return(pair(7), &["original", "doubled"]),
    )?;
    add(
        "tuple-overflow",
        "pair",
        vec![("value", ScalarValue::Integer(i64::MAX))],
        OwnedOutputs::from_return(pair(i64::MAX), &["original", "doubled"]),
    )?;
    add(
        "declared-error",
        "fail",
        vec![("message", ScalarValue::String("预期业务失败".into()))],
        OwnedOutputs::from_return(fail("预期业务失败".into()), &["result"]),
    )?;
    for (name, value) in [("bool-true", true), ("bool-false", false)] {
        add(
            name,
            "invert_bool",
            vec![("value", ScalarValue::Boolean(value))],
            OwnedOutputs::from_return(invert_bool(value), &["result"]),
        )?;
    }
    add(
        "unit-zero-outputs",
        "unit",
        Vec::new(),
        OwnedOutputs::from_return(unit(), &[]),
    )?;
    let overflow_arguments = CallArguments {
        inputs: [
            ("a".into(), ScalarValue::Number(f64::MAX)),
            ("b".into(), ScalarValue::Number(-f64::MAX)),
            ("t".into(), ScalarValue::Number(0.5)),
        ]
        .into(),
        parameters: Default::default(),
    };
    let overflow_spec = library
        .spec()
        .functions
        .iter()
        .find(|spec| spec.id == "lerp")
        .unwrap();
    let overflow_request =
        wire::encode_request(overflow_spec, &overflow_arguments, Default::default())?;
    let direct_error = OwnedOutputs::from_return(lerp(f64::MAX, -f64::MAX, 0.5), &["result"])
        .expect_err("the specified f64 algorithm must reject its nonfinite result");
    assert_eq!(
        direct_error.kind(),
        cell_blueprint_function::NodeErrorKind::InvalidOutput
    );
    // A trusted SDK failure must not be forged into status=1 business JSON.
    // The real guest reports status=2; Native/Web report a controlled protocol fault.
    let fault_cases = vec![json!({
        "name":"algorithm-overflow", "function_id":"lerp",
        "request":serde_json::from_slice::<Value>(&overflow_request).unwrap(),
        "expect_host_kind":"protocol", "direct_error_kind":direct_error.kind(),
        "direct_error_code":direct_error.code()
    })];
    Ok(json!({"schema_version":1,"cases":cases,"fault_cases":fault_cases}))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use cell_blueprint_function::{guest, wire};

    #[test]
    fn actual_compiled_record_matches_runtime_descriptors_and_explicit_exports() {
        let raw = guest::decode_raw_library(blueprint_guest_record()).unwrap();
        let library = blueprint_guest_library().unwrap();
        assert_eq!(&raw.library, library.spec());
        assert_eq!(
            raw.entries
                .iter()
                .map(|entry| entry.function_id.as_str())
                .collect::<Vec<_>>(),
            vec![
                "identity_i64",
                "lerp",
                "concat",
                "pair",
                "fail",
                "invert_bool",
                "unit"
            ]
        );
        assert_eq!(
            raw.entries
                .iter()
                .map(|entry| entry.entry_key)
                .collect::<Vec<_>>(),
            vec![0, 1, 2, 3, 4, 5, 6]
        );
    }

    #[test]
    fn direct_rust_vectors_equal_typed_task_adapters() {
        let library = blueprint_guest_library().unwrap();
        let plan = probe_vectors().unwrap();
        assert_eq!(plan["cases"].as_array().unwrap().len(), 16);
        assert_eq!(plan["fault_cases"].as_array().unwrap().len(), 1);
        for (name, expected) in [("bool-true", false), ("bool-false", true)] {
            let case = plan["cases"]
                .as_array()
                .unwrap()
                .iter()
                .find(|case| case["name"] == name)
                .unwrap();
            assert_eq!(case["expected"]["outputs"]["result"]["kind"], "boolean");
            assert_eq!(case["expected"]["outputs"]["result"]["value"], expected);
        }
        let unit_case = plan["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|case| case["name"] == "unit-zero-outputs")
            .unwrap();
        assert_eq!(unit_case["request"]["inputs"], serde_json::json!({}));
        assert_eq!(unit_case["request"]["parameters"], serde_json::json!({}));
        assert_eq!(
            unit_case["expected"],
            serde_json::json!({"wire_version": 1, "outputs": {}})
        );
        for case in plan["cases"].as_array().unwrap() {
            let index = library
                .spec()
                .functions
                .iter()
                .position(|spec| spec.id == case["function_id"].as_str().unwrap())
                .unwrap();
            let spec = &library.spec().functions[index];
            let bytes = serde_json::to_vec(&case["request"]).unwrap();
            let arguments = wire::decode_request(spec, &bytes, Default::default()).unwrap();
            let result = library.invoke_task_body(index as u32, arguments, Default::default());
            let (status, bytes) = wire::encode_response(spec, result, Default::default()).unwrap();
            let reply: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            if status == 0 {
                assert_eq!(reply, case["expected"]);
            } else {
                assert_eq!(reply, case["expected_error_wire"]);
            }
        }
        for case in plan["fault_cases"].as_array().unwrap() {
            let index = library
                .spec()
                .functions
                .iter()
                .position(|spec| spec.id == case["function_id"].as_str().unwrap())
                .unwrap();
            let spec = &library.spec().functions[index];
            let request = serde_json::to_vec(&case["request"]).unwrap();
            let arguments = wire::decode_request(spec, &request, Default::default()).unwrap();
            let error = library
                .invoke_task_body(index as u32, arguments, Default::default())
                .unwrap_err();
            assert_eq!(
                error.kind(),
                cell_blueprint_function::NodeErrorKind::InvalidOutput
            );
            assert_eq!(case["direct_error_kind"], "invalid_output");
            assert_eq!(case["expect_host_kind"], "protocol");
            let rejected = wire::encode_response(spec, Err(error), Default::default()).unwrap_err();
            assert_eq!(
                rejected.kind(),
                cell_blueprint_function::NodeErrorKind::InvalidOutput
            );
        }
    }
}
