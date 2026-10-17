//! Actual typed binding/table fixtures. Core receives verified digests from its
//! caller; these tests exercise full identity and projection, not SDK hashing or
//! Runtime source grants. No SDK dependency is introduced into Core.
use crate::*;
use blueprint_definition::{
    AuthorValue, EnumVariantDeclaration, FieldId, LibraryPackageSource, NumericContract, PinType,
    StructFieldDeclaration, TypeDeclaration, TypeDeclarationKind, TypeId, VariantId,
    function_library::*,
};
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
use std::{collections::BTreeMap, sync::Arc};

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

struct Fixture {
    library: LibrarySpec,
    call: CompiledLibraryCall,
    source: Arc<LibraryTypeSource>,
    table: TypeTable,
    record: TypeId,
    list: TypeId,
    tag: TypeId,
    fields: [FieldId; 9],
    variants: [VariantId; 2],
    input: NamedValues,
}

fn fixture() -> Fixture {
    let mut ids = SequenceIdGenerator::new(77_900_000);
    let record = ids.generate();
    let list = ids.generate();
    let tag = ids.generate();
    let fields = std::array::from_fn(|_| ids.generate());
    let variants = [ids.generate(), ids.generate()];
    let declarations = vec![
        TypeDeclaration {
            id: record,
            name: "Projection record".into(),
            body: TypeDeclarationKind::Struct {
                fields: vec![
                    StructFieldDeclaration {
                        id: fields[0],
                        name: "count".into(),
                        data_type: PinType::Integer,
                        numeric: Some(NumericContract {
                            value_type: ScalarType::Integer,
                            constraints: ScalarConstraints::Integer {
                                min: Some(0),
                                max: Some(255),
                            },
                        }),
                    },
                    StructFieldDeclaration {
                        id: fields[1],
                        name: "gain".into(),
                        data_type: PinType::Number,
                        numeric: Some(NumericContract {
                            value_type: ScalarType::Number32,
                            constraints: ScalarConstraints::Number {
                                min: Some(0.0),
                                max: Some(2.0),
                            },
                        }),
                    },
                    StructFieldDeclaration {
                        id: fields[2],
                        name: "string".into(),
                        data_type: PinType::String,
                        numeric: None,
                    },
                    StructFieldDeclaration {
                        id: fields[3],
                        name: "text".into(),
                        data_type: PinType::Text,
                        numeric: None,
                    },
                    StructFieldDeclaration {
                        id: fields[4],
                        name: "name".into(),
                        data_type: PinType::Name,
                        numeric: None,
                    },
                    StructFieldDeclaration {
                        id: fields[5],
                        name: "color".into(),
                        data_type: PinType::Color,
                        numeric: None,
                    },
                    StructFieldDeclaration {
                        id: fields[6],
                        name: "vector".into(),
                        data_type: PinType::Vector,
                        numeric: None,
                    },
                    StructFieldDeclaration {
                        id: fields[7],
                        name: "tag".into(),
                        data_type: PinType::NamedType(tag),
                        numeric: None,
                    },
                    StructFieldDeclaration {
                        id: fields[8],
                        name: "full_integer".into(),
                        data_type: PinType::Integer,
                        numeric: None,
                    },
                ],
            },
        },
        TypeDeclaration {
            id: list,
            name: "Projection list".into(),
            body: TypeDeclarationKind::Array {
                element: PinType::NamedType(record),
                max_items: 4,
                element_numeric: None,
            },
        },
        TypeDeclaration {
            id: tag,
            name: "Projection tag".into(),
            body: TypeDeclarationKind::Enum {
                variants: vec![
                    EnumVariantDeclaration {
                        id: variants[0],
                        name: "Ready".into(),
                    },
                    EnumVariantDeclaration {
                        id: variants[1],
                        name: "Done".into(),
                    },
                ],
            },
        },
    ];
    let mut library: LibrarySpec = LibrarySpec {
        schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
        schema_version: 1,
        id: "test.projection".into(),
        namespace: ids.next_raw(),
        version: "1.0.0".into(),
        name: "Projection".into(),
        description: String::new(),
        types: declarations,
        functions: vec![],
    };
    let port = |key: &str, value_type| CallablePortSpec {
        key: key.into(),
        name: key.into(),
        value_type,
        default: None,
        constraints: ScalarConstraints::None,
    };
    let shapes = [
        ("record", ScalarType::Named(record)),
        ("list", ScalarType::Named(list)),
        ("tag", ScalarType::Named(tag)),
        ("number32", ScalarType::Number32),
        ("zero", ScalarType::Number32),
        ("integer", ScalarType::Integer),
        ("string", ScalarType::String),
    ];
    library.functions.push(CallableSpec {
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
        inputs: shapes
            .iter()
            .map(|(key, ty)| port(&format!("in_{key}"), *ty))
            .collect(),
        parameters: vec![],
        outputs: shapes
            .iter()
            .map(|(key, ty)| port(&format!("out_{key}"), *ty))
            .collect(),
        capabilities: vec![],
        errors: vec![],
    });
    library.validate(Default::default()).unwrap();
    let source = LibraryTypeSource::new(
        library.identity(),
        "1".into(),
        format!("sha256:{}", "a".repeat(64)),
        LibraryTypePublication::Builtin {
            release: "projection-1".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
        None,
    )
    .unwrap();
    let table = compile_library_type_table(&source, &library.types).unwrap();
    let digest = format!("sha256:{}", "c".repeat(64));
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: library.identity(),
            function_id: "project".into(),
            contract_version: "1.0.0".into(),
            contract_digest: digest.clone(),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "projection-1".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
    };
    let call = CompiledLibraryCall::new_typed(
        reference,
        &library,
        &digest,
        Default::default(),
        source.clone(),
    )
    .unwrap();
    let mut f = Fixture {
        library,
        call,
        source,
        table,
        record,
        list,
        tag,
        fields,
        variants,
        input: NamedValues::new(),
    };
    let row = record_value(&f, &f.source, &f.table, i64::MAX);
    let list_value = Value::Array(
        TypedArrayValue::new(
            &f.table,
            key(&f.source, list),
            vec![row.clone(), record_value(&f, &f.source, &f.table, i64::MIN)],
        )
        .unwrap(),
    );
    let tag_value =
        Value::Enum(TypedEnumValue::new(&f.table, key(&f.source, tag), variants[1]).unwrap());
    for (id, port) in f.call.inputs() {
        f.input.insert(
            *id,
            match port.key.as_str() {
                "in_record" => row.clone(),
                "in_list" => list_value.clone(),
                "in_tag" => tag_value.clone(),
                "in_number32" => Value::Float(0.1),
                "in_zero" => Value::Float(-0.0),
                "in_integer" => Value::Int(i64::MAX),
                "in_string" => Value::Str("中文 input".into()),
                _ => unreachable!(),
            },
        );
    }
    f
}

fn key(source: &Arc<LibraryTypeSource>, id: TypeId) -> TypeKey {
    TypeKey {
        source: TypeSource::Library(source.clone()),
        id,
    }
}
fn record_value(
    f: &Fixture,
    source: &Arc<LibraryTypeSource>,
    table: &TypeTable,
    full: i64,
) -> Value {
    Value::Struct(
        TypedStructValue::new(
            table,
            key(source, f.record),
            BTreeMap::from([
                (f.fields[0], Value::Int(255)),
                (f.fields[1], Value::Float(0.1)),
                (f.fields[2], Value::Str("中文 string".into())),
                (f.fields[3], Value::Text("投影 text".into())),
                (f.fields[4], Value::Name("stable-name".into())),
                (f.fields[5], Value::Color([-0.0, 0.1, 1.0, 1.0])),
                (f.fields[6], Value::Vector([-0.0, 0.1, 2.0])),
                (
                    f.fields[7],
                    Value::Enum(
                        TypedEnumValue::new(table, key(source, f.tag), f.variants[0]).unwrap(),
                    ),
                ),
                (f.fields[8], Value::Int(full)),
            ]),
        )
        .unwrap(),
    )
}
fn input_id(f: &Fixture, key: &str) -> blueprint_definition::PortId {
    *f.call
        .inputs()
        .iter()
        .find(|(_, p)| p.key == key)
        .unwrap()
        .0
}
fn output_id(f: &Fixture, key: &str) -> blueprint_definition::PortId {
    *f.call
        .outputs()
        .iter()
        .find(|(_, p)| p.key == key)
        .unwrap()
        .0
}
fn outputs(f: &Fixture) -> BTreeMap<String, AuthorValue> {
    f.call
        .project_inputs(&f.table, &f.input, Default::default())
        .unwrap()
        .into_iter()
        .map(|(key, value)| (key.replacen("in_", "out_", 1), value))
        .collect()
}
fn assert_input_rejected(
    f: &Fixture,
    input: &NamedValues,
    table: &TypeTable,
    kind: LibraryCallErrorKind,
) {
    let before = input.clone();
    crate::library_projection::reset_materializations();
    assert_eq!(
        f.call
            .preflight_input_projection(table, input, Default::default())
            .unwrap_err()
            .kind,
        kind
    );
    assert_eq!(
        f.call
            .project_inputs(table, input, Default::default())
            .unwrap_err()
            .kind,
        kind
    );
    assert_eq!(
        crate::library_projection::materializations(),
        0,
        "whole-tuple rejection precedes projection builders"
    );
    assert_eq!(input, &before);
}
fn assert_output_rejected(
    f: &Fixture,
    values: &BTreeMap<String, AuthorValue>,
    table: &TypeTable,
    kind: LibraryCallErrorKind,
) {
    let before = values.clone();
    crate::library_projection::reset_materializations();
    assert_eq!(
        f.call
            .preflight_output_projection(table, values, Default::default())
            .unwrap_err()
            .kind,
        kind
    );
    assert_eq!(
        f.call
            .project_outputs(table, values, Default::default())
            .unwrap_err()
            .kind,
        kind
    );
    assert_eq!(
        crate::library_projection::materializations(),
        0,
        "no earlier output may be constructed on a late failure"
    );
    assert_eq!(values, &before);
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn library_projection_full_typed_tuple_roundtrips_actual_source_and_all_supported_leaves() {
    let f = fixture();
    crate::library_projection::reset_materializations();
    let input_cost = f
        .call
        .preflight_input_projection(&f.table, &f.input, Default::default())
        .unwrap();
    assert!(input_cost.bytes > 0 && input_cost.nodes > f.input.len());
    assert_eq!(input_cost.temporary_bytes, 0);
    assert_eq!(crate::library_projection::materializations(), 0);
    let candidates = outputs(&f);
    assert_eq!(
        candidates["out_number32"],
        AuthorValue::Number(f64::from(0.1f32))
    );
    let AuthorValue::Number(zero) = candidates["out_zero"] else {
        panic!()
    };
    assert_eq!(zero.to_bits(), 0.0f64.to_bits());
    assert_eq!(candidates["out_integer"], AuthorValue::Integer(i64::MAX));
    let AuthorValue::Array { ty, items } = &candidates["out_list"] else {
        panic!()
    };
    assert_eq!(*ty, PinType::NamedType(f.list));
    assert_eq!(items.len(), 2);
    let AuthorValue::Struct { fields, .. } = &items[1] else {
        panic!()
    };
    assert_eq!(fields[&f.fields[8]], AuthorValue::Integer(i64::MIN));
    let AuthorValue::Struct { ty, fields } = &candidates["out_record"] else {
        panic!()
    };
    assert_eq!(*ty, PinType::NamedType(f.record));
    assert_eq!(fields[&f.fields[3]], AuthorValue::Text("投影 text".into()));
    assert_eq!(
        fields[&f.fields[4]],
        AuthorValue::Name("stable-name".into())
    );
    let AuthorValue::Color(color) = fields[&f.fields[5]] else {
        panic!()
    };
    let AuthorValue::Vector(vector) = fields[&f.fields[6]] else {
        panic!()
    };
    assert_eq!(color[0].to_bits(), 0.0f32.to_bits());
    assert_eq!(vector[0].to_bits(), 0.0f64.to_bits());
    crate::library_projection::reset_materializations();
    let output_cost = f
        .call
        .preflight_output_projection(&f.table, &candidates, Default::default())
        .unwrap();
    assert_eq!(
        output_cost.temporary_bytes,
        2 * 1024 * 1024,
        "constructor scratch is distinct from retained projection bytes"
    );
    assert_eq!(crate::library_projection::materializations(), 0);
    let result = f
        .call
        .project_outputs(&f.table, &candidates, Default::default())
        .unwrap();
    assert!(crate::library_projection::materializations() > 0);
    for (input, p) in f.call.inputs() {
        let output = output_id(&f, &p.key.replacen("in_", "out_", 1));
        match p.key.as_str() {
            "in_number32" => assert_eq!(result[&output], Value::Float(f64::from(0.1f32))),
            "in_zero" => {
                let Value::Float(v) = result[&output] else {
                    panic!()
                };
                assert_eq!(v.to_bits(), 0.0f64.to_bits());
            }
            _ => assert_eq!(result[&output], f.input[input]),
        }
    }
    for value in result.values() {
        visit_value(value, Default::default(), |value| {
            match value {
                Value::Struct(v) => {
                    assert_eq!(v.ty().source, TypeSource::Library(f.source.clone()))
                }
                Value::Array(v) => assert_eq!(v.ty().source, TypeSource::Library(f.source.clone())),
                Value::Enum(v) => assert_eq!(v.ty().source, TypeSource::Library(f.source.clone())),
                _ => {}
            }
            Ok(())
        })
        .unwrap();
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn library_projection_same_shape_foreign_full_sources_and_tables_never_gain_the_binding_source() {
    let f = fixture();
    let mut ids = SequenceIdGenerator::new(77_910_000);
    for change in [
        "publication",
        "digest",
        "namespace",
        "id",
        "version",
        "targets",
        "package",
    ] {
        let mut identity = f.library.identity();
        let mut digest = f.source.contract_digest().to_string();
        let mut publication = LibraryTypePublication::Builtin {
            release: "projection-1".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        };
        let mut package = None;
        match change {
            "publication" => {
                publication = LibraryTypePublication::Builtin {
                    release: "foreign-1".into(),
                    targets: vec![LibraryTarget::Native, LibraryTarget::Web],
                }
            }
            "digest" => digest = format!("sha256:{}", "b".repeat(64)),
            "namespace" => identity.namespace = ids.next_raw(),
            "id" => identity.id = "test.other_projection".into(),
            "version" => identity.version = "2.0.0".into(),
            "targets" => {
                publication = LibraryTypePublication::Builtin {
                    release: "projection-1".into(),
                    targets: vec![LibraryTarget::Native],
                }
            }
            "package" => {
                publication = LibraryTypePublication::Wasm {
                    package_digest: format!("sha256:{}", "d".repeat(64)),
                };
                package = Some(LibraryPackageSource {
                    project: ids.next_raw(),
                    asset: ids.next_raw(),
                    revision: ids.next_raw(),
                });
            }
            _ => unreachable!(),
        }
        let foreign =
            LibraryTypeSource::new(identity, "1".into(), digest, publication, package).unwrap();
        assert_ne!(foreign, f.source);
        let table = compile_library_type_table(&foreign, &f.library.types).unwrap();
        let mut input = f.input.clone();
        input.insert(
            input_id(&f, "in_record"),
            record_value(&f, &foreign, &table, i64::MAX),
        );
        assert_input_rejected(&f, &input, &f.table, LibraryCallErrorKind::Input);
        assert_input_rejected(&f, &f.input, &table, LibraryCallErrorKind::Input);
        let candidate = outputs(&f);
        assert_output_rejected(&f, &candidate, &table, LibraryCallErrorKind::Output);
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn library_projection_candidate_type_field_variant_and_outer_context_ids_are_exact() {
    let f = fixture();
    let original = outputs(&f);
    let mut ids = SequenceIdGenerator::new(77_920_000);
    for change in ["type", "field", "variant", "outer", "capacity"] {
        let mut values = original.clone();
        match change {
            "type" => {
                let AuthorValue::Struct { ty, .. } = values.get_mut("out_record").unwrap() else {
                    panic!()
                };
                *ty = PinType::NamedType(ids.generate());
            }
            "field" => {
                let AuthorValue::Struct { fields, .. } = values.get_mut("out_record").unwrap()
                else {
                    panic!()
                };
                let value = fields.remove(&f.fields[0]).unwrap();
                fields.insert(ids.generate(), value);
            }
            "variant" => {
                let AuthorValue::Enum { variant, .. } = values.get_mut("out_tag").unwrap() else {
                    panic!()
                };
                *variant = ids.generate();
            }
            "outer" => {
                let AuthorValue::Struct { ty, .. } = values.get_mut("out_record").unwrap() else {
                    panic!()
                };
                *ty = PinType::ImportedLibraryType {
                    import: ids.generate(),
                    library: ids.generate(),
                    type_id: f.record,
                };
            }
            "capacity" => {
                let AuthorValue::Array { items, .. } = values.get_mut("out_list").unwrap() else {
                    panic!()
                };
                let row = items[0].clone();
                *items = vec![row; 5];
            }
            _ => unreachable!(),
        }
        assert_output_rejected(&f, &values, &f.table, LibraryCallErrorKind::Output);
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn library_projection_excludes_runtime_bindings_none_bytes_and_nonfinite_candidates() {
    let f = fixture();
    let mut ids = SequenceIdGenerator::new(77_930_000);
    let run = ids.generate();
    let owner = OwnerHandle {
        run,
        owner: ids.generate(),
        generation: 1,
    };
    let issuer = BytesIssuer::new(run, Default::default()).unwrap();
    issuer.register_owner(owner).unwrap();
    let lease = issuer.input(owner, b"unpublished bytes").unwrap();
    let stats = issuer.stats();
    for invalid in [
        Value::None,
        Value::Bytes(lease.clone()),
        Value::Handle(RuntimeHandle::Owner(owner)),
    ] {
        let mut input = f.input.clone();
        input.insert(input_id(&f, "in_string"), invalid);
        assert_input_rejected(&f, &input, &f.table, LibraryCallErrorKind::Input);
    }
    assert_eq!(issuer.stats(), stats);
    for invalid in [AuthorValue::None, AuthorValue::Binding(ids.generate())] {
        let mut values = outputs(&f);
        values.insert("out_string".into(), invalid);
        assert_output_rejected(&f, &values, &f.table, LibraryCallErrorKind::Output);
    }
    // NaN uses bit checks rather than PartialEq when verifying unchanged input.
    for invalid in [f64::INFINITY, f64::NEG_INFINITY, f64::MAX] {
        let mut input = f.input.clone();
        input.insert(input_id(&f, "in_number32"), Value::Float(invalid));
        assert_input_rejected(&f, &input, &f.table, LibraryCallErrorKind::Input);
    }
    let mut values = outputs(&f);
    values.insert("out_number32".into(), AuthorValue::Number(f64::NAN));
    crate::library_projection::reset_materializations();
    assert_eq!(
        f.call
            .project_outputs(&f.table, &values, Default::default())
            .unwrap_err()
            .kind,
        LibraryCallErrorKind::Output
    );
    assert_eq!(crate::library_projection::materializations(), 0);
    let AuthorValue::Number(value) = values["out_number32"] else {
        panic!()
    };
    assert!(value.is_nan());
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn library_projection_late_bad_or_missing_tuple_items_materialize_no_prefix() {
    let f = fixture();
    let mut input = f.input.clone();
    let last = *f.call.inputs().last_key_value().unwrap().0;
    input.insert(last, Value::None);
    assert_input_rejected(&f, &input, &f.table, LibraryCallErrorKind::Input);
    input = f.input.clone();
    input.remove(&last);
    assert_input_rejected(&f, &input, &f.table, LibraryCallErrorKind::Input);
    let mut values = outputs(&f);
    values.insert("out_zero".into(), AuthorValue::None);
    assert_output_rejected(&f, &values, &f.table, LibraryCallErrorKind::Output);
    values = outputs(&f);
    let last = f.call.outputs().last_key_value().unwrap().1.key.clone();
    values.remove(&last);
    assert_output_rejected(&f, &values, &f.table, LibraryCallErrorKind::Output);
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn library_projection_tightened_budgets_refuse_before_materialization_and_scratch_is_explicit() {
    let f = fixture();
    let values = outputs(&f);
    let input_cost = f
        .call
        .preflight_input_projection(&f.table, &f.input, Default::default())
        .unwrap();
    let output_cost = f
        .call
        .preflight_output_projection(&f.table, &values, Default::default())
        .unwrap();
    for (input_limit, output_limit) in [
        (
            LibraryProjectionLimits {
                bytes: input_cost.bytes - 1,
                ..Default::default()
            },
            LibraryProjectionLimits {
                bytes: output_cost.bytes - 1,
                ..Default::default()
            },
        ),
        (
            LibraryProjectionLimits {
                nodes: input_cost.nodes - 1,
                ..Default::default()
            },
            LibraryProjectionLimits {
                nodes: output_cost.nodes - 1,
                ..Default::default()
            },
        ),
        (
            LibraryProjectionLimits {
                depth: 1,
                ..Default::default()
            },
            LibraryProjectionLimits {
                depth: 1,
                ..Default::default()
            },
        ),
        (
            LibraryProjectionLimits {
                string_bytes: 2,
                ..Default::default()
            },
            LibraryProjectionLimits {
                string_bytes: 2,
                ..Default::default()
            },
        ),
    ] {
        crate::library_projection::reset_materializations();
        assert_eq!(
            f.call
                .preflight_input_projection(&f.table, &f.input, input_limit)
                .unwrap_err()
                .kind,
            LibraryCallErrorKind::Budget
        );
        assert_eq!(
            f.call
                .project_inputs(&f.table, &f.input, input_limit)
                .unwrap_err()
                .kind,
            LibraryCallErrorKind::Budget
        );
        assert_eq!(
            f.call
                .preflight_output_projection(&f.table, &values, output_limit)
                .unwrap_err()
                .kind,
            LibraryCallErrorKind::Budget
        );
        assert_eq!(
            f.call
                .project_outputs(&f.table, &values, output_limit)
                .unwrap_err()
                .kind,
            LibraryCallErrorKind::Budget
        );
        assert_eq!(crate::library_projection::materializations(), 0);
    }
    assert_eq!(output_cost.temporary_bytes, 2 * 1024 * 1024);
    assert_eq!(input_cost.temporary_bytes, 0);
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn library_projection_wasm_package_project_asset_revision_are_part_of_the_exact_source() {
    let mut f = fixture();
    let mut ids = SequenceIdGenerator::new(77_940_000);
    let package = LibraryPackageSource {
        project: ids.next_raw(),
        asset: ids.next_raw(),
        revision: ids.next_raw(),
    };
    let publication = LibraryTypePublication::Wasm {
        package_digest: format!("sha256:{}", "e".repeat(64)),
    };
    let source = LibraryTypeSource::new(
        f.library.identity(),
        "1".into(),
        f.source.contract_digest().into(),
        publication.clone(),
        Some(package),
    )
    .unwrap();
    let digest = format!("sha256:{}", "c".repeat(64));
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: f.library.identity(),
            function_id: "project".into(),
            contract_version: "1.0.0".into(),
            contract_digest: digest.clone(),
        },
        implementation: ImplementationRef::Wasm {
            package_digest: format!("sha256:{}", "e".repeat(64)),
            module_digest: format!("sha256:{}", "f".repeat(64)),
            entry_key: 0,
            abi_version: 1,
            profile: TYPED_WASM_PROFILE.into(),
        },
    };
    f.call = CompiledLibraryCall::new_typed(
        reference,
        &f.library,
        &digest,
        Default::default(),
        source.clone(),
    )
    .unwrap();
    assert_eq!(f.call.package_source(), Some(package));
    assert!(f.call.clone().with_package_source(None).is_err());
    assert_eq!(
        f.call.clone().with_package_source(Some(package)).unwrap(),
        f.call
    );
    f.source = source;
    f.table = compile_library_type_table(&f.source, &f.library.types).unwrap();
    let row = record_value(&f, &f.source, &f.table, i64::MAX);
    let list = Value::Array(
        TypedArrayValue::new(&f.table, key(&f.source, f.list), vec![row.clone()]).unwrap(),
    );
    let tag =
        Value::Enum(TypedEnumValue::new(&f.table, key(&f.source, f.tag), f.variants[1]).unwrap());
    f.input.insert(input_id(&f, "in_record"), row);
    f.input.insert(input_id(&f, "in_list"), list);
    f.input.insert(input_id(&f, "in_tag"), tag);
    let dto = outputs(&f);
    f.call
        .project_outputs(&f.table, &dto, Default::default())
        .unwrap();
    for field in ["project", "asset", "revision"] {
        let mut foreign_package = package;
        match field {
            "project" => foreign_package.project = ids.next_raw(),
            "asset" => foreign_package.asset = ids.next_raw(),
            _ => foreign_package.revision = ids.next_raw(),
        }
        assert!(
            f.call
                .clone()
                .with_package_source(Some(foreign_package))
                .is_err()
        );
        let foreign = LibraryTypeSource::new(
            f.library.identity(),
            "1".into(),
            f.source.contract_digest().into(),
            publication.clone(),
            Some(foreign_package),
        )
        .unwrap();
        assert_ne!(foreign, f.source);
        let table = compile_library_type_table(&foreign, &f.library.types).unwrap();
        let mut input = f.input.clone();
        input.insert(
            input_id(&f, "in_record"),
            record_value(&f, &foreign, &table, i64::MAX),
        );
        assert_input_rejected(&f, &input, &f.table, LibraryCallErrorKind::Input);
        assert_output_rejected(&f, &dto, &table, LibraryCallErrorKind::Output);
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn library_projection_candidate_numeric_rounding_zero_and_i64_endpoints_are_checked_before_construction()
 {
    let f = fixture();
    for endpoint in [i64::MIN, i64::MAX] {
        let mut dto = outputs(&f);
        dto.insert("out_number32".into(), AuthorValue::Number(0.1));
        dto.insert("out_zero".into(), AuthorValue::Number(-0.0));
        dto.insert("out_integer".into(), AuthorValue::Integer(endpoint));
        let AuthorValue::Struct { fields, .. } = dto.get_mut("out_record").unwrap() else {
            panic!()
        };
        fields.insert(f.fields[1], AuthorValue::Number(0.1));
        fields.insert(f.fields[5], AuthorValue::Color([-0.0, 0.1, 1.0, 1.0]));
        fields.insert(f.fields[6], AuthorValue::Vector([-0.0, 0.1, 2.0]));
        let result = f
            .call
            .project_outputs(&f.table, &dto, Default::default())
            .unwrap();
        let Value::Float(number) = result[&output_id(&f, "out_number32")] else {
            panic!()
        };
        let Value::Float(zero) = result[&output_id(&f, "out_zero")] else {
            panic!()
        };
        assert_eq!(number.to_bits(), f64::from(0.1f32).to_bits());
        assert_eq!(zero.to_bits(), 0.0f64.to_bits());
        assert_eq!(result[&output_id(&f, "out_integer")], Value::Int(endpoint));
        let Value::Struct(record) = &result[&output_id(&f, "out_record")] else {
            panic!()
        };
        let Value::Float(gain) = record.fields()[&f.fields[1]] else {
            panic!()
        };
        let Value::Color(color) = record.fields()[&f.fields[5]] else {
            panic!()
        };
        let Value::Vector(vector) = record.fields()[&f.fields[6]] else {
            panic!()
        };
        assert_eq!(gain.to_bits(), f64::from(0.1f32).to_bits());
        assert_eq!(color[0].to_bits(), 0.0f32.to_bits());
        assert_eq!(color[1].to_bits(), 0.1f32.to_bits());
        assert_eq!(vector[0].to_bits(), 0.0f64.to_bits());
        assert_eq!(vector[1].to_bits(), 0.1f64.to_bits());
    }
    for change in ["narrow", "gain", "color", "vector"] {
        let mut dto = outputs(&f);
        let AuthorValue::Struct { fields, .. } = dto.get_mut("out_record").unwrap() else {
            panic!()
        };
        match change {
            "narrow" => {
                fields.insert(f.fields[0], AuthorValue::Integer(256));
            }
            "gain" => {
                fields.insert(f.fields[1], AuthorValue::Number(2.1));
            }
            "color" => {
                fields.insert(
                    f.fields[5],
                    AuthorValue::Color([f32::INFINITY, 0.0, 0.0, 1.0]),
                );
            }
            "vector" => {
                fields.insert(f.fields[6], AuthorValue::Vector([f64::INFINITY, 0.0, 0.0]));
            }
            _ => unreachable!(),
        }
        assert_output_rejected(&f, &dto, &f.table, LibraryCallErrorKind::Output);
    }
}

struct PublicNumberTaskFixture {
    library: LibrarySpec,
    reference: ExactCallableRef,
    digest: String,
    import: blueprint_definition::ImportId,
    package: LibraryPackageSource,
}

fn public_number_task_fixture(write: bool) -> PublicNumberTaskFixture {
    let mut ids = SequenceIdGenerator::new(77_950_000);
    let port = CallablePortSpec {
        key: "value".into(),
        name: "Value".into(),
        value_type: ScalarType::Number,
        default: None,
        constraints: ScalarConstraints::None,
    };
    let library = LibrarySpec {
        schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
        schema_version: 1,
        id: "test.public_number".into(),
        namespace: ids.next_raw(),
        version: "1.0.0".into(),
        name: "Public Number Task".into(),
        description: String::new(),
        types: vec![],
        functions: vec![CallableSpec {
            id: if write { "write_number" } else { "read_number" }.into(),
            version: "1.0.0".into(),
            name: "Number".into(),
            category: "Test".into(),
            description: String::new(),
            effect: CallableEffect::Write,
            call_kind: CallableKind::Task,
            determinism: CallableDeterminism::Unspecified,
            query_epoch: QueryEpoch::None,
            state_model: CallableStateModel::Invocation,
            host_context: Some(HostContextSpec::UiPublicPropertyNumber),
            inputs: if write { vec![port.clone()] } else { vec![] },
            parameters: vec![],
            outputs: if write { vec![] } else { vec![port] },
            capabilities: vec![
                if write {
                    "ui.public_property.write"
                } else {
                    "ui.public_property.read"
                }
                .into(),
            ],
            errors: vec![],
        }],
    };
    let digest = format!("sha256:{}", "c".repeat(64));
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: library.identity(),
            function_id: library.functions[0].id.clone(),
            contract_version: "1.0.0".into(),
            contract_digest: digest.clone(),
        },
        implementation: ImplementationRef::Wasm {
            package_digest: format!("sha256:{}", "e".repeat(64)),
            module_digest: format!("sha256:{}", "f".repeat(64)),
            abi_version: 1,
            profile: PUBLIC_NUMBER_TASK_WASM_PROFILE.into(),
            entry_key: 0,
        },
    };
    PublicNumberTaskFixture {
        library,
        reference,
        digest,
        import: ids.generate(),
        package: LibraryPackageSource {
            project: ids.next_raw(),
            asset: ids.next_raw(),
            revision: ids.next_raw(),
        },
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn library_projection_public_number_wasm_builder_preserves_context_and_exact_source() {
    for write in [false, true] {
        let f = public_number_task_fixture(write);
        let call = CompiledLibraryCall::new_public_property(
            f.reference.clone(),
            &f.library,
            &f.digest,
            Default::default(),
            f.import,
        )
        .unwrap();
        assert!(call.is_task());
        assert_eq!(call.public_context_import(), Some(f.import));
        assert_eq!(call.context_target(), None);
        assert_eq!(
            call.package_source(),
            None,
            "source is attached after construction"
        );
        assert_eq!(
            call.input_types().get("public_target"),
            Some(&ValueType::Handle)
        );
        assert_eq!(call.inputs().len(), usize::from(write));
        assert_eq!(call.outputs().len(), usize::from(!write));
        let call = call
            .with_error_mode(blueprint_definition::LibraryErrorMode::Propagate)
            .unwrap()
            .with_package_source(Some(f.package))
            .unwrap();
        assert_eq!(call.reference(), &f.reference);
        assert_eq!(call.package_source(), Some(f.package));
        let mut ids = SequenceIdGenerator::new(77_960_000);
        for component in ["project", "asset", "revision"] {
            let mut other = f.package;
            match component {
                "project" => other.project = ids.next_raw(),
                "asset" => other.asset = ids.next_raw(),
                _ => other.revision = ids.next_raw(),
            }
            let different = call.clone().with_package_source(Some(other)).unwrap();
            assert_ne!(
                different, call,
                "{component} must remain part of frozen identity"
            );
        }
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn library_projection_public_number_wasm_rejects_missing_context_and_wrong_contract() {
    let f = public_number_task_fixture(false);
    assert!(
        CompiledLibraryCall::new(
            f.reference.clone(),
            &f.library,
            &f.digest,
            Default::default()
        )
        .is_err()
    );
    let mut ids = SequenceIdGenerator::new(77_970_000);
    assert!(
        CompiledLibraryCall::new_bound(
            f.reference.clone(),
            &f.library,
            &f.digest,
            Default::default(),
            ids.generate()
        )
        .is_err()
    );
    for profile in [
        SCALAR_WASM_PROFILE,
        TYPED_WASM_PROFILE,
        BUFFER_WASM_PROFILE,
        HOST_TASK_WASM_PROFILE,
        "cell.host.unapproved.task.v1",
    ] {
        let mut reference = f.reference.clone();
        let ImplementationRef::Wasm {
            profile: actual, ..
        } = &mut reference.implementation
        else {
            unreachable!()
        };
        *actual = profile.into();
        assert!(
            CompiledLibraryCall::new_public_property(
                reference,
                &f.library,
                &f.digest,
                Default::default(),
                f.import
            )
            .is_err(),
            "unapproved profile {profile}"
        );
    }
    let mut reference = f.reference.clone();
    let ImplementationRef::Wasm { abi_version, .. } = &mut reference.implementation else {
        unreachable!()
    };
    *abi_version = 2;
    assert!(
        CompiledLibraryCall::new_public_property(
            reference,
            &f.library,
            &f.digest,
            Default::default(),
            f.import
        )
        .is_err()
    );
    let mut library = f.library.clone();
    library.functions[0]
        .capabilities
        .push("ui.public_property.write".into());
    assert!(
        CompiledLibraryCall::new_public_property(
            f.reference,
            &library,
            &f.digest,
            Default::default(),
            f.import
        )
        .is_err()
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn library_projection_builtin_contexts_remain_supported_and_wasm_bound_objects_rejected() {
    let f = public_number_task_fixture(false);
    let mut library = f.library.clone();
    library.functions[0].effect = CallableEffect::Query;
    library.functions[0].call_kind = CallableKind::Function;
    library.functions[0].query_epoch = QueryEpoch::HostEpoch;
    let mut reference = f.reference.clone();
    reference.implementation = ImplementationRef::Builtin {
        implementation_release: "public-context-test-1".into(),
        targets: vec![LibraryTarget::Native, LibraryTarget::Web],
    };
    let public = CompiledLibraryCall::new_public_property(
        reference.clone(),
        &library,
        &f.digest,
        Default::default(),
        f.import,
    )
    .unwrap();
    assert_eq!(public.public_context_import(), Some(f.import));
    assert!(public.clone().with_package_source(Some(f.package)).is_err());
    let mut ids = SequenceIdGenerator::new(77_980_000);
    for object_kind in [
        HostContextObjectKind::UiWidget,
        HostContextObjectKind::Animator,
    ] {
        library.functions[0].host_context = Some(HostContextSpec::BoundObject { object_kind });
        let target = ids.generate();
        let builtin = CompiledLibraryCall::new_bound(
            reference.clone(),
            &library,
            &f.digest,
            Default::default(),
            target,
        )
        .unwrap();
        assert_eq!(builtin.context_target(), Some(target));
        assert_eq!(builtin.public_context_import(), None);
        for profile in [SCALAR_WASM_PROFILE, PUBLIC_NUMBER_TASK_WASM_PROFILE] {
            let mut external = f.reference.clone();
            let ImplementationRef::Wasm {
                profile: actual, ..
            } = &mut external.implementation
            else {
                unreachable!()
            };
            *actual = profile.into();
            assert!(
                CompiledLibraryCall::new_bound(
                    external,
                    &library,
                    &f.digest,
                    Default::default(),
                    target
                )
                .is_err()
            );
        }
    }
}

fn animator_task_fixture(seek: bool) -> PublicNumberTaskFixture {
    let mut f = public_number_task_fixture(seek);
    f.library.id = "test.animator".into();
    let spec = &mut f.library.functions[0];
    spec.id = if seek { "seek_seconds" } else { "read_seconds" }.into();
    spec.host_context = Some(HostContextSpec::BoundObject {
        object_kind: HostContextObjectKind::Animator,
    });
    spec.capabilities = vec![
        if seek {
            "animator.seek"
        } else {
            "animator.get_phase"
        }
        .into(),
    ];
    f.reference.identity.function_id = spec.id.clone();
    f.reference.identity.library = f.library.identity();
    let ImplementationRef::Wasm { profile, .. } = &mut f.reference.implementation else {
        unreachable!()
    };
    *profile = ANIMATOR_TASK_WASM_PROFILE.into();
    f
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn library_projection_animator_wasm_task_preserves_binding_and_exact_source() {
    for seek in [false, true] {
        let f = animator_task_fixture(seek);
        let mut ids = SequenceIdGenerator::new(77_990_000);
        let target = ids.generate();
        let call = CompiledLibraryCall::new_bound(
            f.reference.clone(),
            &f.library,
            &f.digest,
            Default::default(),
            target,
        )
        .unwrap();
        assert!(call.is_task());
        assert_eq!(call.context_target(), Some(target));
        assert_eq!(call.public_context_import(), None);
        assert!(
            !call
                .input_types()
                .contains_key(blueprint_definition::LIBRARY_PUBLIC_TARGET_PIN)
        );
        assert_eq!(call.inputs().len(), usize::from(seek));
        assert_eq!(call.outputs().len(), usize::from(!seek));
        assert_eq!(call.package_source(), None);
        let call = call
            .with_error_mode(blueprint_definition::LibraryErrorMode::Propagate)
            .unwrap()
            .with_package_source(Some(f.package))
            .unwrap();
        assert_eq!(call.reference(), &f.reference);
        assert_eq!(call.package_source(), Some(f.package));
        for component in ["project", "asset", "revision"] {
            let mut other = f.package;
            match component {
                "project" => other.project = ids.next_raw(),
                "asset" => other.asset = ids.next_raw(),
                _ => other.revision = ids.next_raw(),
            }
            assert_ne!(call.clone().with_package_source(Some(other)).unwrap(), call);
        }
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn library_projection_animator_wasm_task_rejects_foreign_profile_context_and_capability() {
    let f = animator_task_fixture(false);
    let mut ids = SequenceIdGenerator::new(78_000_000);
    let target = ids.generate();
    assert!(
        CompiledLibraryCall::new(
            f.reference.clone(),
            &f.library,
            &f.digest,
            Default::default(),
        )
        .is_err()
    );
    assert!(
        CompiledLibraryCall::new_public_property(
            f.reference.clone(),
            &f.library,
            &f.digest,
            Default::default(),
            f.import,
        )
        .is_err()
    );
    for profile in [
        SCALAR_WASM_PROFILE,
        TYPED_WASM_PROFILE,
        BUFFER_WASM_PROFILE,
        HOST_TASK_WASM_PROFILE,
        PUBLIC_NUMBER_TASK_WASM_PROFILE,
    ] {
        let mut reference = f.reference.clone();
        let ImplementationRef::Wasm {
            profile: actual, ..
        } = &mut reference.implementation
        else {
            unreachable!()
        };
        *actual = profile.into();
        assert!(
            CompiledLibraryCall::new_bound(
                reference,
                &f.library,
                &f.digest,
                Default::default(),
                target,
            )
            .is_err(),
            "foreign profile {profile}"
        );
    }
    let mut widget = f.library.clone();
    widget.functions[0].host_context = Some(HostContextSpec::BoundObject {
        object_kind: HostContextObjectKind::UiWidget,
    });
    assert!(
        CompiledLibraryCall::new_bound(
            f.reference.clone(),
            &widget,
            &f.digest,
            Default::default(),
            target,
        )
        .is_err()
    );
    let mut wrong_capability = f.library.clone();
    wrong_capability.functions[0].capabilities = vec!["ui.public_property.read".into()];
    assert!(
        CompiledLibraryCall::new_bound(
            f.reference,
            &wrong_capability,
            &f.digest,
            Default::default(),
            target,
        )
        .is_err()
    );
}
