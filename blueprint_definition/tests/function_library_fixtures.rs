use blueprint_definition::function_library::{LibrarySpec, LibraryValidationLimits};

const VALID: &str = include_str!("../fixtures/function_library/scalar-library.json");

#[test]
fn identity_derivation_matches_independent_uuid_v5_golden_vectors() {
    use blueprint_definition::function_library::{
        CallablePortRole, derive_parameter_id, derive_port_id,
    };
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../fixtures/function_library/field-identities.json"
    ))
    .unwrap();
    let namespace = fixture["namespace"].as_str().unwrap().parse().unwrap();
    for row in fixture["cases"].as_array().unwrap() {
        let function = row["function"].as_str().unwrap();
        let key = row["key"].as_str().unwrap();
        let actual = match row["role"].as_str().unwrap() {
            "input" => derive_port_id(namespace, function, CallablePortRole::Input, key)
                .unwrap()
                .to_string(),
            "output" => derive_port_id(namespace, function, CallablePortRole::Output, key)
                .unwrap()
                .to_string(),
            "parameter" => derive_parameter_id(namespace, function, key)
                .unwrap()
                .to_string(),
            _ => unreachable!(),
        };
        assert_eq!(actual, row["expected"].as_str().unwrap());
    }
}

#[test]
fn published_scalar_fixture_round_trips_through_the_contract_gate() {
    let spec: LibrarySpec = serde_json::from_str(VALID).unwrap();
    spec.validate(LibraryValidationLimits::default()).unwrap();
    let encoded = serde_json::to_vec(&spec).unwrap();
    let reopened: LibrarySpec = serde_json::from_slice(&encoded).unwrap();
    reopened
        .validate(LibraryValidationLimits::default())
        .unwrap();
    assert_eq!(spec, reopened);
}

#[test]
fn unsafe_semantic_declarations_in_external_fixtures_are_rejected() {
    for (fixture, replacement) in [
        ("\"input_deterministic\"", "\"unspecified\""),
        ("\"effect\": \"compute\"", "\"effect\": \"query\""),
        ("\"schema_version\": 1", "\"schema_version\": 2"),
        ("\"cell.blueprint_function_library\"", "\"cell.unknown\""),
    ] {
        assert!(
            VALID.contains(fixture),
            "negative fixture replacement must match"
        );
        let bytes = VALID.replacen(fixture, replacement, 1);
        let spec: LibrarySpec = serde_json::from_str(&bytes).unwrap();
        assert!(spec.validate(LibraryValidationLimits::default()).is_err());
    }
}

#[test]
fn wire_rejects_duplicate_fields_and_unknown_types_instead_of_guessing() {
    for bytes in [
        VALID.replacen(
            "\"effect\": \"compute\",",
            "\"effect\": \"compute\", \"effect\": \"write\",",
            1,
        ),
        VALID.replacen("\"value_type\": \"number\"", "\"value_type\": \"u64\"", 1),
        VALID.replacen(
            "\"kind\": \"number\", \"value\": 0.0",
            "\"kind\": \"integer\", \"value\": 42",
            1,
        ),
    ] {
        assert!(serde_json::from_str::<LibrarySpec>(&bytes).is_err());
    }
}
