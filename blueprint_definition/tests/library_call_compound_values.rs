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
fn owned_rows(import: LibraryImportId, gain: f64) -> AuthorValue {
    let mut value = rows();
    qualify(&mut value, import);
    let AuthorValue::Array { items, .. } = &mut value else {
        panic!()
    };
    let AuthorValue::Struct { fields, .. } = &mut items[0] else {
        panic!()
    };
    fields.insert(fid("gain"), AuthorValue::Number(gain));
    value
}
fn owned_options(import: LibraryImportId) -> AuthorValue {
    let mut value = options();
    qualify(&mut value, import);
    value
}

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
fn fixture(parameter_only: bool) -> (BlueprintDefinition, LibraryImportId, GraphId, NodeId) {
    let mut ids = SequenceIdGenerator::new(353_000_000);
    let mut lib = library();
    if parameter_only {
        lib.functions[0].inputs = vec![port(
            "flag",
            ScalarType::Boolean,
            Some(AuthorValue::Boolean(true)),
        )];
    }
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: lib.identity(),
            function_id: "probe".into(),
            contract_version: "1.0.0".into(),
            contract_digest: format!("sha256:{}", "a".repeat(64)),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "definition-shape-only".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
    };
    // Definition owns no hashing/catalog authority. This exact-ref spelling is a
    // pure static fixture; Editor companion tests calculate the actual digest.
    let import = ids.generate();
    let mut def = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    def.library_imports.push(LibraryImport {
        id: import,
        reference_owner: None,
        library: lib,
        callables: vec![reference],
        package_source: None,
    });
    def.graphs.push(GraphDefinition {
        id: graph,
        name: "Library".into(),
        locals: vec![],
        data: GraphData::default(),
    });
    let mut node = NodeData::new(ids.generate(), NodeTemplate::LibraryCall);
    node.property = NodeProperty::LibraryCall(LibraryCallProperty {
        import: Some(import),
        function_id: "probe".into(),
        ..Default::default()
    });
    node.dynamic_pins = node_signature(&def, graph, &node, &[]).unwrap();
    node.pins = (0..node.dynamic_pins.len())
        .map(|_| ids.generate())
        .collect();
    let id = node.id;
    def.graphs[0].data.nodes.push(node);
    def.validate(Default::default()).unwrap();
    (def, import, graph, id)
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn definition_call_helpers_share_complete_owner_normalization_and_local_projection() {
    let (def, import, _, _) = fixture(false);
    let mut value = owned_rows(import, 0.1);
    let snapshot = def.clone();
    def.normalize_library_call_value(
        import,
        ScalarType::Named(tid("rows")),
        &ScalarConstraints::None,
        &mut value,
    )
    .unwrap();
    assert_eq!(value, owned_rows(import, f64::from(0.1f32)));
    let AuthorValue::Array { items, .. } = &value else {
        panic!()
    };
    let AuthorValue::Struct { fields, .. } = &items[0] else {
        panic!()
    };
    let AuthorValue::Color(color) = fields[&fid("color")] else {
        panic!()
    };
    assert_eq!(color[0].to_bits(), 0f32.to_bits());
    let AuthorValue::Vector(vector) = fields[&fid("vector")] else {
        panic!()
    };
    assert_eq!(vector[0].to_bits(), 0f64.to_bits());
    let original = owned_rows(import, 0.1);
    let local = def
        .library_call_value_local(
            import,
            ScalarType::Named(tid("rows")),
            &ScalarConstraints::None,
            &original,
        )
        .unwrap();
    let mut expected = rows();
    normalize(
        &def.library_imports[0].library,
        &mut expected,
        "rows",
        Default::default(),
    )
    .unwrap();
    assert_eq!(format!("{local:?}"), format!("{expected:?}"));
    assert_eq!(original, owned_rows(import, 0.1));
    assert_eq!(def, snapshot);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn complete_definition_accepts_named_overrides_and_parameter_only_named_imports() {
    for only in [false, true] {
        let (mut def, import, _, _) = fixture(only);
        let mut option = owned_options(import);
        def.normalize_library_call_value(
            import,
            ScalarType::Named(tid("options")),
            &ScalarConstraints::None,
            &mut option,
        )
        .unwrap();
        let input = owned_rows(import, f64::from(0.1f32));
        let NodeProperty::LibraryCall(p) = &mut def.graphs[0].data.nodes[0].property else {
            panic!()
        };
        p.parameter_overrides.insert(
            derive_parameter_id(namespace(), "probe", "options").unwrap(),
            option,
        );
        if !only {
            p.input_overrides.insert(
                derive_port_id(namespace(), "probe", CallablePortRole::Input, "rows").unwrap(),
                input,
            );
        }
        def.validate(Default::default()).unwrap();
        let encoded = serde_json::to_vec(&def).unwrap();
        let reopened: BlueprintDefinition = serde_json::from_slice(&encoded).unwrap();
        reopened.validate(Default::default()).unwrap();
        assert_eq!(reopened, def);
        if !only {
            assert!(
                std::str::from_utf8(&encoded)
                    .unwrap()
                    .contains("9223372036854775807")
            );
        }
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn foreign_addresses_and_late_bad_members_fail_without_partial_normalization() {
    let (mut def, import, _, _) = fixture(false);
    let mut ids = SequenceIdGenerator::new(353_100_000);
    let foreign = ids.generate();
    // A real second import with the identical type/field IDs must remain foreign.
    // Absence from the table must not be the only reason the candidate rejects.
    let mut other = def.library_imports[0].clone();
    other.id = foreign;
    let ImplementationRef::Builtin {
        implementation_release,
        ..
    } = &mut other.callables[0].implementation
    else {
        panic!()
    };
    *implementation_release = "same-shape-foreign-publication".into();
    def.library_imports.push(other);
    def.validate(Default::default()).unwrap();
    for kind in 0..7 {
        let mut value = owned_rows(import, 0.1);
        match kind {
            0 => {
                let AuthorValue::Array { items, .. } = &mut value else {
                    panic!()
                };
                let AuthorValue::Struct { ty, .. } = &mut items[0] else {
                    panic!()
                };
                *ty = PinType::LibraryType {
                    import: foreign,
                    type_id: tid("record"),
                };
            }
            1 => {
                if let AuthorValue::Array { ty, .. } = &mut value {
                    *ty = PinType::LibraryType {
                        import: foreign,
                        type_id: tid("rows"),
                    };
                }
            }
            2 => {
                if let AuthorValue::Array { ty, .. } = &mut value {
                    *ty = PinType::ImportedLibraryType {
                        import: ids.generate(),
                        library: import,
                        type_id: tid("rows"),
                    };
                }
            }
            _ => {
                let AuthorValue::Array { items, .. } = &mut value else {
                    panic!()
                };
                let AuthorValue::Struct { fields, .. } = &mut items[0] else {
                    panic!()
                };
                match kind {
                    3 => {
                        fields.remove(&fid("maximum"));
                    }
                    4 => {
                        fields.insert(fid("foreign"), AuthorValue::Integer(0));
                    }
                    5 => {
                        fields.insert(
                            fid("state"),
                            AuthorValue::Enum {
                                ty: PinType::LibraryType {
                                    import,
                                    type_id: tid("state"),
                                },
                                variant: variant("foreign"),
                            },
                        );
                    }
                    _ => {
                        fields.insert(
                            fid("counts"),
                            AuthorValue::Array {
                                ty: PinType::LibraryType {
                                    import,
                                    type_id: tid("integers"),
                                },
                                items: vec![AuthorValue::Integer(1); 5],
                            },
                        );
                    }
                }
            }
        }
        let before = format!("{value:?}");
        assert!(
            def.normalize_library_call_value(
                import,
                ScalarType::Named(tid("rows")),
                &ScalarConstraints::None,
                &mut value
            )
            .is_err()
        );
        assert_eq!(format!("{value:?}"), before);
        assert!(
            def.library_call_value_local(
                import,
                ScalarType::Named(tid("rows")),
                &ScalarConstraints::None,
                &value
            )
            .is_err()
        );
    }
    let mut value = rows();
    assert!(
        def.normalize_library_call_value(
            import,
            ScalarType::Named(tid("rows")),
            &ScalarConstraints::None,
            &mut value
        )
        .is_err()
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn scalar_call_values_keep_integer_string_and_number32_semantics() {
    let (def, import, _, _) = fixture(false);
    for value in [
        AuthorValue::Integer(i64::MIN),
        AuthorValue::Integer(i64::MAX),
    ] {
        assert_eq!(
            def.library_call_value_local(
                import,
                ScalarType::Integer,
                &ScalarConstraints::None,
                &value
            )
            .unwrap(),
            value
        );
    }
    let mut zero = AuthorValue::Number(-0.);
    def.normalize_library_call_value(
        import,
        ScalarType::Number32,
        &ScalarConstraints::None,
        &mut zero,
    )
    .unwrap();
    let AuthorValue::Number(z) = zero else {
        panic!()
    };
    assert_eq!(z.to_bits(), 0f64.to_bits());
    let mut value = AuthorValue::Number(0.1);
    def.normalize_library_call_value(
        import,
        ScalarType::Number32,
        &ScalarConstraints::None,
        &mut value,
    )
    .unwrap();
    assert_eq!(value, AuthorValue::Number(f64::from(0.1f32)));
    assert!(
        def.validate_library_call_value(
            import,
            ScalarType::Integer,
            &ScalarConstraints::None,
            &AuthorValue::Number(1.)
        )
        .is_err()
    );
    assert_eq!(
        def.library_call_value_local(
            import,
            ScalarType::String,
            &ScalarConstraints::String { max_bytes: 8 },
            &AuthorValue::String("汉字".into())
        )
        .unwrap(),
        AuthorValue::String("汉字".into())
    );
}

fn separate_imports(library: LibrarySpec, count: usize) -> BlueprintDefinition {
    let mut ids = SequenceIdGenerator::new(353_300_000);
    let mut def = BlueprintDefinition::new(ids.generate());
    for index in 0..count {
        def.library_imports.push(LibraryImport {
            id: ids.generate(),
            reference_owner: None,
            library: library.clone(),
            callables: vec![ExactCallableRef {
                identity: CallableIdentity {
                    library: library.identity(),
                    function_id: "probe".into(),
                    contract_version: "1.0.0".into(),
                    contract_digest: format!("sha256:{}", "a".repeat(64)),
                },
                implementation: ImplementationRef::Builtin {
                    implementation_release: format!("independent-budget-publication-{index}"),
                    targets: vec![LibraryTarget::Native, LibraryTarget::Web],
                },
            }],
            package_source: None,
        });
    }
    def
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn complete_definition_sums_low_text_literal_structure_across_imports() {
    let mut lib = library();
    lib.functions[0].parameters.clear();
    let empty = tid("empty");
    let many = tid("many");
    lib.types = vec![
        TypeDeclaration {
            id: empty,
            name: "Empty".into(),
            body: TypeDeclarationKind::Array {
                element: PinType::Boolean,
                element_numeric: None,
                max_items: 1,
            },
        },
        TypeDeclaration {
            id: many,
            name: "Many".into(),
            body: TypeDeclarationKind::Array {
                element: PinType::NamedType(empty),
                element_numeric: None,
                max_items: 4096,
            },
        },
    ];
    let value = AuthorValue::Array {
        ty: PinType::NamedType(many),
        items: vec![
            AuthorValue::Array {
                ty: PinType::NamedType(empty),
                items: vec![]
            };
            4096
        ],
    };
    let cost = library_author_value_copy_cost(&value, Default::default()).unwrap();
    assert_eq!(cost.text_bytes, 0);
    assert_eq!(cost.nodes, 4097);
    lib.functions[0].inputs = vec![port("value", ScalarType::Named(many), Some(value))];
    lib.validate(Default::default()).unwrap();
    separate_imports(lib.clone(), 31)
        .validate(Default::default())
        .unwrap();
    assert!(32 * cost.nodes > 131072);
    assert_eq!(
        separate_imports(lib, 32)
            .validate(Default::default())
            .unwrap_err(),
        DefinitionError::Budget
    );
    // A separate low-node family isolates the byte gate: map row copies dominate,
    // while both the declaration field inventory and node count remain small.
    let mut lib = library();
    lib.functions[0].parameters.clear();
    let record = tid("packed");
    let packed = tid("packed_list");
    let fields: Vec<_> = (0..4)
        .map(|i| StructFieldDeclaration {
            id: derive_type_field_id(namespace(), "packed", &format!("field_{i}")).unwrap(),
            name: format!("field_{i}"),
            data_type: PinType::NamedType(empty),
            numeric: None,
        })
        .collect();
    let values = fields
        .iter()
        .map(|f| {
            (
                f.id,
                AuthorValue::Array {
                    ty: PinType::NamedType(empty),
                    items: vec![],
                },
            )
        })
        .collect();
    lib.types = vec![
        TypeDeclaration {
            id: empty,
            name: "Empty".into(),
            body: TypeDeclarationKind::Array {
                element: PinType::Boolean,
                element_numeric: None,
                max_items: 1,
            },
        },
        TypeDeclaration {
            id: record,
            name: "Packed".into(),
            body: TypeDeclarationKind::Struct { fields },
        },
        TypeDeclaration {
            id: packed,
            name: "Packed list".into(),
            body: TypeDeclarationKind::Array {
                element: PinType::NamedType(record),
                element_numeric: None,
                max_items: 100,
            },
        },
    ];
    let value = AuthorValue::Array {
        ty: PinType::NamedType(packed),
        items: vec![
            AuthorValue::Struct {
                ty: PinType::NamedType(record),
                fields: values
            };
            100
        ],
    };
    let cost = library_author_value_copy_cost(&value, Default::default()).unwrap();
    assert!(cost.bytes < 1024 * 1024);
    assert_eq!(cost.text_bytes, 0);
    lib.functions[0].inputs = vec![port("value", ScalarType::Named(packed), Some(value))];
    lib.validate(Default::default()).unwrap();
    separate_imports(lib.clone(), 2)
        .validate(Default::default())
        .unwrap();
    let count = 16 * 1024 * 1024 / cost.bytes + 1;
    assert!(count * cost.nodes < 131072);
    assert_eq!(
        separate_imports(lib.clone(), count)
            .validate(Default::default())
            .unwrap_err(),
        DefinitionError::Budget
    );
    // Defaults and authored overrides must consume one shared Definition pool.
    let mut combined = separate_imports(lib.clone(), count - 1);
    combined.validate(Default::default()).unwrap();
    let import = combined.library_imports[0].id;
    let mut value = lib.functions[0].inputs[0].default.clone().unwrap();
    qualify(&mut value, import);
    let mut ids = SequenceIdGenerator::new(353_320_000);
    let graph = ids.generate();
    combined.graphs.push(GraphDefinition {
        id: graph,
        name: "Combined budget".into(),
        locals: vec![],
        data: GraphData::default(),
    });
    let mut node = NodeData::new(ids.generate(), NodeTemplate::LibraryCall);
    node.property = NodeProperty::LibraryCall(LibraryCallProperty {
        import: Some(import),
        function_id: "probe".into(),
        input_overrides: BTreeMap::from([(
            derive_port_id(namespace(), "probe", CallablePortRole::Input, "value").unwrap(),
            value,
        )]),
        parameter_overrides: BTreeMap::new(),
        error_mode: LibraryErrorMode::Propagate,
        context_target: None,
    });
    node.dynamic_pins = node_signature(&combined, graph, &node, &[]).unwrap();
    node.pins = (0..node.dynamic_pins.len())
        .map(|_| ids.generate())
        .collect();
    combined.graphs[0].data.nodes.push(node);
    assert_eq!(
        combined.validate(Default::default()).unwrap_err(),
        DefinitionError::Budget
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn nested_library_default_text_is_counted_across_independently_valid_imports() {
    let mut lib = library();
    let Some(AuthorValue::Array { items, .. }) = &mut lib.functions[0].inputs[0].default else {
        panic!()
    };
    let AuthorValue::Struct { fields, .. } = &mut items[0] else {
        panic!()
    };
    fields.insert(fid("text"), AuthorValue::Text("x".repeat(20000)));
    let limits = DefinitionLimits {
        text_bytes: 30000,
        ..Default::default()
    };
    let single = separate_imports(lib.clone(), 1);
    single.library_imports[0].validate(limits).unwrap();
    single.validate(limits).unwrap();
    let twice = separate_imports(lib, 2);
    for import in &twice.library_imports {
        import.validate(limits).unwrap();
    }
    assert!(twice.total_text_bytes() > 40000);
    assert_eq!(twice.validate(limits).unwrap_err(), DefinitionError::Budget);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn identity_copy_remaps_call_literal_import_addresses_and_preserves_external_ids() {
    let (mut def, import, graph, node) = fixture(false);
    let mut input = owned_rows(import, 0.1);
    let mut parameter = owned_options(import);
    def.normalize_library_call_value(
        import,
        ScalarType::Named(tid("rows")),
        &ScalarConstraints::None,
        &mut input,
    )
    .unwrap();
    def.normalize_library_call_value(
        import,
        ScalarType::Named(tid("options")),
        &ScalarConstraints::None,
        &mut parameter,
    )
    .unwrap();
    let port = derive_port_id(namespace(), "probe", CallablePortRole::Input, "rows").unwrap();
    let field = derive_parameter_id(namespace(), "probe", "options").unwrap();
    let NodeProperty::LibraryCall(p) = &mut def.graphs[0].data.nodes[0].property else {
        panic!()
    };
    p.input_overrides.insert(port, input.clone());
    p.parameter_overrides.insert(field, parameter.clone());
    def.validate(Default::default()).unwrap();
    let copied_namespace = SequenceIdGenerator::new(353_400_000)
        .generate::<DefinitionId>()
        .into_raw();
    let map = BehaviorIdentityMap::for_namespace(copied_namespace, &def).unwrap();
    let source = EmbeddedBehavior {
        definition: def.clone(),
        slot: BehaviorSlot::<String, String>::default(),
    };
    let copied = map.apply(&source).unwrap();
    let next = map.library_imports[&import];
    assert_ne!(next, import);
    assert_eq!(
        copied.definition.library_imports[0].library,
        def.library_imports[0].library
    );
    assert_eq!(copied.definition.graphs[0].id, map.graphs[&graph]);
    assert_eq!(
        copied.definition.graphs[0].data.nodes[0].id,
        map.nodes[&node]
    );
    fn reown(v: &mut AuthorValue, new: LibraryImportId) {
        match v {
            AuthorValue::Array { ty, items } => {
                if let PinType::LibraryType { import, .. } = ty {
                    *import = new;
                }
                for v in items {
                    reown(v, new);
                }
            }
            AuthorValue::Struct { ty, fields } => {
                if let PinType::LibraryType { import, .. } = ty {
                    *import = new;
                }
                for v in fields.values_mut() {
                    reown(v, new);
                }
            }
            AuthorValue::Enum { ty, .. } => {
                if let PinType::LibraryType { import, .. } = ty {
                    *import = new;
                }
            }
            _ => {}
        }
    }
    reown(&mut input, next);
    reown(&mut parameter, next);
    let NodeProperty::LibraryCall(p) = &copied.definition.graphs[0].data.nodes[0].property else {
        panic!()
    };
    assert_eq!(p.import, Some(next));
    assert_eq!(p.input_overrides, BTreeMap::from([(port, input)]));
    assert_eq!(p.parameter_overrides, BTreeMap::from([(field, parameter)]));
    assert_eq!(source.definition, def);
    copied.validate(Default::default()).unwrap();
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn narrow_declaration_literal_copy_preserves_library_ids_and_rejects_unresolved_imports() {
    let (def, import, _, _) = fixture(false);
    let ns = SequenceIdGenerator::new(353_500_000)
        .generate::<DefinitionId>()
        .into_raw();
    let map = BehaviorIdentityMap::for_namespace(ns, &def).unwrap();
    let next = map.library_imports[&import];
    fn rewrite(v: &mut AuthorValue, import: LibraryImportId) {
        match v {
            AuthorValue::Array { ty, items } => {
                if let PinType::LibraryType { import: owner, .. } = ty {
                    *owner = import;
                }
                for v in items {
                    rewrite(v, import);
                }
            }
            AuthorValue::Struct { ty, fields } => {
                if let PinType::LibraryType { import: owner, .. } = ty {
                    *owner = import;
                }
                for v in fields.values_mut() {
                    rewrite(v, import);
                }
            }
            AuthorValue::Enum { ty, .. } => {
                if let PinType::LibraryType { import: owner, .. } = ty {
                    *owner = import;
                }
            }
            _ => {}
        }
    }
    let mut value = owned_rows(import, 0.1);
    let mut expected = value.clone();
    rewrite(&mut expected, next);
    remap_declaration_literal(&mut value, ns).unwrap();
    assert_eq!(format!("{value:?}"), format!("{expected:?}"));
    let mut ids = SequenceIdGenerator::new(353_510_000);
    for ty in [
        PinType::ImportedType {
            import: ids.generate(),
            type_id: tid("state"),
        },
        PinType::ImportedLibraryType {
            import: ids.generate(),
            library: import,
            type_id: tid("state"),
        },
    ] {
        let mut value = AuthorValue::Enum {
            ty,
            variant: variant("done"),
        };
        let before = value.clone();
        assert!(remap_declaration_literal(&mut value, ns).is_err());
        assert_eq!(value, before);
    }
    let mut local = AuthorValue::Enum {
        ty: PinType::NamedType(tid("state")),
        variant: variant("done"),
    };
    remap_declaration_literal(&mut local, ns).unwrap();
    let AuthorValue::Enum {
        ty,
        variant: changed,
    } = local
    else {
        panic!()
    };
    assert_ne!(ty, PinType::NamedType(tid("state")));
    assert_ne!(changed, variant("done"));
}
