use super::*;
use serde_json::{Value as Json, json};

fn fixture() -> LibrarySpec {
    serde_json::from_str(include_str!(
        "../../fixtures/function_library/scalar-library.json"
    ))
    .unwrap()
}

fn check(library: &LibrarySpec) -> Result<(), LibraryValidationError> {
    library.validate(LibraryValidationLimits::default())
}

fn error(library: &LibrarySpec, code: LibraryErrorCode) {
    assert_eq!(check(library).unwrap_err().code, code);
}

fn exact(library: &LibrarySpec, wasm: bool) -> ExactCallableRef {
    ExactCallableRef {
        identity: CallableIdentity {
            library: library.identity(),
            function_id: library.functions[0].id.clone(),
            contract_version: library.functions[0].version.clone(),
            contract_digest: format!("sha256:{}", "a".repeat(64)),
        },
        implementation: if wasm {
            ImplementationRef::Wasm {
                package_digest: format!("sha256:{}", "b".repeat(64)),
                module_digest: format!("sha256:{}", "c".repeat(64)),
                entry_key: u32::MAX,
                abi_version: 1,
                profile: SCALAR_WASM_PROFILE.into(),
            }
        } else {
            ImplementationRef::Builtin {
                implementation_release: "math-1.0.0".into(),
                targets: vec![LibraryTarget::Native, LibraryTarget::Web],
            }
        },
    }
}

#[test]
fn fixture_round_trips_with_its_independent_schema_version() {
    let library = fixture();
    check(&library).unwrap();
    let encoded = serde_json::to_string(&library).unwrap();
    let parsed: LibrarySpec = serde_json::from_str(&encoded).unwrap();
    assert_eq!(parsed, library);
    assert_eq!(FUNCTION_LIBRARY_SCHEMA_VERSION, 1);
    assert_eq!(library.identity().namespace, library.namespace);
}

fn rejects_raw<T: serde::de::DeserializeOwned>(source: &str) {
    assert!(
        serde_json::from_str::<T>(source).is_err(),
        "accepted invalid shape: {source}"
    );
}

#[test]
fn every_object_dto_rejects_sequence_representation() {
    rejects_raw::<LibrarySpec>(
        r#"["cell.blueprint_function_library",1,"org.example.math","8e5b814c-0e90-47a2-ae2a-d0f4c40564c2","1.0.0","math","description",[]]"#,
    );
    rejects_raw::<CallableSpec>(
        r#"["lerp","1.0.0","lerp","math","description","compute","function","input_deterministic","none","invocation",[],[],[],[],[]]"#,
    );
    rejects_raw::<CallablePortSpec>(
        r#"["a","A","number",{"kind":"number","value":0.0},{"kind":"none"}]"#,
    );
    rejects_raw::<CallableParameterSpec>(
        r#"["level","Level","integer",{"kind":"integer","value":"6"},{"kind":"none"}]"#,
    );
    rejects_raw::<CallableErrorSpec>(r#"["org.example.math.failed","Failed","description",false]"#);
    rejects_raw::<LibraryIdentity>(
        r#"["org.example.math","8e5b814c-0e90-47a2-ae2a-d0f4c40564c2","1.0.0"]"#,
    );
    rejects_raw::<CallableIdentity>(
        r#"[{"id":"org.example.math","namespace":"8e5b814c-0e90-47a2-ae2a-d0f4c40564c2","version":"1.0.0"},"lerp","1.0.0","sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"]"#,
    );
    rejects_raw::<ExactCallableRef>(
        r#"[{"library":{"id":"org.example.math","namespace":"8e5b814c-0e90-47a2-ae2a-d0f4c40564c2","version":"1.0.0"},"function_id":"lerp","contract_version":"1.0.0","contract_digest":"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},{"kind":"builtin","implementation_release":"math-1","targets":["native"]}]"#,
    );
    rejects_raw::<ImplementationRef>(r#"["builtin","math-1",["native"]]"#);
    for raw in [
        r#"["number",1]"#,
        r#"["integer","42"]"#,
        r#"["string","text"]"#,
        r#"["boolean",true]"#,
    ] {
        rejects_raw::<ScalarValue>(raw);
    }
    for raw in [
        r#"["none"]"#,
        r#"["integer","0","9"]"#,
        r#"["number",0,9]"#,
        r#"["string",16]"#,
    ] {
        rejects_raw::<ScalarConstraints>(raw);
    }
}

#[test]
fn nested_objects_are_strict_when_parsing_raw_library_json() {
    let raw = serde_json::to_string(&fixture()).unwrap();
    let function = serde_json::to_string(&fixture().functions[0]).unwrap();
    let field = serde_json::to_string(&fixture().functions[0].inputs[0]).unwrap();
    rejects_raw::<LibrarySpec>(&raw.replace(&function, r#"["lerp","1.0.0","lerp","math","description","compute","function","input_deterministic","none","invocation",[],[],[],[],[]]"#));
    rejects_raw::<LibrarySpec>(&raw.replace(
        &field,
        r#"["a","A","number",{"kind":"number","value":0.0},{"kind":"none"}]"#,
    ));
    rejects_raw::<LibrarySpec>(
        &raw.replace(r#"{"kind":"number","value":0.0}"#, r#"["number",0.0]"#),
    );
    rejects_raw::<LibrarySpec>(&raw.replace(r#"{"kind":"none"}"#, r#"["none"]"#));
    rejects_raw::<LibrarySpec>(
        &raw.replace(r#"{"kind":"none"}"#, r#"{"kind":"none","arbitrary":42}"#),
    );
}

#[test]
fn constraints_never_discard_unknown_or_duplicate_fields() {
    for raw in [
        r#"{"kind":"none","arbitrary":42}"#,
        r#"{"arbitrary":42,"kind":"none"}"#,
        r#"{"kind":"none","min":"0"}"#,
        r#"{"kind":"none","max_bytes":0}"#,
        r#"{"kind":"none","kind":"none"}"#,
        r#"{"kind":"integer","min":"0","min":"1"}"#,
        r#"{"kind":"number","max":1,"max":2}"#,
        r#"{"kind":"string","max_bytes":1,"max_bytes":2}"#,
        r#"{"kind":"integer","max_bytes":1}"#,
        r#"{"kind":"number","max_bytes":1}"#,
        r#"{"kind":"string","max_bytes":1,"min":0}"#,
    ] {
        rejects_raw::<ScalarConstraints>(raw);
    }
    assert_eq!(
        serde_json::from_str::<ScalarConstraints>(r#"{"max":"9","kind":"integer","min":"0"}"#)
            .unwrap(),
        ScalarConstraints::Integer {
            min: Some(0),
            max: Some(9)
        }
    );
    assert_eq!(
        serde_json::from_str::<ScalarConstraints>(r#"{"max_bytes":3,"kind":"string"}"#).unwrap(),
        ScalarConstraints::String { max_bytes: 3 }
    );
}

#[test]
fn raw_duplicate_keys_are_rejected_before_they_can_be_overwritten() {
    let library = serde_json::to_string(&fixture()).unwrap();
    rejects_raw::<LibrarySpec>(&library.replacen(
        r#""id":"org.example.math""#,
        r#""id":"org.example.math","id":"org.example.other""#,
        1,
    ));
    let function = serde_json::to_string(&fixture().functions[0]).unwrap();
    rejects_raw::<CallableSpec>(&function.replacen(
        r#""id":"lerp""#,
        r#""id":"lerp","id":"other""#,
        1,
    ));
    rejects_raw::<CallablePortSpec>(
        r#"{"key":"a","key":"b","name":"A","value_type":"number","constraints":{"kind":"none"}}"#,
    );
    rejects_raw::<CallableParameterSpec>(
        r#"{"key":"level","name":"Level","value_type":"integer","default":{"kind":"integer","value":"6"},"default":{"kind":"integer","value":"7"},"constraints":{"kind":"none"}}"#,
    );
    rejects_raw::<CallableErrorSpec>(
        r#"{"code":"org.example.math.error","name":"Error","description":"","retryable":false,"retryable":true}"#,
    );
    for raw in [
        r#"{"kind":"integer","value":"1","value":"2"}"#,
        r#"{"kind":"number","kind":"string","value":1}"#,
        r#"{"kind":"number","value":1,"extra":0}"#,
    ] {
        rejects_raw::<ScalarValue>(raw);
    }
    rejects_raw::<ImplementationRef>(
        r#"{"kind":"builtin","implementation_release":"one","implementation_release":"two","targets":["native"]}"#,
    );
    rejects_raw::<ImplementationRef>(
        r#"{"kind":"builtin","kind":"builtin","implementation_release":"one","targets":["native"]}"#,
    );
    rejects_raw::<ImplementationRef>(
        r#"{"kind":"builtin","implementation_release":"one","targets":["native"],"extra":0}"#,
    );
    assert_eq!(
        serde_json::from_str::<ScalarValue>(r#"{"value":"9223372036854775807","kind":"integer"}"#)
            .unwrap(),
        ScalarValue::Integer(i64::MAX)
    );
}

#[test]
fn primitive_enum_fields_require_strings_not_external_tag_objects() {
    rejects_raw::<CallableEffect>(r#"{"compute":null}"#);
    rejects_raw::<CallableKind>(r#"{"function":null}"#);
    rejects_raw::<CallableDeterminism>(r#"{"unspecified":null}"#);
    rejects_raw::<QueryEpoch>(r#"{"none":null}"#);
    rejects_raw::<CallableStateModel>(r#"{"invocation":null}"#);
    rejects_raw::<ScalarType>(r#"{"number":null}"#);
    rejects_raw::<LibraryTarget>(r#"{"native":null}"#);
}

#[test]
fn schema_identity_and_required_fields_are_strict() {
    for field in ["schema_id", "schema_version", "namespace"] {
        let mut value = serde_json::to_value(fixture()).unwrap();
        value.as_object_mut().unwrap().remove(field);
        assert!(
            serde_json::from_value::<LibrarySpec>(value).is_err(),
            "{field}"
        );
    }
    for (field, bad) in [
        ("schema_id", json!("cell.blueprint_library")),
        ("schema_version", json!(2)),
    ] {
        let mut value = serde_json::to_value(fixture()).unwrap();
        value[field] = bad;
        error(
            &serde_json::from_value(value).unwrap(),
            LibraryErrorCode::UnsupportedSchema,
        );
    }
    let mut value = serde_json::to_value(fixture()).unwrap();
    value["namespace"] = json!("00000000-0000-0000-0000-000000000000");
    assert!(serde_json::from_value::<LibrarySpec>(value).is_err());
}

#[test]
fn unknown_contract_fields_types_and_null_defaults_are_rejected() {
    for (field, bad) in [
        ("pure", json!(true)),
        ("call_kind", json!("async")),
        ("state_model", json!("persistent")),
        ("effect", json!("unrestricted")),
    ] {
        let mut value = serde_json::to_value(fixture()).unwrap();
        value["functions"][0][field] = bad;
        assert!(
            serde_json::from_value::<LibrarySpec>(value).is_err(),
            "{field}"
        );
    }
    let mut value = serde_json::to_value(fixture()).unwrap();
    value["functions"][0]["inputs"][0]["default"] = Json::Null;
    assert!(serde_json::from_value::<LibrarySpec>(value).is_err());
    let mut value = serde_json::to_value(fixture()).unwrap();
    value["functions"][0]["inputs"][0]["value_type"] = json!("u64");
    assert!(serde_json::from_value::<LibrarySpec>(value).is_err());
}

#[test]
fn integer_defaults_preserve_the_full_i64_range_and_reject_noncanonical_spelling() {
    for number in [i64::MIN, -1, 0, 9_007_199_254_740_993, i64::MAX] {
        let value = ScalarValue::Integer(number);
        let encoded = serde_json::to_value(&value).unwrap();
        assert_eq!(
            encoded,
            json!({"kind":"integer", "value": number.to_string()})
        );
        assert_eq!(
            serde_json::from_value::<ScalarValue>(encoded).unwrap(),
            value
        );
    }
    for value in [
        json!(1),
        json!("+1"),
        json!("01"),
        json!("-0"),
        json!("1.0"),
        json!(" 1"),
        json!("9223372036854775808"),
        Json::Null,
    ] {
        assert!(
            serde_json::from_value::<ScalarValue>(json!({"kind":"integer","value":value})).is_err()
        );
    }
    let bounds: ScalarConstraints = serde_json::from_value(
        json!({"kind":"integer","min":i64::MIN.to_string(),"max":i64::MAX.to_string()}),
    )
    .unwrap();
    assert_eq!(
        bounds,
        ScalarConstraints::Integer {
            min: Some(i64::MIN),
            max: Some(i64::MAX)
        }
    );
    for bad in [
        json!({"kind":"integer","min":null}),
        json!({"kind":"number","max":null}),
        json!({"kind":"integer","max":9}),
    ] {
        assert!(serde_json::from_value::<ScalarConstraints>(bad).is_err());
    }
}

#[test]
fn effect_and_call_kind_remain_independent_but_cache_contracts_are_checked() {
    let mut library = fixture();
    let function = &library.functions[0];
    assert!(function.is_pure());
    assert!(!function.can_suspend());
    assert!(!function.has_execution_pins());
    library.functions[0].determinism = CallableDeterminism::Unspecified;
    error(&library, LibraryErrorCode::InvalidSemantics);
    library.functions[0].call_kind = CallableKind::Task;
    check(&library).unwrap();
    assert!(library.functions[0].is_pure());
    assert!(library.functions[0].can_suspend());
    assert!(library.functions[0].has_execution_pins());
    library.functions[0].effect = CallableEffect::Write;
    error(&library, LibraryErrorCode::InvalidSemantics);
    library.functions[0]
        .capabilities
        .push("ui.set_value".into());
    check(&library).unwrap();
    library.functions[0].call_kind = CallableKind::Function;
    check(&library).unwrap();
    assert!(library.functions[0].has_execution_pins());
    library.functions[0].determinism = CallableDeterminism::InputDeterministic;
    error(&library, LibraryErrorCode::InvalidSemantics);
}

#[test]
fn query_functions_require_complete_host_epoch_and_explicit_capabilities() {
    let mut library = fixture();
    let function = &mut library.functions[0];
    function.effect = CallableEffect::Query;
    function.determinism = CallableDeterminism::Unspecified;
    function.capabilities.push("ui.read_value".into());
    error(&library, LibraryErrorCode::InvalidSemantics);
    library.functions[0].query_epoch = QueryEpoch::HostEpoch;
    check(&library).unwrap();
    assert!(!library.functions[0].has_execution_pins());
    library.functions[0].capabilities.clear();
    error(&library, LibraryErrorCode::InvalidSemantics);
    library.functions[0]
        .capabilities
        .push("ui.read_value".into());
    library.functions[0].call_kind = CallableKind::Task;
    error(&library, LibraryErrorCode::InvalidSemantics);
    library.functions[0].query_epoch = QueryEpoch::None;
    check(&library).unwrap();
    library.functions[0].determinism = CallableDeterminism::InputDeterministic;
    error(&library, LibraryErrorCode::InvalidSemantics);
    let mut compute = fixture();
    compute.functions[0].query_epoch = QueryEpoch::HostEpoch;
    error(&compute, LibraryErrorCode::InvalidSemantics);
    compute.functions[0].query_epoch = QueryEpoch::None;
    compute.functions[0]
        .capabilities
        .push("ui.read_value".into());
    error(&compute, LibraryErrorCode::InvalidSemantics);
}

#[test]
fn stable_keys_are_unique_across_roles_and_function_ids_are_unique() {
    let mut library = fixture();
    library.functions[0].outputs[0].key = "a".into();
    error(&library, LibraryErrorCode::DuplicateIdentity);
    let mut library = fixture();
    library.functions[0].parameters.push(CallableParameterSpec {
        key: "a".into(),
        name: "参数".into(),
        value_type: ScalarType::Integer,
        default: None,
        constraints: ScalarConstraints::None,
    });
    error(&library, LibraryErrorCode::DuplicateIdentity);
    let mut library = fixture();
    library.functions.push(library.functions[0].clone());
    error(&library, LibraryErrorCode::DuplicateIdentity);
}

#[test]
fn input_defaults_are_optional_but_output_defaults_and_implicit_casts_are_forbidden() {
    let mut library = fixture();
    library.functions[0].inputs[0].default = None;
    check(&library).unwrap();
    library.functions[0].outputs[0].default = Some(crate::AuthorValue::Number(0.0));
    error(&library, LibraryErrorCode::InvalidSemantics);
    library.functions[0].outputs[0].default = None;
    library.functions[0].inputs[0].default = Some(crate::AuthorValue::Integer(1));
    error(&library, LibraryErrorCode::InvalidType);
}

#[test]
fn ranges_apply_to_defaults_and_runtime_values_without_clamping_or_lossy_casts() {
    let mut library = fixture();
    library.functions[0].inputs[0].constraints = ScalarConstraints::Number {
        min: Some(0.25),
        max: Some(1.0),
    };
    error(&library, LibraryErrorCode::InvalidValue);
    library.functions[0].inputs[0].default = Some(crate::AuthorValue::Number(0.25));
    check(&library).unwrap();
    library.functions[0].inputs[0].constraints = ScalarConstraints::Number {
        min: Some(2.0),
        max: Some(1.0),
    };
    error(&library, LibraryErrorCode::InvalidValue);
    library.functions[0].inputs[0].constraints = ScalarConstraints::Integer {
        min: None,
        max: None,
    };
    error(&library, LibraryErrorCode::InvalidType);
    let integer = ScalarConstraints::Integer {
        min: Some(-2),
        max: Some(2),
    };
    assert!(
        integer
            .validate_value(ScalarType::Integer, &ScalarValue::Integer(3))
            .is_err()
    );
    assert!(
        integer
            .validate_value(ScalarType::Integer, &ScalarValue::Number(2.0))
            .is_err()
    );
    let string = ScalarConstraints::String { max_bytes: 3 };
    assert!(
        string
            .validate_value(ScalarType::String, &ScalarValue::String("中".into()))
            .is_ok()
    );
    assert!(
        string
            .validate_value(ScalarType::String, &ScalarValue::String("中文".into()))
            .is_err()
    );
}

#[test]
fn nonfinite_values_and_bounds_are_rejected_and_negative_zero_normalizes() {
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut library = fixture();
        library.functions[0].inputs[0].default = Some(crate::AuthorValue::Number(value));
        error(&library, LibraryErrorCode::InvalidValue);
        assert!(
            ScalarConstraints::Number {
                min: None,
                max: Some(value)
            }
            .validate_for(ScalarType::Number)
            .is_err()
        );
    }
    let ScalarValue::Number(value) = ScalarConstraints::None
        .validate_value(ScalarType::Number, &ScalarValue::Number(-0.0))
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(value.to_bits(), 0.0f64.to_bits());
}

#[test]
fn library_and_field_identity_derivation_has_stable_golden_vectors() {
    let mut library = fixture();
    let id = derive_port_id(library.namespace, "lerp", CallablePortRole::Input, "a").unwrap();
    assert_eq!(
        id.as_raw().to_string(),
        "405cb5de-709f-535b-8c17-199c3bfc6068"
    );
    assert_eq!(
        derive_port_id(
            library.namespace,
            "lerp",
            CallablePortRole::Output,
            "result"
        )
        .unwrap()
        .as_raw()
        .to_string(),
        "0d1f58dd-bd83-5703-89e4-ae75e6252cd2"
    );
    assert_eq!(
        derive_parameter_id(library.namespace, "lerp", "level")
            .unwrap()
            .as_raw()
            .to_string(),
        "8bca56e1-81fe-52b3-a815-aceb974ea8c7"
    );
    library.name = "新标题".into();
    library.version = "2.0.0".into();
    library.functions[0].inputs.reverse();
    assert_eq!(
        id,
        derive_port_id(library.namespace, "lerp", CallablePortRole::Input, "a").unwrap()
    );
    assert_ne!(
        id,
        derive_port_id(library.namespace, "lerp", CallablePortRole::Output, "a").unwrap()
    );
    assert_ne!(
        id,
        derive_port_id(library.namespace, "other", CallablePortRole::Input, "a").unwrap()
    );
    assert!(derive_port_id(library.namespace, "lerp", CallablePortRole::Input, "../a").is_err());
}

#[test]
fn library_namespace_cannot_change_or_be_reused_by_another_library() {
    let library = fixture();
    let first = library.identity();
    let mut second = first.clone();
    second.version = "1.1.0".into();
    validate_catalog_identities(&[first.clone(), second.clone()]).unwrap();
    second.namespace = "6664b68d-3f24-4be4-b5ab-e3bc8f1e4d5c".parse().unwrap();
    assert!(validate_catalog_identities(&[first.clone(), second]).is_err());
    let mut alias = first.clone();
    alias.id = "org.example.other".into();
    assert!(validate_catalog_identities(&[first.clone(), alias]).is_err());
    assert!(validate_catalog_identities(&[first.clone(), first]).is_err());
}

#[test]
fn exact_references_validate_identity_digest_and_backend_without_claiming_hash_verification() {
    let mut library = fixture();
    let reference = exact(&library, false);
    let encoded = serde_json::to_string(&reference).unwrap();
    assert_eq!(
        serde_json::from_str::<ExactCallableRef>(&encoded).unwrap(),
        reference
    );
    reference
        .validate_against_library(
            &library,
            &reference.identity.contract_digest,
            Default::default(),
        )
        .unwrap();
    assert!(
        reference
            .validate_against_library(
                &library,
                &format!("sha256:{}", "d".repeat(64)),
                Default::default()
            )
            .is_err()
    );
    library.namespace = "6664b68d-3f24-4be4-b5ab-e3bc8f1e4d5c".parse().unwrap();
    assert!(
        reference
            .validate_against_library(
                &library,
                &reference.identity.contract_digest,
                Default::default()
            )
            .is_err()
    );
    let mut reference = reference;
    reference.identity.contract_digest = format!("sha256:{}", "A".repeat(64));
    assert!(reference.validate().is_err());
}

#[test]
fn scalar_wasm_profile_only_accepts_compute_tasks_and_real_u32_entry_indexes() {
    let mut library = fixture();
    let reference = exact(&library, true);
    assert!(
        reference
            .validate_against_library(
                &library,
                &reference.identity.contract_digest,
                Default::default()
            )
            .is_err()
    );
    library.functions[0].call_kind = CallableKind::Task;
    reference
        .validate_against_library(
            &library,
            &reference.identity.contract_digest,
            Default::default(),
        )
        .unwrap();
    let value = serde_json::to_value(&reference).unwrap();
    assert_eq!(value["implementation"]["entry_key"], json!(u32::MAX));
    for bad in [json!(-1), json!(4_294_967_296u64), json!("0")] {
        let mut value = value.clone();
        value["implementation"]["entry_key"] = bad;
        assert!(serde_json::from_value::<ExactCallableRef>(value).is_err());
    }
    library.functions[0]
        .capabilities
        .push("ui.read_value".into());
    assert!(
        reference
            .validate_against_library(
                &library,
                &reference.identity.contract_digest,
                Default::default()
            )
            .is_err()
    );
}

#[test]
fn business_errors_cannot_spoof_host_errors_or_enable_automatic_retry() {
    let mut library = fixture();
    library.functions[0].errors.push(CallableErrorSpec {
        code: "org.example.math.invalid_input".into(),
        name: "输入错误".into(),
        description: String::new(),
        retryable: false,
    });
    check(&library).unwrap();
    library.functions[0].errors[0].retryable = true;
    error(&library, LibraryErrorCode::InvalidSemantics);
    library.functions[0].errors[0].retryable = false;
    library.functions[0].errors[0].code = "cell.permission.denied".into();
    error(&library, LibraryErrorCode::InvalidIdentity);
}

#[test]
fn aggregate_and_per_item_budgets_are_enforced() {
    let library = fixture();
    for limits in [
        LibraryValidationLimits {
            functions: 0,
            ..Default::default()
        },
        LibraryValidationLimits {
            fields_per_group: 2,
            ..Default::default()
        },
        LibraryValidationLimits {
            total_fields: 3,
            ..Default::default()
        },
        LibraryValidationLimits {
            text_bytes: 10,
            ..Default::default()
        },
    ] {
        assert_eq!(
            library.validate(limits).unwrap_err().code,
            LibraryErrorCode::BudgetExceeded
        );
    }
    let mut library = fixture();
    let field = &mut library.functions[0].inputs[0];
    field.value_type = ScalarType::String;
    field.default = Some(crate::AuthorValue::String("中文".into()));
    let limits = LibraryValidationLimits {
        default_string_bytes: 5,
        ..Default::default()
    };
    assert_eq!(
        library.validate(limits).unwrap_err().code,
        LibraryErrorCode::BudgetExceeded
    );
    for version in ["1", "1.0", "01.0.0", "1.0.0-beta", "latest", "1.0.0 "] {
        library.version = version.into();
        error(&library, LibraryErrorCode::InvalidIdentity);
    }
}

#[test]
fn removed_generation_field_is_rejected_as_unknown_metadata() {
    let mut value = serde_json::to_value(fixture()).unwrap();
    value["format_generation"] = json!("cell-baseline-1");
    assert!(serde_json::from_value::<LibrarySpec>(value).is_err());
}

#[test]
fn number32_declares_rounding_without_a_second_transport_variant() {
    assert_eq!(
        serde_json::from_str::<ScalarType>(r#""number32""#).unwrap(),
        ScalarType::Number32
    );
    let original = ScalarValue::Number(16_777_217.);
    assert_eq!(
        original.normalized_for(ScalarType::Number).unwrap(),
        original
    );
    assert_eq!(
        original.normalized_for(ScalarType::Number32).unwrap(),
        ScalarValue::Number(16_777_216.)
    );
    let rounded = ScalarConstraints::Number {
        min: Some(1.),
        max: Some(1.),
    }
    .validate_value(
        ScalarType::Number32,
        &ScalarValue::Number(1. + 2f64.powi(-25)),
    )
    .unwrap();
    assert_eq!(rounded, ScalarValue::Number(1.));
    assert_eq!(rounded.value_type(), ScalarType::Number);
    assert!(
        ScalarValue::Number(f64::MAX)
            .normalized_for(ScalarType::Number32)
            .is_err()
    );
    assert!(
        ScalarConstraints::None
            .validate_value(ScalarType::Number32, &ScalarValue::Integer(1))
            .is_err()
    );
    assert!(
        ScalarConstraints::Integer {
            min: None,
            max: None
        }
        .validate_for(ScalarType::Number32)
        .is_err()
    );
}

#[test]
fn object_abi_pairs_only_with_node_v2_and_scalar_slot_tasks() {
    let mut library = fixture();
    let mut reference = exact(&library, true);
    for (abi, profile, accepted) in [
        (2, NODE_V2_WASM_PROFILE, true),
        (1, NODE_V2_WASM_PROFILE, false),
        (2, SCALAR_WASM_PROFILE, false),
        (3, NODE_V2_WASM_PROFILE, false),
    ] {
        let ImplementationRef::Wasm {
            abi_version,
            profile: actual,
            ..
        } = &mut reference.implementation
        else {
            unreachable!()
        };
        *abi_version = abi;
        *actual = profile.into();
        assert_eq!(reference.validate().is_ok(), accepted);
    }
    let function = &mut library.functions[0];
    function.call_kind = CallableKind::Task;
    function.determinism = CallableDeterminism::Unspecified;
    function.inputs.clear();
    let validate = |function: &CallableSpec| {
        validation::validate_wasm_callable(function, NODE_V2_WASM_PROFILE)
    };
    assert!(validate(function).is_err());
    function.parameters.push(CallableParameterSpec {
        key: OBJECT_SLOT_KEY.into(),
        name: "对象槽".into(),
        value_type: ScalarType::String,
        default: Some(AuthorValue::String(OBJECT_SLOT_DEFAULT.into())),
        constraints: ScalarConstraints::String {
            max_bytes: OBJECT_SLOT_MAX_BYTES,
        },
    });
    validate(function).unwrap();
    for ty in [ScalarType::Number32, ScalarType::Bytes, ScalarType::Color] {
        let mut bad = function.clone();
        bad.outputs[0].value_type = ty;
        assert!(validate(&bad).is_err());
    }
    function.parameters[0].default = None;
    assert!(validate(function).is_err());
}
