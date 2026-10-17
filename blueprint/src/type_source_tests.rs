use crate::*;
use blueprint_definition::{
    LibraryPackageSource,
    function_library::{LibraryIdentity, LibraryTarget},
};
use cell_id::{IdGenerator, IdGeneratorExt};
use std::{
    collections::{BTreeMap, BTreeSet},
    hash::{Hash, Hasher},
    sync::Arc,
};
fn identity() -> LibraryIdentity {
    LibraryIdentity {
        id: "test.library_types".into(),
        namespace: cell_id::CellId::from_bytes([
            7, 7, 7, 7, 7, 7, 0x77, 7, 0x87, 7, 7, 7, 7, 7, 7, 7,
        ])
        .unwrap(),
        version: "1.0.0".into(),
    }
}
fn digest(byte: char) -> String {
    format!("sha256:{}", byte.to_string().repeat(64))
}
fn builtin() -> LibraryTypePublication {
    LibraryTypePublication::Builtin {
        release: "types-1".into(),
        targets: vec![LibraryTarget::Native, LibraryTarget::Web],
    }
}
fn source() -> Arc<LibraryTypeSource> {
    LibraryTypeSource::new(identity(), "1".into(), digest('a'), builtin(), None).unwrap()
}
fn key(source: Arc<LibraryTypeSource>) -> TypeKey {
    TypeKey {
        source: TypeSource::Library(source),
        id: cell_id::SystemIdGenerator.generate(),
    }
}
fn hash(value: &impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m4_full_content_identity_is_equal_across_independent_arcs_and_canonical_targets() {
    let a = source();
    let b = LibraryTypeSource::new(
        identity(),
        "1".into(),
        digest('a'),
        LibraryTypePublication::Builtin {
            release: "types-1".into(),
            targets: vec![LibraryTarget::Web, LibraryTarget::Native],
        },
        None,
    )
    .unwrap();
    assert!(!Arc::ptr_eq(&a, &b));
    assert_eq!(a, b);
    assert_eq!(hash(&a), hash(&b));
    assert_eq!(BTreeSet::from([a.clone(), b]).len(), 1);
    let mut variants = Vec::new();
    let mut id = identity();
    id.id = "test.other_types".into();
    variants.push(LibraryTypeSource::new(id, "1".into(), digest('a'), builtin(), None).unwrap());
    let mut id = identity();
    id.namespace = cell_id::SystemIdGenerator.next_raw();
    variants.push(LibraryTypeSource::new(id, "1".into(), digest('a'), builtin(), None).unwrap());
    let mut id = identity();
    id.version = "1.0.1".into();
    variants.push(LibraryTypeSource::new(id, "1".into(), digest('a'), builtin(), None).unwrap());
    variants.push(
        LibraryTypeSource::new(identity(), "1".into(), digest('b'), builtin(), None).unwrap(),
    );
    variants.push(
        LibraryTypeSource::new(
            identity(),
            "1".into(),
            digest('a'),
            LibraryTypePublication::Builtin {
                release: "types-2".into(),
                targets: vec![LibraryTarget::Native, LibraryTarget::Web],
            },
            None,
        )
        .unwrap(),
    );
    variants.push(
        LibraryTypeSource::new(
            identity(),
            "1".into(),
            digest('a'),
            LibraryTypePublication::Builtin {
                release: "types-1".into(),
                targets: vec![LibraryTarget::Native],
            },
            None,
        )
        .unwrap(),
    );
    for value in variants {
        assert_ne!(a, value);
        assert_ne!(a.cmp(&value), std::cmp::Ordering::Equal);
    }
    assert_eq!(a.contract_version(), "1");
    assert_eq!(a.contract_digest(), digest('a'));
    assert!(TypeSource::Library(a).definition().is_none());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m4_wasm_package_and_each_real_provenance_component_participate_in_identity() {
    let p = LibraryPackageSource {
        project: cell_id::SystemIdGenerator.next_raw(),
        asset: cell_id::SystemIdGenerator.next_raw(),
        revision: cell_id::SystemIdGenerator.next_raw(),
    };
    let publication = LibraryTypePublication::Wasm {
        package_digest: digest('b'),
    };
    let make = |publication: LibraryTypePublication, p| {
        LibraryTypeSource::new(identity(), "1".into(), digest('a'), publication, Some(p)).unwrap()
    };
    let a = make(publication.clone(), p);
    assert_ne!(a, source());
    for different in [
        LibraryPackageSource {
            project: cell_id::SystemIdGenerator.next_raw(),
            ..p
        },
        LibraryPackageSource {
            asset: cell_id::SystemIdGenerator.next_raw(),
            ..p
        },
        LibraryPackageSource {
            revision: cell_id::SystemIdGenerator.next_raw(),
            ..p
        },
    ] {
        assert_ne!(a, make(publication.clone(), different));
    }
    assert_ne!(
        a,
        make(
            LibraryTypePublication::Wasm {
                package_digest: digest('c')
            },
            p
        )
    );
    assert_eq!(a.package_source(), Some(p));
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m4_source_shape_capacity_and_contract_version_are_finite_before_freeze() {
    for version in ["", "v1", "2", "1.0.0"] {
        assert!(
            LibraryTypeSource::new(identity(), version.into(), digest('a'), builtin(), None)
                .is_err()
        );
    }
    for value in [digest('A'), "a".repeat(71), "sha256:1".into()] {
        assert!(LibraryTypeSource::new(identity(), "1".into(), value, builtin(), None).is_err());
    }
    assert!(
        LibraryTypeSource::new(
            identity(),
            "1".into(),
            digest('a'),
            LibraryTypePublication::Wasm {
                package_digest: digest('b')
            },
            None
        )
        .is_err()
    );
    assert!(
        LibraryTypeSource::new(
            identity(),
            "1".into(),
            digest('a'),
            LibraryTypePublication::Builtin {
                release: "types-1".into(),
                targets: vec![LibraryTarget::Native, LibraryTarget::Native]
            },
            None
        )
        .is_err()
    );
    let mut id = identity();
    id.id = String::with_capacity(4096);
    id.id.push_str("test.library_types");
    assert!(LibraryTypeSource::new(id, "1".into(), digest('a'), builtin(), None).is_err());
    assert!(source().retained_bytes() <= MAX_LIBRARY_TYPE_SOURCE_BYTES);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m4_library_closure_rejects_cross_source_and_runtime_leaves_without_narrowing_definition() {
    let a = source();
    let outer = key(a.clone());
    let inner = key(a);
    let other = key(source());
    for leaf in [
        ValueType::Bytes,
        ValueType::Handle,
        ValueType::Resource,
        ValueType::Object,
        ValueType::Any,
        ValueType::None,
    ] {
        assert!(
            validate_type_table(&TypeTable::from([(
                outer.clone(),
                CompiledTypeDeclaration::Array {
                    element_numeric: None,
                    element: leaf,
                    max_items: 1
                }
            )]))
            .is_err()
        );
    }
    let mut foreign = identity();
    foreign.version = "2.0.0".into();
    let foreign =
        key(LibraryTypeSource::new(foreign, "1".into(), digest('a'), builtin(), None).unwrap());
    let table = TypeTable::from([
        (
            outer.clone(),
            CompiledTypeDeclaration::Array {
                element_numeric: None,
                element: ValueType::Typed(foreign.clone()),
                max_items: 1,
            },
        ),
        (
            foreign,
            CompiledTypeDeclaration::Array {
                element_numeric: None,
                element: ValueType::Int,
                max_items: 1,
            },
        ),
    ]);
    assert!(validate_type_table(&table).is_err());
    let table = TypeTable::from([
        (
            outer.clone(),
            CompiledTypeDeclaration::Array {
                element_numeric: None,
                element: ValueType::Typed(inner.clone()),
                max_items: 1,
            },
        ),
        (
            inner,
            CompiledTypeDeclaration::Array {
                element_numeric: None,
                element: ValueType::Int,
                max_items: 1,
            },
        ),
    ]);
    assert!(validate_type_table(&table).is_ok());
    assert!(
        validate_type_table(&TypeTable::from([(
            other,
            CompiledTypeDeclaration::Array {
                element_numeric: None,
                element: ValueType::Int,
                max_items: 0
            }
        )]))
        .is_err()
    );
    let definition = DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: cell_id::SystemIdGenerator.next_raw(),
            resource: cell_id::SystemIdGenerator.next_raw(),
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [2; 32],
            },
        },
        definition: cell_id::SystemIdGenerator.generate(),
    };
    let def = TypeKey {
        source: definition.into(),
        id: cell_id::SystemIdGenerator.generate(),
    };
    assert_eq!(def.source.definition(), Some(definition));
    for leaf in [ValueType::Bytes, ValueType::Handle, ValueType::Resource] {
        assert!(
            validate_type_table(&TypeTable::from([(
                def.clone(),
                CompiledTypeDeclaration::Array {
                    element_numeric: None,
                    element: leaf,
                    max_items: 1
                }
            )]))
            .is_ok()
        );
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m4_same_shape_different_library_source_rejects_cast_and_constructor() {
    let a = source();
    let id = cell_id::SystemIdGenerator.generate();
    let first = TypeKey {
        source: TypeSource::Library(a),
        id,
    };
    let second = TypeKey {
        source: TypeSource::Library(
            LibraryTypeSource::new(identity(), "1".into(), digest('b'), builtin(), None).unwrap(),
        ),
        id,
    };
    let table = TypeTable::from([
        (
            first.clone(),
            CompiledTypeDeclaration::Array {
                element_numeric: None,
                element: ValueType::Int,
                max_items: 2,
            },
        ),
        (
            second.clone(),
            CompiledTypeDeclaration::Array {
                element_numeric: None,
                element: ValueType::Int,
                max_items: 2,
            },
        ),
    ]);
    let value =
        Value::Array(TypedArrayValue::new(&table, first.clone(), vec![Value::Int(1)]).unwrap());
    assert!(!ValueType::Typed(second.clone()).can_cast_from(&value.value_type()));
    assert!(value.cast_to(&ValueType::Typed(second.clone())).is_none());
    assert!(
        validate_typed_value(
            &table,
            &ValueType::Typed(second),
            &value,
            Default::default()
        )
        .is_err()
    );
    let owner = key(source());
    let mut table = table;
    table.insert(
        owner.clone(),
        CompiledTypeDeclaration::Array {
            element_numeric: None,
            element: ValueType::Typed(first),
            max_items: 2,
        },
    );
    assert!(TypedArrayValue::new(&table, owner, vec![value]).is_ok());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m4_type_source_backing_is_physical_once_while_slots_remain_per_value() {
    let a = source();
    let first = key(a.clone());
    let second = key(a.clone());
    let table = TypeTable::from([
        (
            first.clone(),
            CompiledTypeDeclaration::Array {
                element_numeric: None,
                element: ValueType::Int,
                max_items: 2,
            },
        ),
        (
            second.clone(),
            CompiledTypeDeclaration::Array {
                element_numeric: None,
                element: ValueType::Typed(first.clone()),
                max_items: 2,
            },
        ),
    ]);
    assert_eq!(type_table_source_bytes(&table).unwrap(), a.retained_bytes());
    let inner =
        Value::Array(TypedArrayValue::new(&table, first.clone(), vec![Value::Int(1)]).unwrap());
    let value = Value::Array(
        TypedArrayValue::new(&table, second.clone(), vec![inner.clone(), inner]).unwrap(),
    );
    let cost = visit_value(&value, Default::default(), |_| Ok(())).unwrap();
    assert_eq!(cost.nodes, 5);
    assert_eq!(type_table_source_bytes(&table).unwrap(), a.retained_bytes());
    let b = source();
    let different_allocation = TypeKey {
        source: TypeSource::Library(b.clone()),
        id: first.id,
    };
    let table = TypeTable::from([
        (
            first,
            CompiledTypeDeclaration::Array {
                element_numeric: None,
                element: ValueType::Int,
                max_items: 2,
            },
        ),
        (
            second,
            CompiledTypeDeclaration::Array {
                element_numeric: None,
                element: ValueType::Typed(different_allocation),
                max_items: 2,
            },
        ),
    ]);
    assert_eq!(
        type_table_source_bytes(&table).unwrap(),
        a.retained_bytes() + b.retained_bytes()
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m4_replacement_preflight_rejects_cost_type_and_identity_before_copy() {
    let array = key(source());
    let field = cell_id::SystemIdGenerator.generate();
    let record = key(source());
    let table = TypeTable::from([
        (
            array.clone(),
            CompiledTypeDeclaration::Array {
                element_numeric: None,
                element: ValueType::Str,
                max_items: 2,
            },
        ),
        (
            record.clone(),
            CompiledTypeDeclaration::Struct {
                fields: BTreeMap::from([(
                    field,
                    CompiledStructField {
                        numeric: None,
                        name: "text".into(),
                        data_type: ValueType::Str,
                    },
                )]),
            },
        ),
    ]);
    let a = TypedArrayValue::new(&table, array, vec![Value::Str("old".into())]).unwrap();
    let s = TypedStructValue::new(
        &table,
        record,
        BTreeMap::from([(field, Value::Str("old".into()))]),
    )
    .unwrap();
    crate::controlled_value::reset_composite_copy_attempts();
    assert!(
        a.with_item(&table, 0, Value::Str("x".repeat(1024 * 1024)))
            .is_err()
    );
    assert!(a.with_item(&table, 0, Value::Int(1)).is_err());
    assert!(
        s.with_field(&table, field, Value::Str("x".repeat(1024 * 1024)))
            .is_err()
    );
    assert!(s.with_field(&table, field, Value::Bool(false)).is_err());
    assert_eq!(crate::controlled_value::composite_copy_attempts(), 0);
    assert_eq!(a.items()[0], Value::Str("old".into()));
    assert_eq!(s.fields()[&field], Value::Str("old".into()));
    let updated = a.with_item(&table, 0, Value::Str("new".into())).unwrap();
    assert!(crate::controlled_value::composite_copy_attempts() > 0);
    assert_eq!(updated.items()[0], Value::Str("new".into()));
    assert_eq!(a.items()[0], Value::Str("old".into()));
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m4_program_accounts_equal_source_allocations_outside_table_and_rejects_unknown_keys() {
    let a = source();
    let b = source();
    let key = key(a.clone());
    let pin_key = TypeKey {
        source: TypeSource::Library(b.clone()),
        id: key.id,
    };
    let owner = SourceOwner {
        project: cell_id::SystemIdGenerator.next_raw(),
        resource: cell_id::SystemIdGenerator.next_raw(),
        definition: cell_id::SystemIdGenerator.generate(),
    };
    let mut program = CompiledProgram::new_with_source(
        owner,
        DefinitionSourceKey {
            resource: FrozenResourceRef {
                project: owner.project,
                resource: owner.resource,
                kind: ResourceKind::Blueprint,
                version: ResourceVersion::Author {
                    project_revision: 1,
                    document_revision: 1,
                    fingerprint: [8; 32],
                },
            },
            definition: owner.definition,
        },
    )
    .unwrap();
    let graph_id = cell_id::SystemIdGenerator.generate();
    let mut graph = Graph::new();
    graph.add_node(Node::new(
        "input",
        NodeKind::Input {
            name: "input".into(),
            ty: ValueType::Typed(pin_key),
        },
    ));
    program.graphs.insert(graph_id, Arc::new(graph));
    program.types.insert(
        key.clone(),
        CompiledTypeDeclaration::Enum {
            variants: BTreeMap::from([(cell_id::SystemIdGenerator.generate(), "state".into())]),
        },
    );
    assert!(program.validate().is_ok());
    assert_eq!(
        type_table_source_bytes(&program.types).unwrap(),
        a.retained_bytes()
    );
    assert_eq!(
        program.type_source_bytes().unwrap(),
        a.retained_bytes() + b.retained_bytes()
    );
    let distinct = PreparedProgram::prepare(Arc::new(program.clone())).unwrap();
    let mut shared = program.clone();
    let mut graph = Graph::new();
    graph.add_node(Node::new(
        "input",
        NodeKind::Input {
            name: "input".into(),
            ty: ValueType::Typed(key.clone()),
        },
    ));
    shared.graphs.insert(graph_id, Arc::new(graph));
    let shared = PreparedProgram::prepare(Arc::new(shared)).unwrap();
    assert_eq!(
        distinct.index_bytes() - shared.index_bytes(),
        b.retained_bytes()
    );
    assert!(
        PreparedProgram::prepare_with_index_budget(
            Arc::new(program.clone()),
            distinct.index_bytes() - 1
        )
        .is_err()
    );
    let mut graph = Graph::new();
    graph.add_node(Node::new(
        "input",
        NodeKind::Input {
            name: "input".into(),
            ty: ValueType::Typed(TypeKey {
                source: key.source,
                id: cell_id::SystemIdGenerator.generate(),
            }),
        },
    ));
    program.graphs.insert(graph_id, Arc::new(graph));
    assert!(program.type_source_bytes().is_err());
    assert!(program.validate().is_err());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m4_direct_source_estimator_is_bounded_even_without_library_backing() {
    let owner = SourceOwner {
        project: cell_id::SystemIdGenerator.next_raw(),
        resource: cell_id::SystemIdGenerator.next_raw(),
        definition: cell_id::SystemIdGenerator.generate(),
    };
    let mut program = CompiledProgram::new(owner);
    let limits = blueprint_definition::DefinitionLimits::default();
    for _ in 0..=limits.graphs {
        program.graphs.insert(
            cell_id::SystemIdGenerator.generate(),
            Arc::new(Graph::new()),
        );
    }
    assert!(program.type_source_bytes().is_err());
    program.graphs.clear();
    let key = EntryKey::Handler(cell_id::SystemIdGenerator.generate());
    program.entries.insert(
        key,
        CompiledEntry {
            graph: cell_id::SystemIdGenerator.generate(),
            node: "missing".into(),
            inputs: (0..257)
                .map(|_| EntryPort {
                    id: cell_id::SystemIdGenerator.generate(),
                    name: "scalar".into(),
                    ty: ValueType::Int,
                })
                .collect(),
            outputs: vec![],
        },
    );
    assert!(program.type_source_bytes().is_err());
    program.entries.clear();
    for _ in 0..=limits.declarations {
        program.variables.insert(
            cell_id::SystemIdGenerator.generate(),
            (ValueType::Int, Value::Int(0)),
        );
    }
    assert!(program.type_source_bytes().is_err());
}
