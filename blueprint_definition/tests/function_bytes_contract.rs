use blueprint_definition::{AuthorValue, PinType, function_library::*};

fn bytes_library() -> LibrarySpec {
    let mut spec: LibrarySpec = serde_json::from_str(include_str!(
        "../fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    let function = &mut spec.functions[0];
    function.call_kind = CallableKind::Task;
    function.inputs.truncate(1);
    function.inputs[0].value_type = ScalarType::Bytes;
    function.inputs[0].default = None;
    function.inputs[0].constraints = ScalarConstraints::Bytes {
        max_bytes: MAX_FUNCTION_BYTES,
    };
    function.outputs[0].value_type = ScalarType::Bytes;
    function.outputs[0].constraints = ScalarConstraints::None;
    spec
}

#[test]
fn buffer_profile_is_explicit_and_author_snapshot_cannot_upgrade_scalar_bytes() {
    let spec = bytes_library();
    let reference = |profile: &str| ExactCallableRef {
        identity: CallableIdentity {
            library: spec.identity(),
            function_id: spec.functions[0].id.clone(),
            contract_version: spec.functions[0].version.clone(),
            contract_digest: format!("sha256:{}", "a".repeat(64)),
        },
        implementation: ImplementationRef::Wasm {
            package_digest: format!("sha256:{}", "b".repeat(64)),
            module_digest: format!("sha256:{}", "c".repeat(64)),
            entry_key: 0,
            abi_version: 1,
            profile: profile.into(),
        },
    };
    for profile in [SCALAR_WASM_PROFILE, BUFFER_WASM_PROFILE] {
        let reference = reference(profile);
        reference.validate().unwrap();
        let resolved = reference.validate_against_library(
            &spec,
            &reference.identity.contract_digest,
            Default::default(),
        );
        let retained = blueprint_definition::LibraryImport {
            reference_owner: None,
            id: blueprint_definition::LibraryImportId::from_raw(spec.namespace),
            library: spec.clone(),
            callables: vec![reference],
            package_source: None,
        }
        .validate(Default::default());
        assert_eq!(resolved.is_ok(), profile == BUFFER_WASM_PROFILE);
        assert_eq!(retained.is_ok(), profile == BUFFER_WASM_PROFILE);
    }
    assert!(reference("cell.buffer.v2").validate().is_err());
    let mut bad = reference(BUFFER_WASM_PROFILE);
    if let ImplementationRef::Wasm { abi_version, .. } = &mut bad.implementation {
        *abi_version = 2;
    }
    assert!(bad.validate().is_err());
}

#[test]
fn bytes_stream_descriptor_roundtrip_preserves_exact_type_and_budget() {
    let spec = bytes_library();
    spec.validate(Default::default()).unwrap();
    let json = serde_json::to_string(&spec).unwrap();
    assert!(json.contains("\"value_type\":\"bytes\""));
    let reopened: LibrarySpec = serde_json::from_str(&json).unwrap();
    reopened.validate(Default::default()).unwrap();
    assert_eq!(spec, reopened);
    ScalarConstraints::Bytes { max_bytes: 0 }
        .validate_for(ScalarType::Bytes)
        .unwrap();
    ScalarConstraints::None
        .validate_for(ScalarType::Bytes)
        .unwrap();
}

#[test]
fn bytes_contract_refuses_defaults_parameters_mismatched_constraints_and_oversized_buffers() {
    let spec = bytes_library();
    for value in [
        ScalarValue::Boolean(false),
        ScalarValue::Integer(0),
        ScalarValue::Number(0.0),
        ScalarValue::String(String::new()),
    ] {
        let mut bad = spec.clone();
        bad.functions[0].inputs[0].default = Some(value.clone().into());
        assert!(bad.validate(Default::default()).is_err());
        assert!(value.normalized_for(ScalarType::Bytes).is_err());
        assert!(
            ScalarConstraints::None
                .validate_value(ScalarType::Bytes, &value)
                .is_err()
        );
    }
    let mut bad = spec.clone();
    bad.functions[0].parameters.push(CallableParameterSpec {
        key: "buffer_parameter".into(),
        name: "Buffer".into(),
        value_type: ScalarType::Bytes,
        default: None,
        constraints: ScalarConstraints::None,
    });
    assert_eq!(
        bad.validate(Default::default()).unwrap_err().code,
        LibraryErrorCode::InvalidSemantics
    );
    for constraints in [
        ScalarConstraints::String { max_bytes: 0 },
        ScalarConstraints::Integer {
            min: None,
            max: None,
        },
        ScalarConstraints::Number {
            min: None,
            max: None,
        },
    ] {
        assert!(constraints.validate_for(ScalarType::Bytes).is_err());
    }
    for ty in [
        ScalarType::Boolean,
        ScalarType::Integer,
        ScalarType::Number,
        ScalarType::Number32,
        ScalarType::String,
    ] {
        assert!(
            ScalarConstraints::Bytes { max_bytes: 0 }
                .validate_for(ty)
                .is_err()
        );
    }
    assert_eq!(
        ScalarConstraints::Bytes {
            max_bytes: MAX_FUNCTION_BYTES + 1
        }
        .validate_for(ScalarType::Bytes)
        .unwrap_err()
        .code,
        LibraryErrorCode::BudgetExceeded
    );
    for raw in [
        r#"{"kind":"bytes"}"#,
        r#"{"kind":"bytes","max_bytes":0,"min":0}"#,
        r#"{"kind":"bytes","max_bytes":0,"max_bytes":1}"#,
        r#"{"kind":"bytes","max_bytes":-1}"#,
    ] {
        assert!(serde_json::from_str::<ScalarConstraints>(raw).is_err());
    }
    assert!(serde_json::from_str::<ScalarValue>(r#"{"kind":"bytes","value":"forged"}"#).is_err());
}

#[test]
fn bytes_pin_requires_exact_stream_and_never_accepts_persistent_author_values() {
    assert!(PinType::Bytes.accepts(PinType::Bytes));
    for ty in [
        PinType::Any,
        PinType::String,
        PinType::Object,
        PinType::Handle,
        PinType::Resource,
        PinType::Flow,
    ] {
        assert!(!PinType::Bytes.accepts(ty));
        assert!(!ty.accepts(PinType::Bytes));
    }
    for value in [
        AuthorValue::None,
        AuthorValue::String(String::new()),
        AuthorValue::Integer(0),
        AuthorValue::Number(0.0),
        AuthorValue::Boolean(false),
    ] {
        assert!(value.validate_type(PinType::Bytes).is_err());
    }
    assert_eq!(PinType::Bytes.label(), "字节流");
    assert_eq!(serde_json::to_string(&PinType::Bytes).unwrap(), "\"bytes\"");
}

#[test]
fn exchange_schema_lists_numeric_and_buffer_types_with_stream_only_roles() {
    // Verify the published structure beside Rust's authoritative semantic gate.
    // This regression does not claim to be a general JSON Schema validator.
    let schema: serde_json::Value = serde_json::from_str(include_str!(
        "../../docs/architecture/schemas/blueprint-function-library-v1.schema.json"
    ))
    .unwrap();
    let defs = &schema["$defs"];
    let types = defs["field"]["properties"]["value_type"]["oneOf"][0]["enum"]
        .as_array()
        .unwrap();
    assert!(types.contains(&serde_json::json!("number32")));
    assert!(types.contains(&serde_json::json!("bytes")));
    let byte_constraint = defs["constraints"]["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .find(|variant| variant["properties"]["kind"]["const"] == "bytes")
        .unwrap();
    assert_eq!(byte_constraint["properties"]["max_bytes"]["minimum"], 0);
    assert_eq!(
        byte_constraint["properties"]["max_bytes"]["maximum"],
        MAX_FUNCTION_BYTES
    );
    assert_eq!(
        defs["field"]["allOf"][0]["then"]["not"]["required"][0],
        "default"
    );
    assert_eq!(
        defs["parameter"]["allOf"][1]["properties"]["value_type"]["not"]["anyOf"][0]["const"],
        "bytes"
    );
    assert_eq!(defs["output"]["allOf"][1]["not"]["required"][0], "default");
    assert_eq!(
        defs["callable"]["properties"]["parameters"]["items"]["$ref"],
        "#/$defs/parameter"
    );
    assert_eq!(
        defs["callable"]["properties"]["outputs"]["items"]["$ref"],
        "#/$defs/output"
    );
    assert_eq!(schema["properties"]["schema_version"]["const"], 1);
}
