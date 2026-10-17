//! Fixed byte vectors hand-encoded from the published v1 raw field/tag order.
use cell_blueprint_function::{guest::*, *};

const FIELDS: [StaticField; 6] = [
    StaticField {
        key: "bool",
        name: "Bool",
        value_type: ScalarType::Boolean,
        default: None,
        constraints: StaticConstraints::None,
    },
    StaticField {
        key: "int",
        name: "Int",
        value_type: ScalarType::Integer,
        default: None,
        constraints: StaticConstraints::None,
    },
    StaticField {
        key: "number",
        name: "Number",
        value_type: ScalarType::Number,
        default: None,
        constraints: StaticConstraints::None,
    },
    StaticField {
        key: "text",
        name: "Text",
        value_type: ScalarType::String,
        default: None,
        constraints: StaticConstraints::None,
    },
    StaticField {
        key: "number32",
        name: "Number32",
        value_type: ScalarType::Number32,
        default: None,
        constraints: StaticConstraints::None,
    },
    StaticField {
        key: "bytes",
        name: "Bytes",
        value_type: ScalarType::Bytes,
        default: None,
        constraints: StaticConstraints::None,
    },
];
const PRIMITIVE_FIELDS: [StaticField; 5] = [FIELDS[0], FIELDS[1], FIELDS[2], FIELDS[3], FIELDS[4]];
const CALLABLE: StaticCallable = StaticCallable {
    host_context: None,
    id: "pass",
    version: "1.0.0",
    name: "Pass",
    category: None,
    description: "",
    effect: CallableEffect::Compute,
    call_kind: CallableKind::Task,
    determinism: CallableDeterminism::InputDeterministic,
    query_epoch: QueryEpoch::None,
    state_model: CallableStateModel::Invocation,
    inputs: &PRIMITIVE_FIELDS,
    parameters: &[],
    outputs: &[],
    capabilities: &[],
    errors: &[],
};
const SCALAR: StaticLibrary = StaticLibrary {
    id: "org.example.raw",
    namespace: "00000000-0000-4000-8000-000000000001",
    version: "1.0.0",
    name: "Raw",
    description: "",
    category: "Tests",
    functions: &[CALLABLE],
};
const BUFFER: StaticLibrary = StaticLibrary {
    functions: &[StaticCallable {
        inputs: &FIELDS,
        ..CALLABLE
    }],
    ..SCALAR
};
const SCALAR_BYTES: [u8; raw_record_len(&SCALAR)] = encode_raw_library(&SCALAR);
const BUFFER_BYTES: [u8; buffer_raw_record_len(&BUFFER)] = encode_buffer_raw_library(&BUFFER);

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn scalar_and_buffer_raw_v1_headers_field_tags_and_byte_vectors_are_unchanged() {
    assert_eq!(
        hex(&SCALAR_BYTES),
        "43454c4c42504631fc0000000f0000006f72672e6578616d706c652e7261772400000030303030303030302d303030302d343030302d383030302d30303030303030303030303105000000312e302e30030000005261770000000005000000546573747301000000040000007061737305000000312e302e300400000050617373000000000000010100000500000004000000626f6f6c04000000426f6f6c00000003000000696e7403000000496e74010000060000006e756d626572060000004e756d62657202000004000000746578740400000054657874030000080000006e756d6265723332080000004e756d626572333204000000000000000000000000000000000000"
    );
    assert_eq!(
        hex(&BUFFER_BYTES),
        "43454c4c42424631110100000f0000006f72672e6578616d706c652e7261772400000030303030303030302d303030302d343030302d383030302d30303030303030303030303105000000312e302e30030000005261770000000005000000546573747301000000040000007061737305000000312e302e300400000050617373000000000000010100000600000004000000626f6f6c04000000426f6f6c00000003000000696e7403000000496e74010000060000006e756d626572060000004e756d62657202000004000000746578740400000054657874030000080000006e756d6265723332080000004e756d626572333204000005000000627974657305000000427974657305000000000000000000000000000000000000"
    );
    let scalar = decode_raw_library(&SCALAR_BYTES).unwrap();
    let buffer = decode_buffer_raw_library(&BUFFER_BYTES).unwrap();
    assert!(scalar.library.types.is_empty());
    assert!(buffer.library.types.is_empty());
    assert_eq!(scalar.library.functions[0].inputs.len(), 5);
    assert_eq!(
        buffer.library.functions[0].inputs[5].value_type,
        ScalarType::Bytes
    );
    assert!(decode_buffer_raw_library(&SCALAR_BYTES).is_err());
    assert!(decode_raw_library(&BUFFER_BYTES).is_err());
}
