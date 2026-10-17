use super::*;
use crate::*;
use cell_id::IdGeneratorExt;
fn source() -> DefinitionSourceKey {
    let mut ids = cell_id::SystemIdGenerator;
    DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: ids.generate::<OwnerId>().into_raw(),
            resource: ids.generate::<OwnerId>().into_raw(),
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [1; 32],
            },
        },
        definition: ids.generate(),
    }
}
fn key(source: DefinitionSourceKey) -> TypeKey {
    TypeKey {
        source: source.into(),
        id: cell_id::SystemIdGenerator.generate(),
    }
}
#[test]
fn exact_source_types_cannot_escape_through_any_object_string_or_null() {
    let ty = key(source());
    let table = BTreeMap::from([(
        ty.clone(),
        CompiledTypeDeclaration::Array {
            element_numeric: None,
            element: ValueType::Int,
            max_items: 8,
        },
    )]);
    let value =
        Value::Array(TypedArrayValue::new(&table, ty.clone(), vec![Value::Int(1)]).unwrap());
    for target in [
        ValueType::Any,
        ValueType::Object,
        ValueType::Str,
        ValueType::Text,
        ValueType::None,
    ] {
        assert!(!target.can_cast_from(&value.value_type()));
        assert!(value.cast_to(&target).is_none());
    }
    assert!(Value::None.cast_to(&ValueType::Typed(ty.clone())).is_none());
    let mut other = ty.clone();
    let TypeSource::Definition(ref mut definition) = other.source else {
        panic!("definition source")
    };
    definition.resource.version = ResourceVersion::Author {
        project_revision: 1,
        document_revision: 1,
        fingerprint: [2; 32],
    };
    assert!(!ValueType::Typed(other.clone()).can_cast_from(&value.value_type()));
    assert!(value.cast_to(&ValueType::Typed(other)).is_none());
    assert_eq!(value.cast_to(&ValueType::Typed(ty)), Some(value));
}
#[test]
fn checked_struct_enum_shapes_and_immutable_array_updates() {
    let source = source();
    let array = key(source);
    let structure = key(source);
    let enumeration = key(source);
    let field = cell_id::SystemIdGenerator.generate();
    let variant = cell_id::SystemIdGenerator.generate();
    let table = BTreeMap::from([
        (
            array.clone(),
            CompiledTypeDeclaration::Array {
                element_numeric: None,
                element: ValueType::Int,
                max_items: 2,
            },
        ),
        (
            structure.clone(),
            CompiledTypeDeclaration::Struct {
                fields: BTreeMap::from([(
                    field,
                    CompiledStructField {
                        numeric: None,
                        name: "count".into(),
                        data_type: ValueType::Int,
                    },
                )]),
            },
        ),
        (
            enumeration.clone(),
            CompiledTypeDeclaration::Enum {
                variants: BTreeMap::from([(variant, "running".into())]),
            },
        ),
    ]);
    let original =
        TypedArrayValue::new(&table, array.clone(), vec![Value::Int(1), Value::Int(2)]).unwrap();
    let updated = original.with_item(&table, 1, Value::Int(9)).unwrap();
    assert_eq!(original.items(), &[Value::Int(1), Value::Int(2)]);
    assert_eq!(updated.items(), &[Value::Int(1), Value::Int(9)]);
    assert!(original.with_item(&table, 2, Value::Int(3)).is_err());
    assert!(original.with_item(&table, 0, Value::Bool(true)).is_err());
    assert!(TypedArrayValue::new(&table, array, vec![Value::Int(0); 3]).is_err());
    assert!(TypedStructValue::new(&table, structure.clone(), BTreeMap::new()).is_err());
    let record =
        TypedStructValue::new(&table, structure, BTreeMap::from([(field, Value::Int(1))])).unwrap();
    assert_eq!(
        record
            .with_field(&table, field, Value::Int(9))
            .unwrap()
            .fields()[&field],
        Value::Int(9)
    );
    assert_eq!(record.fields()[&field], Value::Int(1));
    assert!(
        TypedEnumValue::new(
            &table,
            enumeration.clone(),
            cell_id::SystemIdGenerator.generate()
        )
        .is_err()
    );
    assert_eq!(
        TypedEnumValue::new(&table, enumeration, variant)
            .unwrap()
            .variant(),
        variant
    );
}
#[test]
fn table_cycles_missing_keys_dynamic_types_and_forged_shapes_are_rejected() {
    let ty = key(source());
    let mut table = BTreeMap::from([(
        ty.clone(),
        CompiledTypeDeclaration::Array {
            element_numeric: None,
            element: ValueType::Typed(ty.clone()),
            max_items: 4,
        },
    )]);
    assert!(validate_type_table(&table).is_err());
    table.insert(
        ty.clone(),
        CompiledTypeDeclaration::Array {
            element_numeric: None,
            element: ValueType::Any,
            max_items: 4,
        },
    );
    assert!(validate_type_table(&table).is_err());
    table.insert(
        ty.clone(),
        CompiledTypeDeclaration::Array {
            element_numeric: None,
            element: ValueType::Int,
            max_items: 4,
        },
    );
    let value =
        Value::Array(TypedArrayValue::new(&table, ty.clone(), vec![Value::Int(1)]).unwrap());
    table.insert(
        ty.clone(),
        CompiledTypeDeclaration::Array {
            element_numeric: None,
            element: ValueType::Bool,
            max_items: 4,
        },
    );
    assert!(
        validate_typed_value(&table, &ValueType::Typed(ty), &value, Default::default()).is_err()
    );
}
#[test]
fn nested_reference_visitor_and_logical_cost_are_bounded_and_debug_redacts_contents() {
    let source = source();
    let array = key(source);
    let record = key(source);
    let field = cell_id::SystemIdGenerator.generate();
    let table = BTreeMap::from([
        (
            array.clone(),
            CompiledTypeDeclaration::Array {
                element_numeric: None,
                element: ValueType::Typed(record.clone()),
                max_items: 4,
            },
        ),
        (
            record.clone(),
            CompiledTypeDeclaration::Struct {
                fields: BTreeMap::from([(
                    field,
                    CompiledStructField {
                        numeric: None,
                        name: "target".into(),
                        data_type: ValueType::Handle,
                    },
                )]),
            },
        ),
    ]);
    let run = cell_id::SystemIdGenerator.generate();
    let owner = OwnerHandle {
        run,
        owner: cell_id::SystemIdGenerator.generate(),
        generation: 1,
    };
    let record = Value::Struct(
        TypedStructValue::new(
            &table,
            record,
            BTreeMap::from([(field, Value::Handle(RuntimeHandle::Owner(owner)))]),
        )
        .unwrap(),
    );
    let value =
        Value::Array(TypedArrayValue::new(&table, array, vec![record.clone(), record]).unwrap());
    let mut refs = 0;
    let cost = visit_value(&value, Default::default(), |value| {
        if matches!(value, Value::Handle(_)) {
            refs += 1;
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(refs, 2);
    assert_eq!(cost.nodes, 5);
    assert!(
        visit_value(
            &value,
            ValueVisitLimits {
                nodes: 4,
                ..Default::default()
            },
            |_| Ok(())
        )
        .is_err()
    );
    assert!(
        visit_value(
            &value,
            ValueVisitLimits {
                bytes: cost.bytes - 1,
                ..Default::default()
            },
            |_| Ok(())
        )
        .is_err()
    );
    assert!(!format!("{value:?}").contains("target"));
}
#[test]
fn construction_bytes_and_shared_dag_type_validation_do_not_expand_unboundedly() {
    let source = source();
    let array = key(source);
    let table = BTreeMap::from([(
        array.clone(),
        CompiledTypeDeclaration::Array {
            element_numeric: None,
            element: ValueType::Str,
            max_items: 4,
        },
    )]);
    assert!(
        TypedArrayValue::new(&table, array, vec![Value::Str("x".repeat(1024 * 1024))]).is_err()
    );
    let mut dag = TypeTable::new();
    let mut previous = key(source);
    dag.insert(
        previous.clone(),
        CompiledTypeDeclaration::Array {
            element_numeric: None,
            element: ValueType::Int,
            max_items: 0,
        },
    );
    for _ in 0..20 {
        let ty = key(source);
        let fields = (0..16)
            .map(|_| {
                (
                    cell_id::SystemIdGenerator.generate(),
                    CompiledStructField {
                        numeric: None,
                        name: "field".into(),
                        data_type: ValueType::Typed(previous.clone()),
                    },
                )
            })
            .collect();
        dag.insert(ty.clone(), CompiledTypeDeclaration::Struct { fields });
        previous = ty;
    }
    validate_type_table(&dag).unwrap();
}
