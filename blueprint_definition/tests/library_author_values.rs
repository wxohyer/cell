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

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn complete_library_defaults_and_parameters_use_the_actual_declaration_closure() {
    let lib = library();
    lib.validate(Default::default()).unwrap();
    let raw = serde_json::to_string(&lib).unwrap();
    assert_eq!(serde_json::from_str::<LibrarySpec>(&raw).unwrap(), lib);
    let mut value = rows();
    let cost = normalize(&lib, &mut value, "rows", Default::default()).unwrap();
    let AuthorValue::Array { items, .. } = &value else {
        panic!()
    };
    let AuthorValue::Struct { fields, .. } = &items[0] else {
        panic!()
    };
    let AuthorValue::Number(gain) = fields[&fid("gain")] else {
        panic!()
    };
    assert_eq!(gain.to_bits(), f64::from(0.1f32).to_bits());
    let AuthorValue::Color(color) = fields[&fid("color")] else {
        panic!()
    };
    assert_eq!(color[0].to_bits(), 0f32.to_bits());
    let AuthorValue::Vector(vector) = fields[&fid("vector")] else {
        panic!()
    };
    assert_eq!(vector[0].to_bits(), 0f64.to_bits());
    assert_eq!(fields[&fid("minimum")], AuthorValue::Integer(i64::MIN));
    assert_eq!(fields[&fid("maximum")], AuthorValue::Integer(i64::MAX));
    assert_eq!(fields[&fid("text")], AuthorValue::Text("汉字🦀\n".into()));
    assert_eq!(fields[&fid("name")], AuthorValue::Name("样本".into()));
    assert_eq!(
        fields[&fid("state")],
        AuthorValue::Enum {
            ty: PinType::NamedType(tid("state")),
            variant: variant("done")
        }
    );
    assert!(cost.nodes > 10);
    assert!(cost.bytes > cost.text_bytes);
    let mut only = lib.clone();
    only.functions[0].inputs = vec![port(
        "flag",
        ScalarType::Boolean,
        Some(AuthorValue::Boolean(true)),
    )];
    only.validate(Default::default()).unwrap();
    assert!(
        only.functions[0]
            .inputs
            .iter()
            .chain(&only.functions[0].outputs)
            .all(|f| !matches!(f.value_type, ScalarType::Named(_)))
    );
    assert_eq!(
        only.functions[0].parameters[0].value_type,
        ScalarType::Named(tid("options"))
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn invalid_whole_candidates_fail_without_normalizing_any_earlier_leaf() {
    let lib = library();
    let original = rows();
    let mut cases = vec![];
    let mut bad = original.clone();
    if let AuthorValue::Array { ty, .. } = &mut bad {
        *ty = PinType::NamedType(tid("foreign"));
    }
    cases.push(bad);
    for change in 0..8 {
        let mut bad = original.clone();
        let AuthorValue::Array { items, .. } = &mut bad else {
            panic!()
        };
        let AuthorValue::Struct { fields, .. } = &mut items[0] else {
            panic!()
        };
        match change {
            0 => {
                fields.remove(&fid("maximum"));
            }
            1 => {
                fields.insert(fid("unknown"), AuthorValue::Integer(1));
            }
            2 => {
                fields.insert(fid("gain"), AuthorValue::Number(3.));
            }
            3 => {
                fields.insert(
                    fid("state"),
                    AuthorValue::Enum {
                        ty: PinType::NamedType(tid("state")),
                        variant: variant("foreign"),
                    },
                );
            }
            4 => {
                fields.insert(fid("name"), AuthorValue::None);
            }
            5 => {
                fields.insert(
                    fid("name"),
                    AuthorValue::Binding(
                        "bpbinding:8e5b814c-0e90-47a2-ae2a-d0f4c40564c2"
                            .parse()
                            .unwrap(),
                    ),
                );
            }
            6 => {
                fields.insert(
                    fid("color"),
                    AuthorValue::Color([f32::INFINITY, 0., 0., 1.]),
                );
            }
            _ => {
                fields.insert(
                    fid("counts"),
                    AuthorValue::Array {
                        ty: PinType::NamedType(tid("integers")),
                        items: vec![AuthorValue::Integer(1); 5],
                    },
                );
            }
        }
        cases.push(bad);
    }
    for mut candidate in cases {
        let before = format!("{candidate:?}");
        assert!(normalize(&lib, &mut candidate, "rows", Default::default()).is_err());
        assert_eq!(
            format!("{candidate:?}"),
            before,
            "failure mutated whole candidate"
        );
    }
    for limits in [
        LibraryAuthorValueLimits {
            value_bytes: 1,
            ..Default::default()
        },
        LibraryAuthorValueLimits {
            nodes: 1,
            ..Default::default()
        },
        LibraryAuthorValueLimits {
            depth: 1,
            ..Default::default()
        },
        LibraryAuthorValueLimits {
            string_bytes: 1,
            ..Default::default()
        },
    ] {
        let mut value = original.clone();
        let before = serde_json::to_vec(&value).unwrap();
        assert_eq!(
            normalize(&lib, &mut value, "rows", limits)
                .unwrap_err()
                .code,
            LibraryErrorCode::BudgetExceeded
        );
        assert_eq!(serde_json::to_vec(&value).unwrap(), before);
    }
    let mut value = original.clone();
    assert!(
        normalize_library_author_field(
            &mut value,
            PinType::Bytes,
            ScalarType::Bytes,
            &ScalarConstraints::None,
            AuthorTypeContext::Library(&lib.types),
            Default::default()
        )
        .is_err()
    );
    assert_eq!(value, original);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn qualified_library_address_requires_the_actual_owning_import() {
    let lib = library();
    let id: LibraryImportId = "bplibraryimport:8e5b814c-0e90-47a2-ae2a-d0f4c40564c2"
        .parse()
        .unwrap();
    let mut definition = BlueprintDefinition::new(
        "bpdefinition:8e5b814c-0e90-47a2-ae2a-d0f4c40564c2"
            .parse()
            .unwrap(),
    );
    definition.library_imports.push(LibraryImport {
        id,
        reference_owner: None,
        library: lib,
        callables: vec![],
        package_source: None,
    });
    fn qualify(value: &mut AuthorValue, import: LibraryImportId) {
        match value {
            AuthorValue::Array { ty, items } => {
                if let PinType::NamedType(type_id) = *ty {
                    *ty = PinType::LibraryType { import, type_id };
                }
                for v in items {
                    qualify(v, import);
                }
            }
            AuthorValue::Struct { ty, fields } => {
                if let PinType::NamedType(type_id) = *ty {
                    *ty = PinType::LibraryType { import, type_id };
                }
                for v in fields.values_mut() {
                    qualify(v, import);
                }
            }
            AuthorValue::Enum { ty, .. } => {
                if let PinType::NamedType(type_id) = *ty {
                    *ty = PinType::LibraryType { import, type_id };
                }
            }
            _ => {}
        }
    }
    let mut candidate = rows();
    qualify(&mut candidate, id);
    let expected = PinType::LibraryType {
        import: id,
        type_id: tid("rows"),
    };
    validate_library_author_field(
        &candidate,
        expected,
        ScalarType::Named(tid("rows")),
        &ScalarConstraints::None,
        AuthorTypeContext::Definition(&definition),
        Default::default(),
    )
    .unwrap();
    let foreign: LibraryImportId = "bplibraryimport:00000000-0000-4000-8000-000000000001"
        .parse()
        .unwrap();
    let before = candidate.clone();
    assert!(
        normalize_library_author_field(
            &mut candidate,
            PinType::LibraryType {
                import: foreign,
                type_id: tid("rows")
            },
            ScalarType::Named(tid("rows")),
            &ScalarConstraints::None,
            AuthorTypeContext::Definition(&definition),
            Default::default()
        )
        .is_err()
    );
    assert_eq!(candidate, before);
    assert!(
        validate_library_author_field(
            &rows(),
            expected,
            ScalarType::Named(tid("rows")),
            &ScalarConstraints::None,
            AuthorTypeContext::Definition(&definition),
            Default::default()
        )
        .is_err()
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn library_rejects_bad_default_parameter_and_bytes_before_admission() {
    let original = library();
    original.validate(Default::default()).unwrap();
    for change in 0..5 {
        let mut bad = original.clone();
        match change {
            0 => bad.functions[0].parameters[0].default = Some(AuthorValue::None),
            1 => bad.functions[0].parameters[0].value_type = ScalarType::Bytes,
            2 => {
                bad.functions[0].inputs[0].default = Some(AuthorValue::Enum {
                    ty: PinType::NamedType(tid("state")),
                    variant: variant("done"),
                })
            }
            3 => {
                bad.functions[0].parameters[0].default = Some(AuthorValue::Array {
                    ty: PinType::NamedType(tid("options")),
                    items: vec![AuthorValue::Number(3.)],
                })
            }
            _ => {
                bad.functions[0].parameters[0].default = Some(AuthorValue::Array {
                    ty: PinType::NamedType(tid("options")),
                    items: vec![AuthorValue::Number(0.); 5],
                })
            }
        };
        let before = bad.clone();
        assert!(bad.validate(Default::default()).is_err());
        assert_eq!(bad, before);
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn copy_cost_counts_each_payload_and_ignores_unused_source_capacity() {
    let value = rows();
    let cost = library_author_value_copy_cost(&value, Default::default()).unwrap();
    let twice = AuthorValue::Array {
        ty: PinType::NamedType(tid("rows")),
        items: vec![record(), record()],
    };
    let double = library_author_value_copy_cost(&twice, Default::default()).unwrap();
    assert_eq!(double.nodes, 2 * cost.nodes - 1);
    assert_eq!(
        double.bytes,
        2 * cost.bytes - std::mem::size_of::<AuthorValue>()
    );
    let mut text = String::with_capacity(60000);
    text.push_str("abc");
    assert_eq!(
        library_author_value_copy_cost(&AuthorValue::Text(text), Default::default()).unwrap(),
        library_author_value_copy_cost(&AuthorValue::Text("abc".into()), Default::default())
            .unwrap()
    );
    let mut defaults = library();
    for index in 0..32 {
        defaults.functions[0].parameters.push(parameter(
            &format!("record_{index}"),
            ScalarType::Named(tid("record")),
            Some(record()),
        ));
    }
    assert!(defaults.validate(Default::default()).is_ok());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn individually_valid_defaults_still_share_the_aggregate_library_budget() {
    let value = AuthorValue::Array {
        ty: PinType::NamedType(tid("rows")),
        items: vec![record(); 4],
    };
    let cost = library_author_value_copy_cost(&value, Default::default()).unwrap();
    assert!(cost.bytes < 1024 * 1024);
    let mut legal = library();
    for index in 0..32 {
        legal.functions[0].parameters.push(parameter(
            &format!("rows_{index}"),
            ScalarType::Named(tid("rows")),
            Some(value.clone()),
        ));
    }
    legal.validate(Default::default()).unwrap();
    for index in 32..240 {
        legal.functions[0].parameters.push(parameter(
            &format!("rows_{index}"),
            ScalarType::Named(tid("rows")),
            Some(value.clone()),
        ));
    }
    assert!(240 * cost.bytes > 16 * 1024 * 1024);
    let before = legal.clone();
    let error = legal.validate(Default::default()).unwrap_err();
    assert_eq!(error.code, LibraryErrorCode::BudgetExceeded);
    assert!(error.message.contains("aggregate default byte budget"));
    assert_eq!(legal, before);
}
