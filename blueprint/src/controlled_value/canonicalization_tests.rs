use super::*;
use crate::*;
use blueprint_definition::function_library::{LibraryIdentity, LibraryTarget};
use cell_id::IdGeneratorExt;
fn source() -> Arc<LibraryTypeSource> {
    LibraryTypeSource::new(
        LibraryIdentity {
            id: "test.canonical".into(),
            namespace: cell_id::CellId::from_bytes([9; 16]).unwrap(),
            version: "1.0.0".into(),
        },
        "1".into(),
        format!("sha256:{}", "a".repeat(64)),
        LibraryTypePublication::Builtin {
            release: "canonical-1".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
        None,
    )
    .unwrap()
}
fn fixture() -> (TypeTable, TypeTable, TypeKey, TypeKey, FieldId, FieldId) {
    let a = source();
    let b = source();
    let record_id = cell_id::SystemIdGenerator.generate();
    let enum_id = cell_id::SystemIdGenerator.generate();
    let text = cell_id::SystemIdGenerator.generate();
    let status = cell_id::SystemIdGenerator.generate();
    let variant = cell_id::SystemIdGenerator.generate();
    let make = |source: Arc<LibraryTypeSource>| {
        let record = TypeKey {
            source: TypeSource::Library(source.clone()),
            id: record_id,
        };
        let state = TypeKey {
            source: TypeSource::Library(source),
            id: enum_id,
        };
        let table = TypeTable::from([
            (
                state.clone(),
                CompiledTypeDeclaration::Enum {
                    variants: BTreeMap::from([(variant, "ready".into())]),
                },
            ),
            (
                record.clone(),
                CompiledTypeDeclaration::Struct {
                    fields: BTreeMap::from([
                        (
                            text,
                            CompiledStructField {
                                numeric: None,
                                name: "text".into(),
                                data_type: ValueType::Str,
                            },
                        ),
                        (
                            status,
                            CompiledStructField {
                                numeric: None,
                                name: "status".into(),
                                data_type: ValueType::Typed(state),
                            },
                        ),
                    ]),
                },
            ),
        ]);
        (table, record)
    };
    let (a, ka) = make(a);
    let (b, kb) = make(b);
    (a, b, ka, kb, text, status)
}
fn value(table: &TypeTable, key: &TypeKey, text: FieldId, status: FieldId) -> Value {
    let state = table
        .iter()
        .find(|(_, d)| matches!(d, CompiledTypeDeclaration::Enum { .. }))
        .unwrap();
    let CompiledTypeDeclaration::Enum { variants } = state.1 else {
        unreachable!()
    };
    Value::Struct(
        TypedStructValue::new(
            table,
            key.clone(),
            BTreeMap::from([
                (text, Value::Str("payload".repeat(1024))),
                (
                    status,
                    Value::Enum(
                        TypedEnumValue::new(
                            table,
                            state.0.clone(),
                            *variants.keys().next().unwrap(),
                        )
                        .unwrap(),
                    ),
                ),
            ]),
        )
        .unwrap(),
    )
}
fn canonical(table: &TypeTable, value: &Value) {
    visit_value(value, Default::default(), |v| {
        let ty = match v {
            Value::Array(v) => Some(v.ty()),
            Value::Struct(v) => Some(v.ty()),
            Value::Enum(v) => Some(v.ty()),
            _ => None,
        };
        if let Some(ty) = ty {
            let expected = table.get_key_value(ty).unwrap().0;
            if let (TypeSource::Library(a), TypeSource::Library(b)) = (&ty.source, &expected.source)
            {
                assert!(Arc::ptr_eq(a, b));
            }
        }
        Ok(())
    })
    .unwrap();
}
macro_rules! webtest {($name:ident,$body:block)=>{#[cfg_attr(target_arch="wasm32",wasm_bindgen_test::wasm_bindgen_test)]#[cfg_attr(not(target_arch="wasm32"),test)]fn $name()$body};}
webtest!(
    m4b_independent_same_source_canonicalizes_to_each_receiver_table,
    {
        let (a, b, ka, kb, text, status) = fixture();
        let input = value(&b, &kb, text, status);
        let hold = input.clone();
        let expected = [ValueType::Typed(ka.clone())];
        reset_composite_copy_attempts();
        let cost = estimate_canonical_cost(
            &a,
            expected.iter().zip(std::iter::once(&input)),
            Default::default(),
            false,
        )
        .unwrap();
        assert!(cost.copy_bytes > 7000);
        assert_eq!(composite_copy_attempts(), 0);
        let plan = prepare_canonical_owned(&a, &expected, vec![input], Default::default()).unwrap();
        assert_eq!(composite_copy_attempts(), 0);
        let output = plan.materialize().unwrap().pop().unwrap();
        assert!(composite_copy_attempts() > 0);
        canonical(&a, &output);
        canonical(&b, &hold);
        assert_eq!(output, hold);
        let output_b = prepare_canonical_owned(
            &b,
            &[ValueType::Typed(kb)],
            vec![output],
            Default::default(),
        )
        .unwrap()
        .materialize()
        .unwrap()
        .pop()
        .unwrap();
        canonical(&b, &output_b);
    }
);
webtest!(
    m4b_already_canonical_reuses_whole_body_without_copy_or_scratch,
    {
        let (a, _, ka, _, text, status) = fixture();
        let input = value(&a, &ka, text, status);
        let hold = input.clone();
        reset_composite_copy_attempts();
        let cost = estimate_canonical_cost(
            &a,
            std::iter::once((&ValueType::Typed(ka.clone()), &input)),
            Default::default(),
            false,
        )
        .unwrap();
        assert_eq!(cost.copy_bytes, 0);
        assert_eq!(cost.temporary_bytes, 0);
        let output =
            prepare_canonical_owned(&a, &[ValueType::Typed(ka)], vec![input], Default::default())
                .unwrap()
                .materialize()
                .unwrap()
                .pop()
                .unwrap();
        assert_eq!(composite_copy_attempts(), 0);
        let (Value::Struct(a), Value::Struct(b)) = (output, hold) else {
            unreachable!()
        };
        assert!(Arc::ptr_eq(&a, &b));
    }
);
webtest!(
    m4b_owned_unique_record_moves_string_without_payload_clone,
    {
        let (a, b, ka, kb, text, status) = fixture();
        let input = value(&b, &kb, text, status);
        reset_composite_copy_attempts();
        let output =
            prepare_canonical_owned(&a, &[ValueType::Typed(ka)], vec![input], Default::default())
                .unwrap()
                .materialize()
                .unwrap()
                .pop()
                .unwrap();
        canonical(&a, &output);
        assert_eq!(composite_copy_attempts(), 0);
    }
);
webtest!(
    m4b_batch_last_bad_or_copy_budget_failure_does_not_clone_payload,
    {
        let (a, b, ka, kb, text, status) = fixture();
        let input = value(&b, &kb, text, status);
        let hold = input.clone();
        reset_composite_copy_attempts();
        let expected = [ValueType::Typed(ka.clone()), ValueType::Int];
        let error = prepare_canonical_owned(
            &a,
            &expected,
            vec![input, Value::Str("wrong".into())],
            Default::default(),
        )
        .err()
        .unwrap();
        assert_eq!(error.into_values().len(), 2);
        assert_eq!(composite_copy_attempts(), 0);
        let limits = CanonicalLimits {
            copy_bytes: 0,
            ..Default::default()
        };
        assert!(prepare_canonical_owned(&a, &[ValueType::Typed(ka)], vec![hold], limits).is_err());
        assert_eq!(composite_copy_attempts(), 0);
    }
);
webtest!(
    m4b_definition_wrapper_still_canonicalizes_library_children,
    {
        let (mut a, mut b, ka, kb, text, status) = fixture();
        let resource = FrozenResourceRef {
            project: cell_id::SystemIdGenerator.generate::<OwnerId>().into_raw(),
            resource: cell_id::SystemIdGenerator.generate::<OwnerId>().into_raw(),
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [1; 32],
            },
        };
        let wrapper = TypeKey {
            source: DefinitionSourceKey {
                resource,
                definition: cell_id::SystemIdGenerator.generate(),
            }
            .into(),
            id: cell_id::SystemIdGenerator.generate(),
        };
        a.insert(
            wrapper.clone(),
            CompiledTypeDeclaration::Array {
                element_numeric: None,
                element: ValueType::Typed(ka),
                max_items: 2,
            },
        );
        b.insert(
            wrapper.clone(),
            CompiledTypeDeclaration::Array {
                element_numeric: None,
                element: ValueType::Typed(kb.clone()),
                max_items: 2,
            },
        );
        let input = Value::Array(
            TypedArrayValue::new(&b, wrapper.clone(), vec![value(&b, &kb, text, status)]).unwrap(),
        );
        let output = prepare_canonical_owned(
            &a,
            &[ValueType::Typed(wrapper)],
            vec![input],
            Default::default(),
        )
        .unwrap()
        .materialize()
        .unwrap()
        .pop()
        .unwrap();
        canonical(&a, &output);
    }
);
webtest!(
    m4b_array_header_only_shares_items_and_weak_upgrade_does_not_underreserve,
    {
        let a = source();
        let b = source();
        let id = cell_id::SystemIdGenerator.generate();
        let ka = TypeKey {
            source: TypeSource::Library(a),
            id,
        };
        let kb = TypeKey {
            source: TypeSource::Library(b),
            id,
        };
        let ta = TypeTable::from([(
            ka.clone(),
            CompiledTypeDeclaration::Array {
                element_numeric: None,
                element: ValueType::Str,
                max_items: 1,
            },
        )]);
        let tb = TypeTable::from([(
            kb.clone(),
            CompiledTypeDeclaration::Array {
                element_numeric: None,
                element: ValueType::Str,
                max_items: 1,
            },
        )]);
        let body = TypedArrayValue::new(&tb, kb, vec![Value::Str("body".repeat(1024))]).unwrap();
        let original = body.clone();
        let weak = Arc::downgrade(&body);
        let input = Value::Array(body);
        reset_composite_copy_attempts();
        let plan = prepare_canonical_owned(
            &ta,
            &[ValueType::Typed(ka)],
            vec![input],
            Default::default(),
        )
        .unwrap();
        let upgraded = weak.upgrade().unwrap();
        let output = plan.materialize().unwrap().pop().unwrap();
        let Value::Array(output) = output else {
            unreachable!()
        };
        assert!(Arc::ptr_eq(&output.items, &original.items));
        assert_eq!(composite_copy_attempts(), 0);
        assert_eq!(upgraded.items[0], original.items[0]);
    }
);
webtest!(
    m4b_dryscan_counts_actual_iterator_roots_and_rejects_capacity_before_copy,
    {
        let expected = ValueType::Str;
        let mut text = String::with_capacity(2 * 1024 * 1024);
        text.push('x');
        let input = Value::Str(text);
        reset_composite_copy_attempts();
        assert!(
            estimate_canonical_cost(
                &TypeTable::new(),
                std::iter::once((&expected, &input)),
                Default::default(),
                false
            )
            .is_err()
        );
        assert_eq!(composite_copy_attempts(), 0);
        let value = Value::Int(1);
        let ty = ValueType::Int;
        assert!(
            estimate_canonical_cost(
                &TypeTable::new(),
                std::iter::repeat_n((&ty, &value), 257),
                Default::default(),
                false
            )
            .is_err()
        );
    }
);
webtest!(m4b_prepared_dry_cost_matches_actual_and_split_source_fee, {
    let (a, _, ka, _, text, status) = fixture();
    let owner = SourceOwner {
        project: cell_id::SystemIdGenerator.generate::<OwnerId>().into_raw(),
        resource: cell_id::SystemIdGenerator.generate::<OwnerId>().into_raw(),
        definition: cell_id::SystemIdGenerator.generate(),
    };
    let source = DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: owner.project,
            resource: owner.resource,
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [3; 32],
            },
        },
        definition: owner.definition,
    };
    let mut program = CompiledProgram::new_with_source(owner, source).unwrap();
    program.types = a;
    let mut graph = Graph::new();
    graph.add_node(Node::new(
        "value",
        NodeKind::Const {
            value: value(&program.types, &ka, text, status),
        },
    ));
    program
        .graphs
        .insert(cell_id::SystemIdGenerator.generate(), Arc::new(graph));
    let cost = PreparedProgram::preflight_cost(
        &program,
        MAX_PREPARED_INDEX_BYTES,
        MAX_PREPARED_SCRATCH_BYTES,
    )
    .unwrap();
    let prepared = PreparedProgram::prepare(Arc::new(program)).unwrap();
    assert_eq!(cost.index_bytes, prepared.index_bytes());
    assert_eq!(cost.source_backing_bytes, prepared.source_backing_bytes());
    assert_eq!(cost.scratch_bytes, prepared.scratch_bytes());
});
fn numeric_array_fixture() -> (TypeTable, TypeTable, TypeKey) {
    use blueprint_definition::{
        NumericContract,
        function_library::{ScalarConstraints, ScalarType},
    };
    let key = TypeKey {
        source: TypeSource::Library(source()),
        id: cell_id::SystemIdGenerator.generate(),
    };
    let unbounded = TypeTable::from([(
        key.clone(),
        CompiledTypeDeclaration::Array {
            element: ValueType::Float,
            max_items: 4,
            element_numeric: None,
        },
    )]);
    let bounded = TypeTable::from([(
        key.clone(),
        CompiledTypeDeclaration::Array {
            element: ValueType::Float,
            max_items: 4,
            element_numeric: Some(NumericContract {
                value_type: ScalarType::Number32,
                constraints: ScalarConstraints::Number {
                    min: Some(0.0),
                    max: Some(1.0),
                },
            }),
        },
    )]);
    (unbounded, bounded, key)
}
webtest!(
    m4c_numeric_array_constructor_and_update_normalize_before_exposing_value,
    {
        let (_, table, key) = numeric_array_fixture();
        let value = TypedArrayValue::new(
            &table,
            key.clone(),
            vec![Value::Float(0.1), Value::Float(-0.0)],
        )
        .unwrap();
        assert_eq!(value.items()[0], Value::Float(f64::from(0.1f32)));
        let Value::Float(zero) = value.items()[1] else {
            unreachable!()
        };
        assert_eq!(zero.to_bits(), 0.0f64.to_bits());
        let changed = value.with_item(&table, 0, Value::Float(0.2)).unwrap();
        assert_eq!(changed.items()[0], Value::Float(f64::from(0.2f32)));
        reset_composite_copy_attempts();
        assert!(value.with_item(&table, 0, Value::Float(f64::MAX)).is_err());
        assert_eq!(composite_copy_attempts(), 0);
        assert!(TypedArrayValue::new(&table, key, vec![Value::Float(-0.1)]).is_err());
    }
);
webtest!(
    m4c_numeric_dry_scan_reserves_array_rebuild_and_rejects_before_copy,
    {
        let (unbounded, table, key) = numeric_array_fixture();
        let raw = Value::Array(
            TypedArrayValue::new(
                &unbounded,
                key.clone(),
                vec![Value::Float(0.1), Value::Float(-0.0)],
            )
            .unwrap(),
        );
        let expected = ValueType::Typed(key);
        let refs = [&raw];
        let cost = estimate_canonical_cost(
            &table,
            std::iter::once((&expected, &raw)),
            Default::default(),
            true,
        )
        .unwrap();
        assert!(cost.rebuild_nodes >= 3);
        assert!(cost.copy_bytes >= 2 * std::mem::size_of::<Value>());
        assert!(cost.temporary_bytes > 0);
        reset_composite_copy_attempts();
        assert!(
            prepare_canonical_borrowed(
                &table,
                &[expected.clone()],
                &refs,
                CanonicalLimits {
                    copy_bytes: 0,
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert_eq!(composite_copy_attempts(), 0);
        let batch =
            prepare_canonical_borrowed(&table, &[expected], &refs, Default::default()).unwrap();
        assert_eq!(composite_copy_attempts(), 0);
        let output = batch.materialize().unwrap();
        let Value::Array(value) = &output[0] else {
            unreachable!()
        };
        assert_eq!(value.items()[0], Value::Float(f64::from(0.1f32)));
        let Value::Float(zero) = value.items()[1] else {
            unreachable!()
        };
        assert_eq!(zero.to_bits(), 0.0f64.to_bits());
    }
);
webtest!(
    m4c_numeric_record_narrow_integer_rejects_before_replacement_clone,
    {
        use blueprint_definition::{
            NumericContract,
            function_library::{ScalarConstraints, ScalarType},
        };
        let key = TypeKey {
            source: TypeSource::Library(source()),
            id: cell_id::SystemIdGenerator.generate(),
        };
        let field = cell_id::SystemIdGenerator.generate();
        let table = TypeTable::from([(
            key.clone(),
            CompiledTypeDeclaration::Struct {
                fields: BTreeMap::from([(
                    field,
                    CompiledStructField {
                        name: "byte".into(),
                        data_type: ValueType::Int,
                        numeric: Some(NumericContract {
                            value_type: ScalarType::Integer,
                            constraints: ScalarConstraints::Integer {
                                min: Some(0),
                                max: Some(255),
                            },
                        }),
                    },
                )]),
            },
        )]);
        let value = TypedStructValue::new(
            &table,
            key.clone(),
            BTreeMap::from([(field, Value::Int(255))]),
        )
        .unwrap();
        reset_composite_copy_attempts();
        assert!(value.with_field(&table, field, Value::Int(256)).is_err());
        assert_eq!(composite_copy_attempts(), 0);
        assert!(
            TypedStructValue::new(&table, key, BTreeMap::from([(field, Value::Int(-1))])).is_err()
        );
    }
);
