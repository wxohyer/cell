use cell_blueprint_function::*;

fn fixture() -> LibrarySpec {
    serde_json::from_str(include_str!(
        "../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap()
}

#[test]
fn canonical_contract_has_an_independent_fixed_byte_and_sha256_vector() {
    // Independent construction uses only ASCII and exactly represented 0/1/0.5,
    // so the expected bytes do not depend on an implementation's float printer.
    const EXPECTED: &str = r#"{"function":{"call_kind":"function","capabilities":[],"determinism":"input_deterministic","effect":"compute","errors":[],"id":"lerp","inputs":[{"constraints":{"kind":"none"},"default":{"kind":"number","value":0},"key":"a","value_type":"number"},{"constraints":{"kind":"none"},"default":{"kind":"number","value":1},"key":"b","value_type":"number"},{"constraints":{"kind":"none"},"default":{"kind":"number","value":0.5},"key":"t","value_type":"number"}],"outputs":[{"constraints":{"kind":"none"},"key":"result","value_type":"number"}],"parameters":[],"query_epoch":"none","state_model":"invocation","version":"1.0.0"},"library":{"id":"org.example.math","namespace":"8e5b814c-0e90-47a2-ae2a-d0f4c40564c2","version":"1.0.0"},"schema_id":"cell.blueprint_function_library","schema_version":1}"#;
    assert_eq!(
        canonical_contract_bytes(&fixture(), "lerp").unwrap(),
        EXPECTED.as_bytes()
    );
    assert_eq!(
        contract_digest(&fixture(), "lerp").unwrap(),
        "sha256:beff2f893460415b5f5f4e1f221d7fb249017d288a34e464ddb0626c6b40833b"
    );
}

#[test]
fn display_metadata_and_order_do_not_change_execution_contract() {
    let mut library = fixture();
    let original = contract_digest(&library, "lerp").unwrap();
    library.name = "完全不同的展示名称😀".into();
    library.description = "帮助，不是执行合同".into();
    let function = &mut library.functions[0];
    function.name = "Lerp renamed".into();
    function.category = "其他/类别".into();
    function.description = "新帮助".into();
    for field in function.inputs.iter_mut().chain(&mut function.outputs) {
        field.name = format!("展示 {}", field.key);
    }
    function.inputs.reverse();
    assert_eq!(contract_digest(&library, "lerp").unwrap(), original);
    library.functions[0]
        .inputs
        .iter_mut()
        .find(|field| field.key == "a")
        .unwrap()
        .default = Some(blueprint_definition::AuthorValue::Number(-0.0));
    assert_eq!(contract_digest(&library, "lerp").unwrap(), original);
    library.functions[0]
        .inputs
        .iter_mut()
        .find(|field| field.key == "a")
        .unwrap()
        .default = None;
    assert_ne!(contract_digest(&library, "lerp").unwrap(), original);
}

#[test]
fn default_type_bounds_effect_and_release_change_the_digest() {
    let original = contract_digest(&fixture(), "lerp").unwrap();
    let mut variants = Vec::new();
    let mut library = fixture();
    library.version = "1.0.1".into();
    variants.push(library);
    let mut library = fixture();
    library.functions[0].version = "1.0.1".into();
    variants.push(library);
    let mut library = fixture();
    library.functions[0].inputs[0].default = Some(blueprint_definition::AuthorValue::Number(2.0));
    variants.push(library);
    let mut library = fixture();
    library.functions[0].inputs[0].constraints = ScalarConstraints::Number {
        min: Some(0.0),
        max: Some(8.0),
    };
    variants.push(library);
    let mut library = fixture();
    library.functions[0].call_kind = CallableKind::Task;
    variants.push(library);
    let mut library = fixture();
    library.functions[0].inputs[0].value_type = ScalarType::Integer;
    library.functions[0].inputs[0].default =
        Some(blueprint_definition::AuthorValue::Integer(i64::MAX));
    variants.push(library);
    for library in variants {
        assert_ne!(contract_digest(&library, "lerp").unwrap(), original);
    }
}

#[test]
fn capability_and_error_sets_are_canonical_and_integer_boundaries_stay_strings() {
    let mut library = fixture();
    let function = &mut library.functions[0];
    function.effect = CallableEffect::Query;
    function.determinism = CallableDeterminism::Unspecified;
    function.query_epoch = QueryEpoch::HostEpoch;
    function.capabilities = vec!["cell.bound_scalar.read".into(), "ui.read_value".into()];
    function.errors = vec![
        CallableErrorSpec {
            code: "org.example.math.first".into(),
            name: "first".into(),
            description: "".into(),
            retryable: false,
        },
        CallableErrorSpec {
            code: "org.example.math.second".into(),
            name: "second".into(),
            description: "".into(),
            retryable: false,
        },
    ];
    function.inputs[0].value_type = ScalarType::Integer;
    function.inputs[0].default = Some(blueprint_definition::AuthorValue::Integer(i64::MIN));
    function.inputs[0].constraints = ScalarConstraints::Integer {
        min: Some(i64::MIN),
        max: Some(i64::MAX),
    };
    let original = contract_digest(&library, "lerp").unwrap();
    library.functions[0].capabilities.reverse();
    library.functions[0].errors.reverse();
    library.functions[0].errors[0].name = "新的显示错误".into();
    assert_eq!(contract_digest(&library, "lerp").unwrap(), original);
    let text = String::from_utf8(canonical_contract_bytes(&library, "lerp").unwrap()).unwrap();
    assert!(text.contains(r#""value":"-9223372036854775808""#));
    assert!(text.contains(r#""max":"9223372036854775807""#));
}

#[test]
fn rfc8785_number_and_utf16_property_order_vectors_use_real_jcs() {
    let input:serde_json::Value=serde_json::from_str(r#"{"numbers":[333333333.33333329,1E30,4.50,2e-3,0.000000000000000000000000001],"zero":-0.0}"#).unwrap();
    let bytes = serde_json_canonicalizer::to_vec(&input).unwrap();
    assert_eq!(
        String::from_utf8(bytes).unwrap(),
        r#"{"numbers":[333333333.3333333,1e+30,4.5,0.002,1e-27],"zero":0}"#
    );
    let input: serde_json::Value = serde_json::from_str("{\"\u{e000}\":1,\"😀\":2}").unwrap();
    assert_eq!(
        String::from_utf8(serde_json_canonicalizer::to_vec(&input).unwrap()).unwrap(),
        "{\"😀\":2,\"\u{e000}\":1}"
    );
}
