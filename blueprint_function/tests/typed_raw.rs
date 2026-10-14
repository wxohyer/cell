use cell_blueprint_function::{typed::raw::*, typed::*, *};
#[derive(cell_blueprint_function::BlueprintData)]
#[blueprint(record, key = "point", name = "Point")]
struct Point {
    #[blueprint(key = "count", min = 1)]
    count: u8,
    #[blueprint(key = "gain", min = 0.0, max = 2.0)]
    gain: f32,
}
#[derive(cell_blueprint_function::BlueprintData)]
#[blueprint(list, key = "points", name = "Points", max_items = 4)]
struct Points(Vec<Point>);
const FUNCTION: StaticTypedCallable = StaticTypedCallable {
    id: "transform",
    version: "1.0.0",
    name: "Transform",
    category: None,
    description: "Typed raw conformance",
    call_kind: CallableKind::Task,
    determinism: CallableDeterminism::InputDeterministic,
    inputs: &[(StaticTypedField {
        key: "input",
        name: "Input",
        data_type: Points::DATA_TYPE,
        default: None,
        constraints: StaticConstraints::None,
        integer_bounds: None,
    })
    .checked(false)],
    parameters: &[(StaticTypedField {
        key: "scale",
        name: "Scale",
        data_type: <f32 as BlueprintData>::DATA_TYPE,
        default: Some(cell_blueprint_function::guest::StaticScalar::Number(0.1)),
        constraints: StaticConstraints::Number {
            min: Some(0.0),
            max: Some(2.0),
        },
        integer_bounds: None,
    })
    .checked(true)],
    outputs: &[(StaticTypedField {
        key: "result",
        name: "Result",
        data_type: Points::DATA_TYPE,
        default: None,
        constraints: StaticConstraints::None,
        integer_bounds: None,
    })
    .checked(false)],
    errors: &[cell_blueprint_function::guest::StaticError {
        key: "invalid",
        name: "Invalid",
        description: "Invalid input",
    }],
};
const LIBRARY: StaticTypedLibrary = StaticTypedLibrary {
    id: "test.typed_raw",
    namespace: "51419c36-9808-45d2-a76d-83bfda45b3d5",
    version: "1.0.0",
    name: "Typed raw",
    description: "Static source",
    category: "Data",
    types: &[Point::DECLARATION.unwrap(), Points::DECLARATION.unwrap()],
    functions: &[FUNCTION],
};
const LENGTH: usize = raw_record_len(&LIBRARY);
static RECORD: [u8; LENGTH] = encode_raw_library::<LENGTH>(&LIBRARY);
#[test]
fn native_description_and_compiled_typed_raw_share_full_ids_numeric_contract_and_hash() {
    let decoded = decode_raw_library(&RECORD).unwrap();
    let namespace = LIBRARY.namespace.parse().unwrap();
    let expected = LibrarySpec {
        schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
        schema_version: 1,
        id: LIBRARY.id.into(),
        namespace,
        version: LIBRARY.version.into(),
        name: LIBRARY.name.into(),
        description: LIBRARY.description.into(),
        types: LIBRARY
            .types
            .iter()
            .map(|d| d.resolve(namespace).unwrap())
            .collect(),
        functions: vec![
            FUNCTION
                .spec(namespace, LIBRARY.id, LIBRARY.category)
                .unwrap(),
        ],
    };
    assert_eq!(decoded.library, expected);
    assert_eq!(
        canonical_library_type_contract_bytes(&decoded.library).unwrap(),
        canonical_library_type_contract_bytes(&expected).unwrap()
    );
    assert_eq!(
        contract_digest(&decoded.library, "transform").unwrap(),
        contract_digest(&expected, "transform").unwrap()
    );
    assert_eq!(decoded.entries[0].entry_key, 0);
    assert_eq!(decoded.entries[0].function_id, "transform");
    assert!(cell_blueprint_function::guest::decode_raw_library(&RECORD).is_err());
    assert!(cell_blueprint_function::guest::decode_buffer_raw_library(&RECORD).is_err());
}
#[test]
fn typed_raw_rejects_truncation_tail_wrong_magic_and_count_budgets() {
    for n in [0, 8, 12, RECORD.len() - 1] {
        assert!(decode_raw_library(&RECORD[..n]).is_err());
    }
    let mut tail = RECORD.to_vec();
    tail.push(0);
    assert!(decode_raw_library(&tail).is_err());
    let mut magic = RECORD.to_vec();
    magic[0] = 0;
    assert!(decode_raw_library(&magic).is_err());
    let mut huge = vec![0; 1024 * 1024 + 1];
    huge[..8].copy_from_slice(&RECORD[..8]);
    assert!(decode_raw_library(&huge).is_err());
}
