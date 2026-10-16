//! Core's actual-library/table boundary. Verified digests are supplied by the
//! caller, as in library_projection_tests; these tests do not grant Runtime trust.
use crate::*;
use blueprint_definition::{
    AuthorValue, EnumVariantDeclaration, FieldId, NumericContract, PinType, PortId,
    StructFieldDeclaration, TypeDeclaration, TypeDeclarationKind, TypeId, VariantId,
    function_library::*,
};
use std::{collections::BTreeMap, sync::Arc};

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

struct Fixture {
    library: LibrarySpec,
    reference: ExactCallableRef,
    source: Arc<LibraryTypeSource>,
    table: TypeTable,
    record: TypeId,
    list: TypeId,
    tag: TypeId,
    fields: [FieldId; 7],
    variant: VariantId,
}
fn namespace() -> cell_id::CellId {
    "4626c518-1e8f-46a7-934e-73182e5d925a".parse().unwrap()
}
fn fixture(with_input: bool) -> Fixture {
    let record = derive_type_id(namespace(), "record").unwrap();
    let list = derive_type_id(namespace(), "records").unwrap();
    let tag = derive_type_id(namespace(), "state").unwrap();
    let fields = [
        "count",
        "gain",
        "text",
        "color",
        "vector",
        "state",
        "full_integer",
    ]
    .map(|k| derive_type_field_id(namespace(), "record", k).unwrap());
    let variant = derive_type_variant_id(namespace(), "state", "ready").unwrap();
    let types = vec![
        TypeDeclaration {
            id: tag,
            name: "State".into(),
            body: TypeDeclarationKind::Enum {
                variants: vec![EnumVariantDeclaration {
                    id: variant,
                    name: "Ready".into(),
                }],
            },
        },
        TypeDeclaration {
            id: record,
            name: "Record".into(),
            body: TypeDeclarationKind::Struct {
                fields: fields
                    .iter()
                    .enumerate()
                    .map(|(i, id)| StructFieldDeclaration {
                        id: *id,
                        name: format!("Field {i}"),
                        data_type: match i {
                            0 | 6 => PinType::Integer,
                            1 => PinType::Number,
                            2 => PinType::String,
                            3 => PinType::Color,
                            4 => PinType::Vector,
                            _ => PinType::NamedType(tag),
                        },
                        numeric: match i {
                            0 => Some(NumericContract {
                                value_type: ScalarType::Integer,
                                constraints: ScalarConstraints::Integer {
                                    min: Some(0),
                                    max: Some(255),
                                },
                            }),
                            1 => Some(NumericContract {
                                value_type: ScalarType::Number32,
                                constraints: ScalarConstraints::Number {
                                    min: Some(0.0),
                                    max: Some(2.0),
                                },
                            }),
                            _ => None,
                        },
                    })
                    .collect(),
            },
        },
        TypeDeclaration {
            id: list,
            name: "Records".into(),
            body: TypeDeclarationKind::Array {
                element: PinType::NamedType(record),
                max_items: 4,
                element_numeric: None,
            },
        },
    ];
    let library = LibrarySpec {
        schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
        schema_version: 1,
        id: "test.compound_core".into(),
        namespace: namespace(),
        version: "1.0.0".into(),
        name: "Compound Core".into(),
        description: String::new(),
        types,
        functions: vec![],
    };
    let source = source_for(&library, "compound-1");
    let table = compile_library_type_table(&source, &library.types).unwrap();
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: library.identity(),
            function_id: "project".into(),
            contract_version: "1.0.0".into(),
            contract_digest: format!("sha256:{}", "c".repeat(64)),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "compound-1".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
    };
    let mut f = Fixture {
        library,
        reference,
        source,
        table,
        record,
        list,
        tag,
        fields,
        variant,
    };
    let row = record_literal(&f, 255, 0.1);
    let rows = AuthorValue::Array {
        ty: PinType::NamedType(list),
        items: vec![row.clone()],
    };
    f.library.functions.push(CallableSpec {
        id: "project".into(),
        version: "1.0.0".into(),
        name: "Project".into(),
        category: "Test".into(),
        description: String::new(),
        effect: CallableEffect::Compute,
        call_kind: CallableKind::Task,
        determinism: CallableDeterminism::InputDeterministic,
        query_epoch: QueryEpoch::None,
        state_model: CallableStateModel::Invocation,
        host_context: None,
        inputs: if with_input {
            vec![CallablePortSpec {
                key: "input".into(),
                name: "Input".into(),
                value_type: ScalarType::Named(list),
                default: Some(rows),
                constraints: ScalarConstraints::None,
            }]
        } else {
            vec![]
        },
        parameters: vec![
            CallableParameterSpec {
                key: "settings".into(),
                name: "Settings".into(),
                value_type: ScalarType::Named(record),
                default: Some(row),
                constraints: ScalarConstraints::None,
            },
            CallableParameterSpec {
                key: "scale".into(),
                name: "Scale".into(),
                value_type: ScalarType::Number32,
                default: Some(AuthorValue::Number(0.1)),
                constraints: ScalarConstraints::None,
            },
        ],
        outputs: vec![],
        capabilities: vec![],
        errors: vec![],
    });
    f.library.validate(Default::default()).unwrap();
    f
}
fn source_for(library: &LibrarySpec, release: &str) -> Arc<LibraryTypeSource> {
    LibraryTypeSource::new(
        library.identity(),
        "1".into(),
        format!("sha256:{}", "a".repeat(64)),
        LibraryTypePublication::Builtin {
            release: release.into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
        None,
    )
    .unwrap()
}
fn record_literal(f: &Fixture, count: i64, gain: f64) -> AuthorValue {
    AuthorValue::Struct {
        ty: PinType::NamedType(f.record),
        fields: BTreeMap::from([
            (f.fields[0], AuthorValue::Integer(count)),
            (f.fields[1], AuthorValue::Number(gain)),
            (f.fields[2], AuthorValue::String("compound text".into())),
            (f.fields[3], AuthorValue::Color([-0.0, 0.25, 1.5, 1.0])),
            (f.fields[4], AuthorValue::Vector([-0.0, 2.0, -3.0])),
            (
                f.fields[5],
                AuthorValue::Enum {
                    ty: PinType::NamedType(f.tag),
                    variant: f.variant,
                },
            ),
            (f.fields[6], AuthorValue::Integer(i64::MAX)),
        ]),
    }
}
fn call(
    f: &Fixture,
    overrides: BTreeMap<String, AuthorValue>,
) -> Result<CompiledLibraryCall, LibraryCallError> {
    CompiledLibraryCall::new_typed(
        f.reference.clone(),
        &f.library,
        &f.reference.identity.contract_digest,
        overrides,
        f.source.clone(),
    )
}
fn parameter(_f: &Fixture, key: &str) -> FieldId {
    derive_parameter_id(namespace(), "project", key).unwrap()
}
fn input_id() -> PortId {
    derive_port_id(namespace(), "project", CallablePortRole::Input, "input").unwrap()
}
fn inputs(f: &Fixture, call: &CompiledLibraryCall) -> NamedValues {
    let id = input_id();
    let value = call
        .project_input_default(
            &f.table,
            &id,
            f.library.functions[0].inputs[0].default.as_ref().unwrap(),
            Default::default(),
        )
        .unwrap();
    BTreeMap::from([(id, value)])
}
fn assert_no_task_projection(
    call: &CompiledLibraryCall,
    table: &TypeTable,
    values: &NamedValues,
    limits: LibraryProjectionLimits,
    kind: LibraryCallErrorKind,
) {
    crate::library_projection::reset_materializations();
    assert_eq!(
        call.preflight_task_projection(table, values, limits)
            .unwrap_err()
            .kind,
        kind
    );
    assert_eq!(
        call.project_task_arguments(table, values, limits)
            .unwrap_err()
            .kind,
        kind
    );
    assert_eq!(
        crate::library_projection::materializations(),
        0,
        "the entire task tuple must fail before any materializer"
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn compound_parameter_only_requires_actual_source_and_resolves_real_parameter_types() {
    let f = fixture(false);
    assert!(
        CompiledLibraryCall::new(
            f.reference.clone(),
            &f.library,
            &f.reference.identity.contract_digest,
            BTreeMap::new()
        )
        .is_err()
    );
    let wrong = source_for(&f.library, "foreign-release");
    assert!(
        CompiledLibraryCall::new_typed(
            f.reference.clone(),
            &f.library,
            &f.reference.identity.contract_digest,
            BTreeMap::new(),
            wrong
        )
        .is_err()
    );
    let call = call(&f, BTreeMap::new()).unwrap();
    let ValueType::Typed(key) = call
        .parameter_value_type(&parameter(&f, "settings"))
        .unwrap()
    else {
        panic!("parameter-only Named lost its resolved type")
    };
    assert_eq!(key.id, f.record);
    assert_eq!(key.source, TypeSource::Library(f.source.clone()));
    let (input, params) = call
        .project_task_arguments(&f.table, &NamedValues::new(), Default::default())
        .unwrap();
    assert!(input.is_empty());
    assert_eq!(params.len(), 2);
    assert!(matches!(params["settings"], AuthorValue::Struct { .. }));
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn compound_input_default_and_parameters_project_as_one_normalized_complete_tuple() {
    let f = fixture(true);
    let call = call(&f, BTreeMap::new()).unwrap();
    let input = inputs(&f, &call);
    crate::library_projection::reset_materializations();
    let cost = call
        .preflight_task_projection(&f.table, &input, Default::default())
        .unwrap();
    assert!(
        cost.bytes
            > call
                .preflight_input_projection(&f.table, &input, Default::default())
                .unwrap()
                .bytes
    );
    assert_eq!(crate::library_projection::materializations(), 0);
    let (values, params) = call
        .project_task_arguments(&f.table, &input, Default::default())
        .unwrap();
    assert_eq!(values.len(), 1);
    assert_eq!(params.len(), 2);
    assert!(crate::library_projection::materializations() > 0);
    let AuthorValue::Number(scale) = params["scale"] else {
        panic!()
    };
    assert_eq!(scale, 0.1f32 as f64);
    let AuthorValue::Struct { fields, .. } = &params["settings"] else {
        panic!()
    };
    assert_eq!(fields[&f.fields[0]], AuthorValue::Integer(255));
    assert_eq!(fields[&f.fields[1]], AuthorValue::Number(0.1f32 as f64));
    assert_eq!(fields[&f.fields[6]], AuthorValue::Integer(i64::MAX));
    let AuthorValue::Color(color) = fields[&f.fields[3]] else {
        panic!()
    };
    assert_eq!(color[0].to_bits(), 0.0f32.to_bits());
    assert_eq!(color[2], 1.5);
    let AuthorValue::Vector(vector) = fields[&f.fields[4]] else {
        panic!()
    };
    assert_eq!(vector[0].to_bits(), 0.0f64.to_bits());
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn aggregate_task_budget_includes_parameters_before_the_first_input_projection() {
    let f = fixture(true);
    let call = call(&f, BTreeMap::new()).unwrap();
    let input = inputs(&f, &call);
    let input_cost = call
        .preflight_input_projection(&f.table, &input, Default::default())
        .unwrap();
    assert_no_task_projection(
        &call,
        &f.table,
        &input,
        LibraryProjectionLimits {
            bytes: input_cost.bytes,
            ..Default::default()
        },
        LibraryCallErrorKind::Budget,
    );
    for limits in [
        LibraryProjectionLimits {
            bytes: 0,
            ..Default::default()
        },
        LibraryProjectionLimits {
            nodes: 1,
            ..Default::default()
        },
        LibraryProjectionLimits {
            depth: 0,
            ..Default::default()
        },
        LibraryProjectionLimits {
            string_bytes: 2,
            ..Default::default()
        },
    ] {
        assert_no_task_projection(
            &call,
            &f.table,
            &input,
            limits,
            LibraryCallErrorKind::Budget,
        );
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn parameter_only_projection_cannot_skip_missing_foreign_or_wrong_layout_tables() {
    let f = fixture(false);
    let call = call(&f, BTreeMap::new()).unwrap();
    assert_no_task_projection(
        &call,
        &TypeTable::new(),
        &NamedValues::new(),
        Default::default(),
        LibraryCallErrorKind::Input,
    );
    let foreign = source_for(&f.library, "other-release");
    let table = compile_library_type_table(&foreign, &f.library.types).unwrap();
    assert_no_task_projection(
        &call,
        &table,
        &NamedValues::new(),
        Default::default(),
        LibraryCallErrorKind::Input,
    );
    let mut wrong = f.table.clone();
    let key = TypeKey {
        source: TypeSource::Library(f.source.clone()),
        id: f.record,
    };
    let CompiledTypeDeclaration::Enum { variants } = f.table[&TypeKey {
        source: TypeSource::Library(f.source.clone()),
        id: f.tag,
    }]
        .clone()
    else {
        panic!()
    };
    wrong.insert(key, CompiledTypeDeclaration::Enum { variants });
    assert_no_task_projection(
        &call,
        &wrong,
        &NamedValues::new(),
        Default::default(),
        LibraryCallErrorKind::Input,
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn missing_runtime_input_does_not_fall_back_to_a_descriptor_default() {
    let f = fixture(true);
    let call = call(&f, BTreeMap::new()).unwrap();
    assert_no_task_projection(
        &call,
        &f.table,
        &NamedValues::new(),
        Default::default(),
        LibraryCallErrorKind::Input,
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn input_default_failure_is_atomic_for_late_invalid_members_and_budget() {
    let f = fixture(true);
    let call = call(&f, BTreeMap::new()).unwrap();
    let id = input_id();
    let good = f.library.functions[0].inputs[0].default.as_ref().unwrap();
    for change in 0..5 {
        let mut value = good.clone();
        let AuthorValue::Array { ty, items } = &mut value else {
            panic!()
        };
        match change {
            0 => {
                let AuthorValue::Struct { fields, .. } = &mut items[0] else {
                    panic!()
                };
                fields.insert(f.fields[0], AuthorValue::Integer(256));
            }
            1 => {
                let AuthorValue::Struct { fields, .. } = &mut items[0] else {
                    panic!()
                };
                fields.insert(f.fields[1], AuthorValue::Number(f64::MAX));
            }
            2 => {
                let AuthorValue::Struct { fields, .. } = &mut items[0] else {
                    panic!()
                };
                fields.remove(&f.fields[6]);
            }
            3 => *ty = PinType::NamedType(f.record),
            _ => items.push(AuthorValue::None),
        }
        crate::library_projection::reset_materializations();
        assert!(
            call.project_input_default(&f.table, &id, &value, Default::default())
                .is_err()
        );
        assert_eq!(crate::library_projection::materializations(), 0);
    }
    crate::library_projection::reset_materializations();
    let e = call
        .project_input_default(
            &f.table,
            &id,
            good,
            LibraryProjectionLimits {
                bytes: 1,
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(e.kind, LibraryCallErrorKind::Budget);
    assert_eq!(crate::library_projection::materializations(), 0);
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn same_content_separate_program_tables_receive_their_own_canonical_source_arc() {
    let f = fixture(true);
    let call = call(&f, BTreeMap::new()).unwrap();
    let other_source = source_for(&f.library, "compound-1");
    assert_eq!(other_source, f.source);
    assert!(!Arc::ptr_eq(&other_source, &f.source));
    let table = compile_library_type_table(&other_source, &f.library.types).unwrap();
    let value = call
        .project_input_default(
            &table,
            &input_id(),
            f.library.functions[0].inputs[0].default.as_ref().unwrap(),
            Default::default(),
        )
        .unwrap();
    visit_value(&value, Default::default(), |v| {
        let key = match v {
            Value::Array(v) => Some(v.ty()),
            Value::Struct(v) => Some(v.ty()),
            Value::Enum(v) => Some(v.ty()),
            _ => None,
        };
        if let Some(key) = key {
            let TypeSource::Library(source) = &key.source else {
                panic!()
            };
            assert!(Arc::ptr_eq(source, &other_source));
        }
        Ok(())
    })
    .unwrap();
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn author_parameter_overrides_are_validated_not_silently_replaced_with_defaults() {
    let f = fixture(false);
    for value in [
        record_literal(&f, 256, 0.1),
        record_literal(&f, 1, f64::MAX),
        AuthorValue::None,
        AuthorValue::Boolean(true),
    ] {
        assert!(call(&f, BTreeMap::from([("settings".into(), value)])).is_err());
    }
    assert!(
        call(
            &f,
            BTreeMap::from([("unknown".into(), AuthorValue::Boolean(true))])
        )
        .is_err()
    );
    let override_value = record_literal(&f, 7, 0.25);
    let call = call(
        &f,
        BTreeMap::from([("settings".into(), override_value.clone())]),
    )
    .unwrap();
    assert_eq!(
        call.parameters()[&parameter(&f, "settings")],
        override_value
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn scalar_parameter_adapter_is_explicit_and_rejects_compound_color_and_vector() {
    let mut f = fixture(false);
    f.library.functions[0].parameters.extend([
        CallableParameterSpec {
            key: "color".into(),
            name: "Color".into(),
            value_type: ScalarType::Color,
            default: Some(AuthorValue::Color([0.0, 0.1, 1.5, 1.0])),
            constraints: ScalarConstraints::None,
        },
        CallableParameterSpec {
            key: "vector".into(),
            name: "Vector".into(),
            value_type: ScalarType::Vector,
            default: Some(AuthorValue::Vector([0.0, 1.0, 2.0])),
            constraints: ScalarConstraints::None,
        },
        CallableParameterSpec {
            key: "maximum".into(),
            name: "Maximum".into(),
            value_type: ScalarType::Integer,
            default: Some(AuthorValue::Integer(i64::MAX)),
            constraints: ScalarConstraints::None,
        },
    ]);
    let call = call(&f, BTreeMap::new()).unwrap();
    assert_eq!(
        call.scalar_parameter(&parameter(&f, "scale")).unwrap(),
        ScalarValue::Number(0.1f32 as f64)
    );
    assert_eq!(
        call.scalar_parameter(&parameter(&f, "maximum")).unwrap(),
        ScalarValue::Integer(i64::MAX)
    );
    for name in ["settings", "color", "vector", "unknown"] {
        assert!(call.scalar_parameter(&parameter(&f, name)).is_err());
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn compiled_binding_budget_counts_structure_even_when_default_text_is_small() {
    let mut f = fixture(false);
    let default = f.library.functions[0].parameters[0]
        .default
        .clone()
        .unwrap();
    f.library.functions[0].parameters = (0..40)
        .map(|i| CallableParameterSpec {
            key: format!("settings{i}"),
            name: "Settings".into(),
            value_type: ScalarType::Named(f.record),
            default: Some(default.clone()),
            constraints: ScalarConstraints::None,
        })
        .collect();
    f.library.validate(Default::default()).unwrap();
    crate::library_projection::reset_materializations();
    let e = call(&f, BTreeMap::new()).unwrap_err();
    assert_eq!(e.kind, LibraryCallErrorKind::Budget);
    assert_eq!(crate::library_projection::materializations(), 0);
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn shared_deep_singleton_lists_pay_for_each_owned_candidate_and_fail_atomically() {
    const DEPTH: usize = 16;
    const FANOUT: usize = 128;
    let mut f = fixture(false);
    let chain: Vec<TypeId> = (0..DEPTH)
        .map(|i| derive_type_id(namespace(), &format!("chain{i}")).unwrap())
        .collect();
    let root = derive_type_id(namespace(), "root").unwrap();
    let mut declarations: Vec<TypeDeclaration> = chain
        .iter()
        .enumerate()
        .map(|(i, id)| TypeDeclaration {
            id: *id,
            name: format!("Chain {i}"),
            body: TypeDeclarationKind::Array {
                element: if i == 0 {
                    PinType::String
                } else {
                    PinType::NamedType(chain[i - 1])
                },
                max_items: 1,
                element_numeric: None,
            },
        })
        .collect();
    declarations.push(TypeDeclaration {
        id: root,
        name: "Root".into(),
        body: TypeDeclarationKind::Array {
            element: PinType::NamedType(chain[DEPTH - 1]),
            max_items: FANOUT as u32,
            element_numeric: None,
        },
    });
    f.library.types = declarations;
    f.library.functions[0].parameters.clear();
    f.library.functions[0].inputs = vec![CallablePortSpec {
        key: "input".into(),
        name: "Input".into(),
        value_type: ScalarType::Named(root),
        default: None,
        constraints: ScalarConstraints::None,
    }];
    f.table = compile_library_type_table(&f.source, &f.library.types).unwrap();
    let key = |id| TypeKey {
        source: TypeSource::Library(f.source.clone()),
        id,
    };
    let payload = "共享输入必须按实际交付复制🦀";
    let mut value = Value::Str(payload.into());
    for id in &chain {
        value = Value::Array(TypedArrayValue::new(&f.table, key(*id), vec![value]).unwrap());
    }
    let root_value =
        Value::Array(TypedArrayValue::new(&f.table, key(root), vec![value; FANOUT]).unwrap());
    let Value::Array(runtime_root) = &root_value else {
        panic!()
    };
    let (Value::Array(first), Value::Array(last)) =
        (&runtime_root.items()[0], &runtime_root.items()[FANOUT - 1])
    else {
        panic!()
    };
    assert!(
        Arc::ptr_eq(first, last),
        "the Runtime input really shares its deep immutable payload"
    );
    let input = BTreeMap::from([(input_id(), root_value)]);
    let call = call(&f, BTreeMap::new()).unwrap();
    crate::library_projection::reset_materializations();
    let plan = call
        .preflight_task_projection(&f.table, &input, Default::default())
        .unwrap();
    assert_eq!(crate::library_projection::materializations(), 0);
    let (candidates, parameters) = call
        .project_task_arguments(&f.table, &input, Default::default())
        .unwrap();
    assert!(parameters.is_empty());
    // Count actual owned Vec/String capacities, not the estimator's formulas.
    // A shared Runtime Arc must become FANOUT independently owned DTO leaves.
    fn owned_payload(value: &AuthorValue, leaves: &mut usize, payload: &str) -> usize {
        match value {
            AuthorValue::Array { items, .. } => {
                items.capacity() * std::mem::size_of::<AuthorValue>()
                    + items
                        .iter()
                        .map(|v| owned_payload(v, leaves, payload))
                        .sum::<usize>()
            }
            AuthorValue::String(text) => {
                assert_eq!(text, payload);
                *leaves += 1;
                text.capacity()
            }
            _ => panic!("unexpected leaf in deep list candidate"),
        }
    }
    let mut leaves = 0;
    let actual_owned = std::mem::size_of::<AuthorValue>()
        + owned_payload(&candidates["input"], &mut leaves, payload);
    assert_eq!(leaves, FANOUT);
    assert_eq!(plan.nodes, 1 + FANOUT * (DEPTH + 1));
    assert!(
        plan.bytes >= actual_owned,
        "reserved {} but materialized at least {actual_owned} bytes",
        plan.bytes
    );
    assert_no_task_projection(
        &call,
        &f.table,
        &input,
        LibraryProjectionLimits {
            bytes: actual_owned - 1,
            ..Default::default()
        },
        LibraryCallErrorKind::Budget,
    );
    assert_no_task_projection(
        &call,
        &f.table,
        &input,
        LibraryProjectionLimits {
            nodes: plan.nodes - 1,
            ..Default::default()
        },
        LibraryCallErrorKind::Budget,
    );
}
