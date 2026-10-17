use blueprint_definition::PinType;
use cell_blueprint_function::{typed::*, *};
use std::collections::BTreeMap;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

// These hand-written traits publish source-less candidate leaves; the enclosing
// derived Record and actual immutable LibrarySpec remain the declaration gate.
#[derive(Debug, PartialEq)]
struct DocText(String);
#[derive(Debug, PartialEq)]
struct DataName(String);
impl BlueprintData for DocText {
    const DATA_TYPE: StaticDataType = StaticDataType::Text;
    fn from_data(v: &DataValue, c: &DataContext<'_>) -> NodeResult<Self> {
        let DataValue::Text(s) = v else {
            return Err(NodeError::invalid_input("Text required"));
        };
        c.reserve_conversion(s.len())?;
        Ok(Self(s.clone()))
    }
    fn into_data(self, c: &DataContext<'_>) -> NodeResult<DataValue> {
        let mut v = DataValue::Text(self.0);
        c.normalize(&mut v, Self::DATA_TYPE)?;
        Ok(v)
    }
}
impl BlueprintData for DataName {
    const DATA_TYPE: StaticDataType = StaticDataType::Name;
    fn from_data(v: &DataValue, c: &DataContext<'_>) -> NodeResult<Self> {
        let DataValue::Name(s) = v else {
            return Err(NodeError::invalid_input("Name required"));
        };
        c.reserve_conversion(s.len())?;
        Ok(Self(s.clone()))
    }
    fn into_data(self, c: &DataContext<'_>) -> NodeResult<DataValue> {
        let mut v = DataValue::Name(self.0);
        c.normalize(&mut v, Self::DATA_TYPE)?;
        Ok(v)
    }
}
#[derive(cell_blueprint_function::BlueprintData, Debug, PartialEq)]
#[blueprint(tag_enum, key = "state")]
enum State {
    #[blueprint(key = "ready")]
    Ready,
    #[blueprint(key = "done")]
    Done,
}
#[derive(cell_blueprint_function::BlueprintData, Debug, PartialEq)]
#[blueprint(record, key = "sample")]
struct Sample {
    #[blueprint(key = "count", min = 1)]
    count: u8,
    #[blueprint(key = "gain", min = 0.0, max = 2.0)]
    gain: f32,
    #[blueprint(key = "maximum")]
    maximum: i64,
    #[blueprint(key = "color")]
    color: Color,
    #[blueprint(key = "vector")]
    vector: Vector,
    #[blueprint(key = "text")]
    text: DocText,
    #[blueprint(key = "name")]
    name: DataName,
    #[blueprint(key = "state")]
    state: State,
}
#[derive(cell_blueprint_function::BlueprintData, Debug, PartialEq)]
#[blueprint(list, key = "samples", max_items = 4)]
struct Samples(Vec<Sample>);
#[derive(cell_blueprint_function::BlueprintData, Debug, PartialEq)]
#[blueprint(record, key = "config")]
struct Config {
    #[blueprint(key = "state")]
    state: State,
    #[blueprint(key = "offset")]
    offset: i64,
}
const SAMPLE: StaticAuthorValue = StaticAuthorValue::Record {
    ty: "sample",
    fields: &[
        ("count", StaticAuthorValue::Integer(255)),
        ("gain", StaticAuthorValue::Number(0.1)),
        ("maximum", StaticAuthorValue::Integer(i64::MAX)),
        ("color", StaticAuthorValue::Color([-0., 0.1, 1., 1.])),
        ("vector", StaticAuthorValue::Vector([-0., 0.1, 1.])),
        ("text", StaticAuthorValue::Text("汉字🦀\n")),
        ("name", StaticAuthorValue::Name("样本")),
        (
            "state",
            StaticAuthorValue::TagEnum {
                ty: "state",
                variant: "done",
            },
        ),
    ],
};
const SAMPLES: StaticAuthorValue = StaticAuthorValue::List {
    ty: "samples",
    items: &[SAMPLE],
};
const CONFIG: StaticAuthorValue = StaticAuthorValue::Record {
    ty: "config",
    fields: &[
        (
            "state",
            StaticAuthorValue::TagEnum {
                ty: "state",
                variant: "ready",
            },
        ),
        ("offset", StaticAuthorValue::Integer(i64::MIN)),
    ],
};
fn rust_defaults() -> (Samples, Config) {
    (
        Samples(vec![Sample {
            count: 255,
            gain: 0.1,
            maximum: i64::MAX,
            color: Color([-0., 0.1, 1., 1.]),
            vector: Vector([-0., 0.1, 1.]),
            text: DocText("汉字🦀\n".into()),
            name: DataName("样本".into()),
            state: State::Done,
        }]),
        Config {
            state: State::Ready,
            offset: i64::MIN,
        },
    )
}
fn algorithm(mut samples: Samples, config: Config) -> (Samples, State, Color, Vector, i64) {
    for v in &mut samples.0 {
        v.gain *= 2.;
    }
    (
        samples,
        config.state,
        Color([-0., 0.1, 1., 1.]),
        Vector([-0., 0.1, 1.]),
        config.offset,
    )
}
mod native_fixture {
    use super::*;
    #[blueprint_function(id="run",version="1.0.0",pure,call="function",deterministic,typed=true,
 inputs(samples(id="samples",default_value=super::SAMPLES)),parameters(config(id="config",default_value=super::CONFIG)),
 outputs(result(id="result"),state(id="state"),color(id="color"),vector(id="vector"),offset(id="offset")))]
    fn run(samples: Samples, config: Config) -> (Samples, State, Color, Vector, i64) {
        algorithm(samples, config)
    }
    blueprint_library! {id:"test.static_author",namespace:"51419c36-9808-45d2-a76d-83bfda45b3d5",version:"1.0.0",profile:"cell.typed.v1",types:[Sample,Samples,State,Config],functions:[run]}
}
mod task_fixture {
    use super::*;
    #[blueprint_function(id="run",version="1.0.0",pure,call="task",deterministic,typed=true,
 inputs(samples(id="samples",default_value=super::SAMPLES)),parameters(config(id="config",default_value=super::CONFIG)),
 outputs(result(id="result"),state(id="state"),color(id="color"),vector(id="vector"),offset(id="offset")))]
    fn run(samples: Samples, config: Config) -> (Samples, State, Color, Vector, i64) {
        algorithm(samples, config)
    }
    blueprint_library! {id:"test.static_author",namespace:"51419c36-9808-45d2-a76d-83bfda45b3d5",version:"1.0.0",profile:"cell.typed.v1",guest:true,types:[Sample,Samples,State,Config],functions:[run]}
}
fn namespace() -> CellId {
    "51419c36-9808-45d2-a76d-83bfda45b3d5".parse().unwrap()
}
fn task_library() -> NativeLibrary {
    task_fixture::blueprint_library(
        "static-test-1",
        vec![LibraryTarget::Native, LibraryTarget::Web],
    )
    .unwrap()
}
fn native_library() -> NativeLibrary {
    native_fixture::blueprint_library(
        "static-test-1",
        vec![LibraryTarget::Native, LibraryTarget::Web],
    )
    .unwrap()
}
fn assert_values(actual: &BTreeMap<String, DataValue>, expected: &BTreeMap<String, DataValue>) {
    assert_eq!(actual, expected);
    assert_eq!(format!("{actual:?}"), format!("{expected:?}"));
}
fn expected(lib: &LibrarySpec, samples: Samples, config: Config) -> BTreeMap<String, DataValue> {
    let c = DataContext::new(lib).unwrap();
    let direct = algorithm(samples, config);
    assert_eq!(direct.0.0[0].gain, 0.2f32);
    cell_blueprint_function::typed::OwnedOutputs::from_return(
        direct,
        &["result", "state", "color", "vector", "offset"],
        &c,
    )
    .unwrap()
    .into_values()
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn real_macro_native_guest_wire_and_rust_body_preserve_defaults_and_overrides() {
    let native = native_library();
    let task = task_library();
    let guest = task_fixture::blueprint_guest_library().unwrap();
    assert_eq!(task.spec(), guest.spec());
    let (samples, config) = rust_defaults();
    let direct = expected(native.spec(), samples, config);
    let actual = native
        .invoke_typed_exact(
            &native.exact_ref("run").unwrap(),
            Default::default(),
            Default::default(),
        )
        .unwrap();
    assert_values(actual.values(), &direct);
    let actual = guest
        .invoke_typed_task_body(0, Default::default(), Default::default())
        .unwrap();
    assert_values(actual.values(), &direct);
    let bytes = cell_blueprint_function::typed::wire::encode_request(
        task.spec(),
        &task.spec().functions[0],
        Default::default(),
        Default::default(),
    )
    .unwrap();
    let text = std::str::from_utf8(&bytes).unwrap();
    assert!(text.contains(&i64::MAX.to_string()));
    assert!(text.contains(&i64::MIN.to_string()));
    let args = cell_blueprint_function::typed::wire::decode_request(
        task.spec(),
        &task.spec().functions[0],
        &bytes,
        Default::default(),
    )
    .unwrap();
    let actual = guest
        .invoke_typed_task_body(0, args, Default::default())
        .unwrap();
    assert_values(actual.values(), &direct);
    let c = DataContext::new(task.spec()).unwrap();
    let config = Config {
        state: State::Done,
        offset: 9_007_199_254_740_993,
    }
    .into_data(&c)
    .unwrap();
    let args = cell_blueprint_function::typed::CallArguments {
        parameters: BTreeMap::from([("config".into(), config)]),
        ..Default::default()
    };
    let native_output = native
        .invoke_typed_exact(
            &native.exact_ref("run").unwrap(),
            args.clone(),
            Default::default(),
        )
        .unwrap();
    let bytes = cell_blueprint_function::typed::wire::encode_request(
        task.spec(),
        &task.spec().functions[0],
        args,
        Default::default(),
    )
    .unwrap();
    let args = cell_blueprint_function::typed::wire::decode_request(
        task.spec(),
        &task.spec().functions[0],
        &bytes,
        Default::default(),
    )
    .unwrap();
    let guest_output = guest
        .invoke_typed_task_body(0, args, Default::default())
        .unwrap();
    assert_values(native_output.values(), guest_output.values());
    assert_eq!(
        guest_output.values()["offset"],
        DataValue::Integer(9_007_199_254_740_993)
    );
    let state_id = derive_type_id(namespace(), "state").unwrap();
    assert_eq!(
        guest_output.values()["state"],
        DataValue::Enum {
            ty: PinType::NamedType(state_id),
            variant: derive_type_variant_id(namespace(), "state", "done").unwrap()
        }
    );
    assert_eq!(
        task.invoke_typed_exact(
            &task.exact_ref("run").unwrap(),
            Default::default(),
            Default::default()
        )
        .unwrap_err()
        .kind(),
        NodeErrorKind::UnsupportedCall
    );
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn compiled_macro_raw_metadata_default_ids_and_digests_match_actual_native_spec() {
    let raw = task_fixture::blueprint_guest_record();
    let decoded = cell_blueprint_function::typed::raw::decode_raw_library(raw).unwrap();
    let native = task_library();
    assert_eq!(&decoded.library, native.spec());
    assert_eq!(
        format!("{:?}", decoded.library),
        format!("{:?}", native.spec())
    );
    assert_eq!(decoded.entries[0].function_id, "run");
    assert_eq!(decoded.entries[0].entry_key, 0);
    assert_eq!(
        contract_digest(&decoded.library, "run").unwrap(),
        contract_digest(native.spec(), "run").unwrap()
    );
    assert_eq!(
        canonical_contract_bytes(&decoded.library, "run").unwrap(),
        canonical_contract_bytes(native.spec(), "run").unwrap()
    );
    let function = &decoded.library.functions[0];
    let c = DataContext::new(&decoded.library).unwrap();
    let (s, cfg) = rust_defaults();
    assert_eq!(
        function.inputs[0].default.as_ref().unwrap(),
        &s.into_data(&c).unwrap()
    );
    assert_eq!(
        function.parameters[0].default.as_ref().unwrap(),
        &cfg.into_data(&c).unwrap()
    );
    for end in [0, 8, raw.len() - 1] {
        assert!(cell_blueprint_function::typed::raw::decode_raw_library(&raw[..end]).is_err());
    }
    let mut tail = raw.to_vec();
    tail.push(0);
    assert!(cell_blueprint_function::typed::raw::decode_raw_library(&tail).is_err());
    assert!(cell_blueprint_function::guest::decode_raw_library(raw).is_err());
    assert!(cell_blueprint_function::guest::decode_buffer_raw_library(raw).is_err());
    // Mutate actual encoded defaults, rather than fabricating a raw header.
    let marker = [
        &[6u8][..],
        &7u32.to_le_bytes(),
        b"samples",
        &1u32.to_le_bytes(),
    ]
    .concat();
    let locations: Vec<_> = raw
        .windows(marker.len())
        .enumerate()
        .filter_map(|(i, w)| (w == marker).then_some(i))
        .collect();
    assert_eq!(locations.len(), 1);
    let start = locations[0];
    let mut bad = raw.to_vec();
    bad[start] = 255;
    assert!(cell_blueprint_function::typed::raw::decode_raw_library(&bad).is_err());
    let mut bad = raw.to_vec();
    let count = start + marker.len() - 4;
    bad[count..count + 4].copy_from_slice(&4097u32.to_le_bytes());
    assert!(cell_blueprint_function::typed::raw::decode_raw_library(&bad).is_err());
    let gain = [
        &4u32.to_le_bytes()[..],
        b"gain",
        &[2u8],
        &0.1f64.to_le_bytes(),
    ]
    .concat();
    let locations: Vec<_> = raw
        .windows(gain.len())
        .enumerate()
        .filter_map(|(i, w)| (w == gain).then_some(i))
        .collect();
    assert_eq!(locations.len(), 1);
    let mut bad = raw.to_vec();
    let value = locations[0] + gain.len() - 8;
    bad[value..value + 8].copy_from_slice(&f64::NAN.to_le_bytes());
    assert!(cell_blueprint_function::typed::raw::decode_raw_library(&bad).is_err());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn static_author_resolve_validates_complete_plan_and_returns_controlled_errors() {
    let good = SAMPLES.resolve(namespace()).unwrap();
    let lib = task_library();
    validate_library_author_field(
        &good,
        PinType::NamedType(derive_type_id(namespace(), "samples").unwrap()),
        ScalarType::Named(derive_type_id(namespace(), "samples").unwrap()),
        &ScalarConstraints::None,
        blueprint_definition::AuthorTypeContext::Library(&lib.spec().types),
        Default::default(),
    )
    .unwrap();
    let long: &'static str = Box::leak("x".repeat(65537).into_boxed_str());
    let list: &'static [StaticAuthorValue] =
        Box::leak(vec![StaticAuthorValue::Integer(0); 4097].into_boxed_slice());
    let fields: &'static [(&'static str, StaticAuthorValue)] =
        Box::leak(vec![("field", StaticAuthorValue::Integer(0)); 257].into_boxed_slice());
    let mut deep = StaticAuthorValue::Integer(1);
    for _ in 0..34 {
        deep = StaticAuthorValue::List {
            ty: "samples",
            items: Box::leak(vec![deep].into_boxed_slice()),
        };
    }
    let legal_text: &'static str = Box::leak("x".repeat(65536).into_boxed_str());
    let heavy: &'static [StaticAuthorValue] =
        Box::leak(vec![StaticAuthorValue::Text(legal_text); 17].into_boxed_slice());
    let cases = [
        StaticAuthorValue::Number(f64::INFINITY),
        StaticAuthorValue::Color([f32::NAN, 0., 0., 1.]),
        StaticAuthorValue::Vector([f64::INFINITY, 0., 0.]),
        StaticAuthorValue::List {
            ty: "Invalid",
            items: &[],
        },
        StaticAuthorValue::TagEnum {
            ty: "state",
            variant: "Invalid",
        },
        StaticAuthorValue::Record {
            ty: "sample",
            fields: &[
                ("count", StaticAuthorValue::Integer(1)),
                ("count", StaticAuthorValue::Integer(2)),
            ],
        },
        StaticAuthorValue::Text(long),
        StaticAuthorValue::List {
            ty: "samples",
            items: list,
        },
        StaticAuthorValue::Record {
            ty: "sample",
            fields,
        },
        StaticAuthorValue::List {
            ty: "samples",
            items: heavy,
        },
        deep,
    ];
    for value in cases {
        let result = std::panic::catch_unwind(|| value.resolve(namespace()));
        assert!(result.is_ok(), "resolve panicked");
        let error = result.unwrap().unwrap_err();
        assert!(matches!(
            error.kind(),
            NodeErrorKind::InvalidContract | NodeErrorKind::BudgetExceeded
        ));
    }
    // A resolver is not declaration authority: stable but unknown IDs can form
    // candidates, while the actual immutable declaration validator must reject.
    let foreign = StaticAuthorValue::TagEnum {
        ty: "state",
        variant: "foreign",
    }
    .resolve(namespace())
    .unwrap();
    assert!(
        validate_library_author_field(
            &foreign,
            PinType::NamedType(derive_type_id(namespace(), "state").unwrap()),
            ScalarType::Named(derive_type_id(namespace(), "state").unwrap()),
            &ScalarConstraints::None,
            blueprint_definition::AuthorTypeContext::Library(&lib.spec().types),
            Default::default()
        )
        .is_err()
    );
}
fn static_callable(inputs: &'static [StaticTypedField]) -> StaticTypedCallable {
    StaticTypedCallable {
        id: "test",
        version: "1.0.0",
        name: "Test",
        category: None,
        description: "",
        call_kind: CallableKind::Task,
        determinism: CallableDeterminism::InputDeterministic,
        inputs,
        parameters: &[],
        outputs: &[],
        errors: &[],
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn static_callable_spec_checks_inventory_and_aggregate_before_default_resolution() {
    let field = StaticTypedField {
        key: "value",
        name: "Value",
        data_type: StaticDataType::Primitive(ScalarType::String),
        default: Some(StaticAuthorValue::String("hello")),
        constraints: StaticConstraints::None,
        integer_bounds: None,
    };
    assert!(
        static_callable(Box::leak(vec![field].into_boxed_slice()))
            .spec(namespace(), "test.static_author", "Tests")
            .is_ok()
    );
    let fields = Box::leak(vec![field; 257].into_boxed_slice());
    let result = std::panic::catch_unwind(|| {
        static_callable(fields).spec(namespace(), "test.static_author", "Tests")
    });
    assert!(result.is_ok());
    let error = result.unwrap().unwrap_err();
    assert_eq!(error.kind(), NodeErrorKind::BudgetExceeded);
    assert!(error.message().contains("inventory"));
    let text: &'static str = Box::leak("x".repeat(65536).into_boxed_str());
    let mut fields = Vec::new();
    for i in 0..256 {
        let key: &'static str = Box::leak(format!("field_{i}").into_boxed_str());
        fields.push(StaticTypedField {
            key,
            default: Some(StaticAuthorValue::String(text)),
            ..field
        });
    }
    let fields = Box::leak(fields.into_boxed_slice());
    let error = static_callable(fields)
        .spec(namespace(), "test.static_author", "Tests")
        .unwrap_err();
    assert_eq!(error.kind(), NodeErrorKind::BudgetExceeded);
    assert!(error.message().contains("default tuple"));
}

mod legacy_byte_vectors {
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
    const PRIMITIVE_FIELDS: [StaticField; 5] =
        [FIELDS[0], FIELDS[1], FIELDS[2], FIELDS[3], FIELDS[4]];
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

    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    #[cfg_attr(not(target_arch = "wasm32"), test)]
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
}
