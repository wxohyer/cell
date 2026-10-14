use cell_blueprint_function::*;
use std::collections::BTreeMap;
type Small = i8;
type Count = u32;
type Real = f32;
type Results = NodeResult<(Small, Count, Real)>;
#[blueprint_function(id="aliases",version="1.0.0",pure,call="function",deterministic,
    inputs(small(id="small",min=-200,max=200),count(id="count",min=-1,max=5000000000),real(id="real",default=1.00000001,min=1.0,max=1.0)),
    outputs(a(id="a"),b(id="b"),c(id="c")))]
fn aliases(small: Small, count: Count, real: Real) -> Results {
    Ok((small, count, real))
}
blueprint_library! {id:"org.example.numeric",namespace:"2fb1d13d-e24b-482c-8b25-468f67f6fa9f",version:"1.0.0",functions:[aliases]}
#[test]
fn resolved_aliases_defaults_and_tuple_outputs_publish_real_numeric_contracts() {
    let lib = blueprint_library("numeric-test", vec![LibraryTarget::Native]).unwrap();
    let spec = &lib.spec().functions[0];
    for (field, expected) in spec.inputs[..2].iter().chain(&spec.outputs[..2]).zip([
        (-128, 127),
        (0, 4294967295),
        (-128, 127),
        (0, 4294967295),
    ]) {
        assert_eq!(
            field.constraints,
            ScalarConstraints::Integer {
                min: Some(expected.0),
                max: Some(expected.1)
            }
        );
    }
    assert_eq!(spec.inputs[2].value_type, ScalarType::Number32);
    assert_eq!(spec.outputs[2].value_type, ScalarType::Number32);
    assert_eq!(
        spec.inputs[2].default,
        Some(blueprint_definition::AuthorValue::Number(1.0))
    );
    let arguments = CallArguments {
        inputs: BTreeMap::from([
            ("small".into(), ScalarValue::Integer(-128)),
            ("count".into(), ScalarValue::Integer(4294967295)),
        ]),
        parameters: Default::default(),
    };
    let output = lib
        .invoke_exact(
            &lib.exact_ref("aliases").unwrap(),
            arguments.clone(),
            NativeCallContext::None,
            Default::default(),
        )
        .unwrap();
    assert_eq!(output.values()["a"], ScalarValue::Integer(-128));
    assert_eq!(output.values()["b"], ScalarValue::Integer(4294967295));
    assert_eq!(output.values()["c"], ScalarValue::Number(1.));
    for (key, value) in [
        ("small", -129),
        ("small", 128),
        ("count", -1),
        ("count", 4294967296),
    ] {
        let mut bad = arguments.clone();
        bad.inputs.insert(key.into(), ScalarValue::Integer(value));
        assert_eq!(
            lib.invoke_exact(
                &lib.exact_ref("aliases").unwrap(),
                bad,
                NativeCallContext::None,
                Default::default()
            )
            .unwrap_err()
            .kind(),
            NodeErrorKind::InvalidInput
        );
    }
}
#[test]
fn every_narrow_integer_is_checked_instead_of_wrapped_or_saturated() {
    macro_rules! check {
        ($ty:ty,$min:expr,$max:expr) => {{
            let min: i64 = $min;
            let max: i64 = $max;
            assert_eq!(
                <$ty as BlueprintScalar>::from_value(&ScalarValue::Integer(min))
                    .unwrap()
                    .into_value()
                    .unwrap(),
                ScalarValue::Integer(min)
            );
            assert_eq!(
                <$ty as BlueprintScalar>::from_value(&ScalarValue::Integer(max))
                    .unwrap()
                    .into_value()
                    .unwrap(),
                ScalarValue::Integer(max)
            );
            for value in [min - 1, max + 1, i64::MIN, i64::MAX] {
                assert!(
                    <$ty as BlueprintScalar>::from_value(&ScalarValue::Integer(value)).is_err()
                );
            }
            assert!(<$ty as BlueprintScalar>::from_value(&ScalarValue::Number(0.)).is_err());
        }};
    }
    check!(i8, -128, 127);
    check!(i16, -32768, 32767);
    check!(i32, -2147483648, 2147483647);
    check!(u8, 0, 255);
    check!(u16, 0, 65535);
    check!(u32, 0, 4294967295);
}
#[test]
fn number32_rounds_before_bounds_and_preserves_number64_semantics() {
    let bounds = ScalarConstraints::Number {
        min: Some(1.),
        max: Some(1.),
    };
    let rounds_down = ScalarValue::Number(1. + 2f64.powi(-25));
    assert_eq!(
        bounds
            .validate_value(ScalarType::Number32, &rounds_down)
            .unwrap(),
        ScalarValue::Number(1.)
    );
    assert!(
        bounds
            .validate_value(ScalarType::Number, &rounds_down)
            .is_err()
    );
    let point_one = ScalarValue::Number(0.1);
    let max = ScalarConstraints::Number {
        min: None,
        max: Some(0.1),
    };
    assert!(
        max.validate_value(ScalarType::Number32, &point_one)
            .is_err()
    );
    assert_eq!(
        max.validate_value(ScalarType::Number, &point_one).unwrap(),
        point_one
    );
    for value in [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::MAX,
        -f64::MAX,
    ] {
        assert!(f32::from_value(&ScalarValue::Number(value)).is_err());
    }
    assert!(f32::INFINITY.into_value().is_err());
    let below_overflow = f64::from(f32::MAX) + 2f64.powi(102);
    assert_eq!(
        f32::from_value(&ScalarValue::Number(below_overflow)).unwrap(),
        f32::MAX
    );
    let overflow_tie = f64::from(f32::MAX) + 2f64.powi(103);
    assert!(f32::from_value(&ScalarValue::Number(overflow_tie)).is_err());
    for value in [-0.0, -f64::from(f32::from_bits(1)) / 4.] {
        let ScalarValue::Number(result) = ScalarConstraints::None
            .validate_value(ScalarType::Number32, &ScalarValue::Number(value))
            .unwrap()
        else {
            unreachable!()
        };
        assert_eq!(result.to_bits(), 0);
    }
    for value in [
        f64::from(f32::MAX),
        f64::from(f32::MIN),
        f64::from(f32::from_bits(1)),
        1. + 2f64.powi(-24),
        1. + 3. * 2f64.powi(-24),
    ] {
        assert_eq!(
            f32::from_value(&ScalarValue::Number(value)).unwrap(),
            value as f32
        );
    }
}
#[test]
fn wire_defaults_inputs_outputs_and_contract_hash_share_typed_rounding() {
    let lib = blueprint_library("numeric-test", vec![LibraryTarget::Native]).unwrap();
    let mut spec = lib.spec().functions[0].clone();
    spec.call_kind = CallableKind::Task;
    let args = CallArguments {
        inputs: BTreeMap::from([
            ("small".into(), ScalarValue::Integer(4)),
            ("count".into(), ScalarValue::Integer(5)),
            ("real".into(), ScalarValue::Number(1. + 2f64.powi(-25))),
        ]),
        parameters: Default::default(),
    };
    let wire = wire::encode_request(&spec, &args, Default::default()).unwrap();
    let decoded = wire::decode_request(&spec, &wire, Default::default()).unwrap();
    assert_eq!(decoded.inputs["real"], ScalarValue::Number(1.));
    let output=br#"{"wire_version":1,"outputs":{"a":{"kind":"integer","value":"4"},"b":{"kind":"integer","value":"5"},"c":{"kind":"number","value":0.1}}}"#;
    let decoded = wire::decode_response(&spec, 0, output, Default::default()).unwrap();
    assert_eq!(
        decoded.values()["c"],
        ScalarValue::Number(f64::from(0.1f32))
    );
    let mut bounded_output = spec.clone();
    bounded_output.outputs[2].constraints = ScalarConstraints::Number {
        min: None,
        max: Some(0.1),
    };
    assert!(
        wire::decode_response(&bounded_output, 0, output, Default::default()).is_err(),
        "Number32 output constraints observe the rounded value"
    );
    bounded_output.outputs[2].value_type = ScalarType::Number;
    assert!(
        wire::decode_response(&bounded_output, 0, output, Default::default()).is_ok(),
        "existing Number keeps binary64 semantics"
    );
    let bad = String::from_utf8(output.to_vec())
        .unwrap()
        .replace("\"value\":\"4\"", "\"value\":\"128\"");
    assert!(wire::decode_response(&spec, 0, bad.as_bytes(), Default::default()).is_err());
    let mut number32 = lib.spec().clone();
    number32.functions[0].inputs[2].default = Some(blueprint_definition::AuthorValue::Number(
        1. + 2f64.powi(-25),
    ));
    assert_eq!(
        contract_digest(lib.spec(), "aliases").unwrap(),
        contract_digest(&number32, "aliases").unwrap()
    );
    let mut number64 = lib.spec().clone();
    number64.functions[0].inputs[2].value_type = ScalarType::Number;
    assert_ne!(
        contract_digest(lib.spec(), "aliases").unwrap(),
        contract_digest(&number64, "aliases").unwrap()
    );
    assert!(
        serde_json::from_str::<ScalarValue>(r#"{"kind":"number32","value":1}"#).is_err(),
        "transport kind remains number"
    );
}
