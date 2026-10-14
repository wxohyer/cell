use blueprint_definition::{function_library::*, *};
use std::collections::BTreeMap;
fn namespace() -> cell_id::CellId {
    "8e5b814c-0e90-47a2-ae2a-d0f4c40564c2".parse().unwrap()
}
fn tid(key: &str) -> TypeId {
    derive_type_id(namespace(), key).unwrap()
}
fn fid(key: &str) -> FieldId {
    derive_type_field_id(namespace(), "record", key).unwrap()
}
fn variant(key: &str) -> VariantId {
    derive_type_variant_id(namespace(), "state", key).unwrap()
}
fn number32() -> Option<NumericContract> {
    Some(NumericContract {
        value_type: ScalarType::Number32,
        constraints: ScalarConstraints::Number {
            min: Some(-1.),
            max: Some(2.),
        },
    })
}
fn declarations() -> Vec<TypeDeclaration> {
    let member = |key: &str, data_type, numeric| StructFieldDeclaration {
        id: fid(key),
        name: key.into(),
        data_type,
        numeric,
    };
    vec![
        TypeDeclaration {
            id: tid("state"),
            name: "State".into(),
            body: TypeDeclarationKind::Enum {
                variants: vec![
                    EnumVariantDeclaration {
                        id: variant("ready"),
                        name: "Ready".into(),
                    },
                    EnumVariantDeclaration {
                        id: variant("done"),
                        name: "Done".into(),
                    },
                ],
            },
        },
        TypeDeclaration {
            id: tid("integers"),
            name: "Integers".into(),
            body: TypeDeclarationKind::Array {
                element: PinType::Integer,
                element_numeric: None,
                max_items: 4,
            },
        },
        TypeDeclaration {
            id: tid("options"),
            name: "Options".into(),
            body: TypeDeclarationKind::Array {
                element: PinType::Number,
                element_numeric: number32(),
                max_items: 4,
            },
        },
        TypeDeclaration {
            id: tid("record"),
            name: "Record".into(),
            body: TypeDeclarationKind::Struct {
                fields: vec![
                    member("minimum", PinType::Integer, None),
                    member("maximum", PinType::Integer, None),
                    member("gain", PinType::Number, number32()),
                    member("color", PinType::Color, None),
                    member("vector", PinType::Vector, None),
                    member("text", PinType::Text, None),
                    member("name", PinType::Name, None),
                    member("state", PinType::NamedType(tid("state")), None),
                    member("counts", PinType::NamedType(tid("integers")), None),
                ],
            },
        },
        TypeDeclaration {
            id: tid("rows"),
            name: "Rows".into(),
            body: TypeDeclarationKind::Array {
                element: PinType::NamedType(tid("record")),
                element_numeric: None,
                max_items: 4,
            },
        },
    ]
}
fn record() -> AuthorValue {
    AuthorValue::Struct {
        ty: PinType::NamedType(tid("record")),
        fields: BTreeMap::from([
            (fid("minimum"), AuthorValue::Integer(i64::MIN)),
            (fid("maximum"), AuthorValue::Integer(i64::MAX)),
            (fid("gain"), AuthorValue::Number(0.1)),
            (fid("color"), AuthorValue::Color([-0., 0.1, 1., 1.])),
            (fid("vector"), AuthorValue::Vector([-0., 0.1, 1.])),
            (fid("text"), AuthorValue::Text("汉字🦀\n".into())),
            (fid("name"), AuthorValue::Name("样本".into())),
            (
                fid("state"),
                AuthorValue::Enum {
                    ty: PinType::NamedType(tid("state")),
                    variant: variant("done"),
                },
            ),
            (
                fid("counts"),
                AuthorValue::Array {
                    ty: PinType::NamedType(tid("integers")),
                    items: vec![
                        AuthorValue::Integer(9_007_199_254_740_993),
                        AuthorValue::Integer(-9_007_199_254_740_993),
                    ],
                },
            ),
        ]),
    }
}
fn rows() -> AuthorValue {
    AuthorValue::Array {
        ty: PinType::NamedType(tid("rows")),
        items: vec![record()],
    }
}
fn options() -> AuthorValue {
    AuthorValue::Array {
        ty: PinType::NamedType(tid("options")),
        items: vec![AuthorValue::Number(0.1), AuthorValue::Number(-0.)],
    }
}
fn port(key: &str, value_type: ScalarType, default: Option<AuthorValue>) -> CallablePortSpec {
    CallablePortSpec {
        key: key.into(),
        name: key.into(),
        value_type,
        default,
        constraints: ScalarConstraints::None,
    }
}
fn parameter(
    key: &str,
    value_type: ScalarType,
    default: Option<AuthorValue>,
) -> CallableParameterSpec {
    CallableParameterSpec {
        key: key.into(),
        name: key.into(),
        value_type,
        default,
        constraints: ScalarConstraints::None,
    }
}
fn library() -> LibrarySpec {
    let mut lib: LibrarySpec = serde_json::from_str(include_str!(
        "../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    lib.id = "test.author".into();
    lib.types = declarations();
    let f = &mut lib.functions[0];
    f.id = "probe".into();
    f.inputs = vec![port("rows", ScalarType::Named(tid("rows")), Some(rows()))];
    f.parameters = vec![
        parameter(
            "options",
            ScalarType::Named(tid("options")),
            Some(options()),
        ),
        parameter("choose", ScalarType::Integer, Some(AuthorValue::Integer(7))),
    ];
    f.outputs = vec![port("result", ScalarType::Integer, None)];
    f.errors = vec![CallableErrorSpec {
        code: "test.author.range".into(),
        name: "Range".into(),
        description: "business failure".into(),
        retryable: false,
    }];
    lib
}
fn normalize(
    lib: &LibrarySpec,
    value: &mut AuthorValue,
    type_key: &str,
    limits: LibraryAuthorValueLimits,
) -> Result<LibraryAuthorValueCost, LibraryValidationError> {
    normalize_library_author_field(
        value,
        PinType::NamedType(tid(type_key)),
        ScalarType::Named(tid(type_key)),
        &ScalarConstraints::None,
        AuthorTypeContext::Library(&lib.types),
        limits,
    )
}

use cell_blueprint_function::typed as data;
use cell_blueprint_function::{
    NativeCallable, NativeInvoker, NativeLibrary, NodeError, NodeErrorKind, NodeResult,
    canonical_contract_bytes, contract_digest,
};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
std::thread_local! {static BODY_CALLS:std::cell::Cell<usize>=const {std::cell::Cell::new(0)};}
fn calls() -> usize {
    BODY_CALLS.with(|c| c.get())
}
fn reset() {
    BODY_CALLS.with(|c| c.set(0));
}
fn invoke(input: &data::PreparedInputs<'_>) -> NodeResult<data::OwnedOutputs> {
    BODY_CALLS.with(|c| c.set(c.get() + 1));
    let choose = input.get_parameter::<i64>("choose")?;
    if choose < 0 {
        return Err(
            NodeError::business("test.author.range", "choose is negative").with_field("choose"),
        );
    }
    data::OwnedOutputs::from_return(choose, &["result"], input.context())
}
fn native(spec: LibrarySpec) -> NativeLibrary {
    NativeLibrary::new_typed(
        spec.identity(),
        spec.name,
        spec.description,
        spec.types,
        spec.functions
            .into_iter()
            .map(|f| NativeCallable::new(f, NativeInvoker::TypedCompute(invoke)))
            .collect(),
        "author-values-test-1".into(),
        vec![LibraryTarget::Native, LibraryTarget::Web],
    )
    .unwrap()
}
fn request(spec: &LibrarySpec, args: data::CallArguments) -> data::CallArguments {
    let mut task = spec.clone();
    task.functions[0].call_kind = CallableKind::Task;
    let bytes =
        data::wire::encode_request(&task, &task.functions[0], args, Default::default()).unwrap();
    let raw = std::str::from_utf8(&bytes).unwrap();
    assert!(raw.contains("9223372036854775807"));
    assert!(raw.contains("-9223372036854775808"));
    data::wire::decode_request(&task, &task.functions[0], &bytes, Default::default()).unwrap()
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn complete_default_tuple_and_explicit_parameter_overrides_preserve_all_values() {
    let spec = library();
    spec.validate(Default::default()).unwrap();
    let args = request(&spec, Default::default());
    let mut expected = rows();
    normalize(&spec, &mut expected, "rows", Default::default()).unwrap();
    assert_eq!(args.inputs["rows"], expected);
    assert_eq!(
        format!("{:?}", args.inputs["rows"]),
        format!("{expected:?}")
    );
    let mut expected_options = options();
    normalize(&spec, &mut expected_options, "options", Default::default()).unwrap();
    assert_eq!(args.parameters["options"], expected_options);
    assert_eq!(
        format!("{:?}", args.parameters["options"]),
        format!("{expected_options:?}")
    );
    assert_eq!(args.parameters["choose"], AuthorValue::Integer(7));
    let override_options = AuthorValue::Array {
        ty: PinType::NamedType(tid("options")),
        items: vec![AuthorValue::Number(0.25)],
    };
    let supplied = data::CallArguments {
        parameters: BTreeMap::from([
            ("options".into(), override_options.clone()),
            ("choose".into(), AuthorValue::Integer(11)),
        ]),
        ..Default::default()
    };
    let args = request(&spec, supplied.clone());
    assert_eq!(args.parameters["options"], override_options);
    assert_eq!(args.parameters["choose"], AuthorValue::Integer(11));
    let registered = native(spec);
    reset();
    let output = registered
        .invoke_typed_exact(
            &registered.exact_ref("probe").unwrap(),
            supplied,
            Default::default(),
        )
        .unwrap();
    assert_eq!(output.values()["result"], AuthorValue::Integer(11));
    assert_eq!(calls(), 1);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn late_missing_and_low_tuple_budget_fail_before_the_body() {
    let mut spec = library();
    spec.functions[0]
        .parameters
        .push(parameter("late", ScalarType::Named(tid("options")), None));
    let registered = native(spec);
    reset();
    let error = registered
        .invoke_typed_exact(
            &registered.exact_ref("probe").unwrap(),
            Default::default(),
            Default::default(),
        )
        .unwrap_err();
    assert_eq!(error.kind(), NodeErrorKind::InvalidInput);
    assert_eq!(error.field(), Some("late"));
    assert_eq!(calls(), 0);
    let registered = native(library());
    for limits in [
        data::DataLimits {
            total_bytes: 1,
            ..Default::default()
        },
        data::DataLimits {
            nodes: 1,
            ..Default::default()
        },
        data::DataLimits {
            value_bytes: 1,
            ..Default::default()
        },
    ] {
        reset();
        let error = registered
            .invoke_typed_exact(
                &registered.exact_ref("probe").unwrap(),
                Default::default(),
                limits,
            )
            .unwrap_err();
        assert_eq!(error.kind(), NodeErrorKind::BudgetExceeded);
        assert_eq!(calls(), 0);
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn two_equal_default_fields_are_charged_as_two_copies() {
    // Each top-level BTreeMap entry reserves a sparse row before cloning.
    const MAP_ROW: usize = 2048;
    // The successful body reads one i64 and constructs one output map/tuple.
    // Keep its conversions below the cost of another complete compound default.
    const OUTPUT_ALLOWANCE: usize = 8192;
    let original = library();
    let one_cost = library_author_value_copy_cost(
        original.functions[0].inputs[0].default.as_ref().unwrap(),
        Default::default(),
    )
    .unwrap()
    .bytes;
    let other_cost: usize = original.functions[0]
        .parameters
        .iter()
        .map(|f| {
            library_author_value_copy_cost(f.default.as_ref().unwrap(), Default::default())
                .unwrap()
                .bytes
                + f.key.len()
                + MAP_ROW
        })
        .sum();
    assert!(one_cost + "same_rows".len() + MAP_ROW > OUTPUT_ALLOWANCE);
    let tightened = one_cost + "rows".len() + MAP_ROW + other_cost + OUTPUT_ALLOWANCE;
    let single = native(original.clone());
    reset();
    assert!(
        single
            .invoke_typed_exact(
                &single.exact_ref("probe").unwrap(),
                Default::default(),
                data::DataLimits {
                    total_bytes: tightened,
                    ..Default::default()
                }
            )
            .is_ok()
    );
    assert_eq!(calls(), 1);
    let mut double = original;
    double.functions[0].inputs.push(port(
        "same_rows",
        ScalarType::Named(tid("rows")),
        Some(rows()),
    ));
    let double = native(double);
    reset();
    let error = double
        .invoke_typed_exact(
            &double.exact_ref("probe").unwrap(),
            Default::default(),
            data::DataLimits {
                total_bytes: tightened,
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(error.kind(), NodeErrorKind::BudgetExceeded);
    assert!(error.message().contains("before clone"));
    assert_eq!(calls(), 0);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn invalid_overrides_do_not_fall_back_to_defaults_and_business_failure_has_no_outputs() {
    let spec = library();
    let registered = native(spec.clone());
    for value in [
        AuthorValue::None,
        AuthorValue::Integer(1),
        AuthorValue::Array {
            ty: PinType::NamedType(tid("options")),
            items: vec![AuthorValue::Number(3.)],
        },
        AuthorValue::Array {
            ty: PinType::NamedType(tid("foreign")),
            items: vec![],
        },
    ] {
        reset();
        let supplied = data::CallArguments {
            parameters: BTreeMap::from([("options".into(), value)]),
            ..Default::default()
        };
        let error = registered
            .invoke_typed_exact(
                &registered.exact_ref("probe").unwrap(),
                supplied,
                Default::default(),
            )
            .unwrap_err();
        assert!(matches!(
            error.kind(),
            NodeErrorKind::InvalidInput | NodeErrorKind::BudgetExceeded
        ));
        assert_eq!(calls(), 0);
    }
    reset();
    let error = registered
        .invoke_typed_exact(
            &registered.exact_ref("probe").unwrap(),
            data::CallArguments {
                parameters: BTreeMap::from([("choose".into(), AuthorValue::Integer(-1))]),
                ..Default::default()
            },
            Default::default(),
        )
        .unwrap_err();
    assert_eq!(error.kind(), NodeErrorKind::Business);
    assert_eq!(error.code(), "test.author.range");
    assert_eq!(error.field(), Some("choose"));
    assert_eq!(calls(), 1);
    let mut task = spec;
    task.functions[0].call_kind = CallableKind::Task;
    let (status, bytes) =
        data::wire::encode_response(&task, &task.functions[0], Err(error), Default::default())
            .unwrap();
    assert_eq!(status, 1);
    let parsed: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert!(parsed.get("outputs").is_none());
    assert!(
        data::wire::decode_response(
            &task,
            &task.functions[0],
            status,
            &bytes,
            Default::default()
        )
        .is_err()
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn compound_defaults_digest_normalizes_float_bits_and_changes_for_each_leaf() {
    let original = library();
    let before = original.clone();
    let digest = contract_digest(&original, "probe").unwrap();
    assert_eq!(original, before);
    let mut equivalent = original.clone();
    let mut value = rows();
    normalize(&equivalent, &mut value, "rows", Default::default()).unwrap();
    equivalent.functions[0].inputs[0].default = Some(value);
    let mut value = options();
    normalize(&equivalent, &mut value, "options", Default::default()).unwrap();
    equivalent.functions[0].parameters[0].default = Some(value);
    assert_eq!(contract_digest(&equivalent, "probe").unwrap(), digest);
    for leaf in [
        "minimum", "maximum", "gain", "color", "vector", "text", "name", "state", "counts",
    ] {
        let mut changed = original.clone();
        let Some(AuthorValue::Array { items, .. }) = &mut changed.functions[0].inputs[0].default
        else {
            panic!()
        };
        let AuthorValue::Struct { fields, .. } = &mut items[0] else {
            panic!()
        };
        match leaf {
            "minimum" => {
                fields.insert(fid(leaf), AuthorValue::Integer(i64::MIN + 1));
            }
            "maximum" => {
                fields.insert(fid(leaf), AuthorValue::Integer(i64::MAX - 1));
            }
            "gain" => {
                fields.insert(fid(leaf), AuthorValue::Number(0.2));
            }
            "color" => {
                fields.insert(fid(leaf), AuthorValue::Color([0., 0.2, 1., 1.]));
            }
            "vector" => {
                fields.insert(fid(leaf), AuthorValue::Vector([0., 0.2, 1.]));
            }
            "text" => {
                fields.insert(fid(leaf), AuthorValue::Text("不同".into()));
            }
            "name" => {
                fields.insert(fid(leaf), AuthorValue::Name("不同".into()));
            }
            "state" => {
                fields.insert(
                    fid(leaf),
                    AuthorValue::Enum {
                        ty: PinType::NamedType(tid("state")),
                        variant: variant("ready"),
                    },
                );
            }
            _ => {
                fields.insert(
                    fid(leaf),
                    AuthorValue::Array {
                        ty: PinType::NamedType(tid("integers")),
                        items: vec![AuthorValue::Integer(1)],
                    },
                );
            }
        }
        assert_ne!(
            contract_digest(&changed, "probe").unwrap(),
            digest,
            "leaf omitted from digest: {leaf}"
        );
    }
    let canonical = canonical_contract_bytes(&original, "probe").unwrap();
    assert!(
        std::str::from_utf8(&canonical)
            .unwrap()
            .contains("9223372036854775807")
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn parameter_only_named_layout_is_part_of_the_callable_digest() {
    let mut spec = library();
    spec.functions[0].inputs = vec![port(
        "flag",
        ScalarType::Boolean,
        Some(AuthorValue::Boolean(true)),
    )];
    spec.validate(Default::default()).unwrap();
    let digest = contract_digest(&spec, "probe").unwrap();
    let canonical: serde_json::Value =
        serde_json::from_slice(&canonical_contract_bytes(&spec, "probe").unwrap()).unwrap();
    assert!(
        canonical["function"]
            .get("library_type_contract_digest")
            .is_some()
    );
    let options = spec
        .types
        .iter_mut()
        .find(|d| d.id == tid("options"))
        .unwrap();
    let TypeDeclarationKind::Array { max_items, .. } = &mut options.body else {
        panic!()
    };
    *max_items = 5;
    assert_ne!(contract_digest(&spec, "probe").unwrap(), digest);
}
