//! Actual Rust numeric guest. Native direct values and Web/Native execution use
//! the same functions and macro-generated contract, without host algorithms.
use cell_blueprint_function::*;
type Signed8 = i8;
type Unsigned32 = u32;
type Binary32 = f32;
type NumericTuple = NodeResult<(Signed8, i16, i32, u8, u16, Unsigned32)>;
#[blueprint_function(
    id = "integers",
    version = "1.0.0",
    pure,
    call = "task",
    deterministic,
    inputs(
        a(id = "a"),
        b(id = "b"),
        c(id = "c"),
        d(id = "d"),
        e(id = "e"),
        f(id = "f")
    ),
    outputs(
        a_out(id = "a_out"),
        b_out(id = "b_out"),
        c_out(id = "c_out"),
        d_out(id = "d_out"),
        e_out(id = "e_out"),
        f_out(id = "f_out")
    )
)]
pub fn integers(a: Signed8, b: i16, c: i32, d: u8, e: u16, f: Unsigned32) -> NumericTuple {
    Ok((a, b, c, d, e, f))
}
#[blueprint_function(
    id = "round32",
    version = "1.0.0",
    pure,
    call = "task",
    deterministic,
    inputs(value(id = "value")),
    outputs(result(id = "result"))
)]
pub fn round32(value: Binary32) -> Binary32 {
    value
}
#[blueprint_function(
    id = "sum32",
    version = "1.0.0",
    pure,
    call = "task",
    deterministic,
    inputs(left(id = "left"), right(id = "right")),
    outputs(result(id = "result"))
)]
pub fn sum32(left: Binary32, right: Binary32) -> Binary32 {
    left + right
}
#[blueprint_function(
    id = "default32",
    version = "1.0.0",
    pure,
    call = "task",
    deterministic,
    inputs(value(id = "value", default = 1.00000001, min = 1.0, max = 1.0)),
    outputs(result(id = "result"))
)]
pub fn default32(value: Binary32) -> Binary32 {
    value
}
#[blueprint_function(id="bounded_u8",version="1.0.0",pure,call="task",deterministic,inputs(value(id="value",min=-10,max=300)),outputs(result(id="result",min=10,max=200)))]
pub fn bounded_u8(value: u8) -> u8 {
    value
}
blueprint_library! {id:"org.example.numeric_guest",namespace:"89f1ae42-d92d-4d56-bb44-09ac574d1647",version:"1.0.0",name:"数值边界客体",guest:true,functions:[integers,round32,sum32,default32,bounded_u8]}

#[cfg(feature = "vectors")]
pub fn probe_vectors() -> NodeResult<serde_json::Value> {
    use serde_json::{Value, json};
    let library = blueprint_guest_library()?;
    let mut cases = Vec::new();
    let mut add = |name: &str,
                   function: &str,
                   inputs: Vec<(&str, ScalarValue)>,
                   direct: NodeResult<OwnedOutputs>|
     -> NodeResult<()> {
        let spec = library
            .spec()
            .functions
            .iter()
            .find(|spec| spec.id == function)
            .unwrap();
        let args = CallArguments {
            inputs: inputs.into_iter().map(|(k, v)| (k.into(), v)).collect(),
            parameters: Default::default(),
        };
        let request = wire::encode_request(spec, &args, Default::default())?;
        let (_, expected) = wire::encode_response(spec, direct, Default::default())?;
        cases.push(json!({"name":name,"function_id":function,"request":serde_json::from_slice::<Value>(&request).unwrap(),"expected":serde_json::from_slice::<Value>(&expected).unwrap(),"tolerance":0.0}));
        Ok(())
    };
    let keys = ["a_out", "b_out", "c_out", "d_out", "e_out", "f_out"];
    add(
        "integer-minima",
        "integers",
        vec![
            ("a", ScalarValue::Integer(-128)),
            ("b", ScalarValue::Integer(-32768)),
            ("c", ScalarValue::Integer(-2147483648)),
            ("d", ScalarValue::Integer(0)),
            ("e", ScalarValue::Integer(0)),
            ("f", ScalarValue::Integer(0)),
        ],
        OwnedOutputs::from_return(integers(i8::MIN, i16::MIN, i32::MIN, 0, 0, 0), &keys),
    )?;
    add(
        "integer-maxima",
        "integers",
        vec![
            ("a", ScalarValue::Integer(127)),
            ("b", ScalarValue::Integer(32767)),
            ("c", ScalarValue::Integer(2147483647)),
            ("d", ScalarValue::Integer(255)),
            ("e", ScalarValue::Integer(65535)),
            ("f", ScalarValue::Integer(4294967295)),
        ],
        OwnedOutputs::from_return(
            integers(i8::MAX, i16::MAX, i32::MAX, u8::MAX, u16::MAX, u32::MAX),
            &keys,
        ),
    )?;
    for (name, value) in [
        ("f32-negative-zero", -0.0),
        ("f32-decimal", 0.1),
        ("f32-tie-even-down", 1. + 2f64.powi(-24)),
        ("f32-tie-even-up", 1. + 3. * 2f64.powi(-24)),
        ("f32-subnormal", f64::from(f32::from_bits(1))),
        ("f32-underflow-zero", -f64::from(f32::from_bits(1)) / 4.),
        ("f32-max", f64::from(f32::MAX)),
        ("f32-min", f64::from(f32::MIN)),
        ("f32-integer-precision", 16777217.),
    ] {
        add(
            name,
            "round32",
            vec![("value", ScalarValue::Number(value))],
            OwnedOutputs::from_return(round32(value as f32), &["result"]),
        )?;
    }
    add(
        "f32-default-rounded-before-range",
        "default32",
        vec![],
        OwnedOutputs::from_return(default32(1.), &["result"]),
    )?;
    add(
        "f32-input-rounded-before-range",
        "default32",
        vec![("value", ScalarValue::Number(1. + 2f64.powi(-25)))],
        OwnedOutputs::from_return(default32(1.), &["result"]),
    )?;
    add(
        "f32-arithmetic",
        "sum32",
        vec![
            ("left", ScalarValue::Number(0.1)),
            ("right", ScalarValue::Number(0.2)),
        ],
        OwnedOutputs::from_return(sum32(0.1, 0.2), &["result"]),
    )?;
    add(
        "bounded-u8",
        "bounded_u8",
        vec![("value", ScalarValue::Integer(200))],
        OwnedOutputs::from_return(bounded_u8(200), &["result"]),
    )?;
    let mut faults = Vec::new();
    let integer_spec = &library.spec().functions[0];
    for (key, value) in [
        ("a", -129i64),
        ("a", 128),
        ("b", -32769),
        ("b", 32768),
        ("c", -2147483649),
        ("c", 2147483648),
        ("d", -1),
        ("d", 256),
        ("e", -1),
        ("e", 65536),
        ("f", -1),
        ("f", 4294967296),
    ] {
        let mut request = json!({"wire_version":1,"inputs":{},"parameters":{}});
        for name in ["a", "b", "c", "d", "e", "f"] {
            request["inputs"][name] = json!({"kind":"integer","value":"0"});
        }
        request["inputs"][key] = json!({"kind":"integer","value":value.to_string()});
        assert!(
            wire::decode_request(
                integer_spec,
                &serde_json::to_vec(&request).unwrap(),
                Default::default()
            )
            .is_err()
        );
        faults.push(json!({"name":format!("reject-{key}-{value}"),"function_id":"integers","request":request,"expected_native_kind":"Wire","expect_host_kind":"input"}));
    }
    for value in [f64::MAX, -f64::MAX] {
        faults.push(json!({"name":format!("reject-f32-input-{}",value.is_sign_negative()),"function_id":"round32","request":{"wire_version":1,"inputs":{"value":{"kind":"number","value":value}},"parameters":{}},"expected_native_kind":"Wire","expect_host_kind":"input"}));
    }
    // Real guest output failures: finite inputs overflow in the actual f32 Rust
    // addition; bounded u8 returns a valid Rust value outside its declared output range.
    for (name, function, inputs, direct) in [
        (
            "f32-arithmetic-overflow",
            "sum32",
            json!({"left":{"kind":"number","value":f64::from(f32::MAX)},"right":{"kind":"number","value":f64::from(f32::MAX)}}),
            OwnedOutputs::from_return(sum32(f32::MAX, f32::MAX), &["result"]),
        ),
        (
            "u8-output-constraint",
            "bounded_u8",
            json!({"value":{"kind":"integer","value":"255"}}),
            OwnedOutputs::from_return(bounded_u8(255), &["result"]),
        ),
    ] {
        let spec = library
            .spec()
            .functions
            .iter()
            .find(|s| s.id == function)
            .unwrap();
        let failure = wire::encode_response(spec, direct, Default::default()).unwrap_err();
        faults.push(json!({"name":name,"function_id":function,"request":{"wire_version":1,"inputs":inputs,"parameters":{}},"expected_native_kind":"Abi","expect_host_kind":"protocol","direct_error_code":failure.code(),"direct_error_kind":format!("{:?}",failure.kind())}));
    }
    Ok(json!({"schema_version":1,"cases":cases,"fault_cases":faults}))
}
#[cfg(all(test, feature = "vectors"))]
mod tests {
    use super::*;
    #[test]
    fn compiled_raw_record_and_native_wrappers_have_identical_contracts() {
        let decoded = guest::decode_raw_library(blueprint_guest_record()).unwrap();
        let library = blueprint_guest_library().unwrap();
        assert_eq!(&decoded.library, library.spec());
        let vectors = probe_vectors().unwrap();
        for vector in vectors["cases"].as_array().unwrap() {
            let id = vector["function_id"].as_str().unwrap();
            let entry = decoded
                .entries
                .iter()
                .find(|e| e.function_id == id)
                .unwrap();
            let spec = &library.spec().functions[entry.entry_key as usize];
            let request = serde_json::to_vec(&vector["request"]).unwrap();
            let arguments = wire::decode_request(spec, &request, Default::default()).unwrap();
            let actual = library
                .invoke_task_body(entry.entry_key, arguments, Default::default())
                .unwrap();
            let (_, reply) = wire::encode_response(spec, Ok(actual), Default::default()).unwrap();
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&reply).unwrap(),
                vector["expected"],
                "{}",
                vector["name"]
            );
        }
    }
}
