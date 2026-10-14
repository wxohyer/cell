use blueprint_definition::{
    EnumVariantDeclaration, FieldId, PinType, StructFieldDeclaration, TypeDeclaration,
    TypeDeclarationKind, TypeId, VariantId,
};
use cell_blueprint_function::*;
use std::collections::BTreeMap;

fn type_id(n: u8) -> TypeId {
    format!("bptype:00000000-0000-4000-8000-{n:012}")
        .parse()
        .unwrap()
}
fn field_id(n: u8) -> FieldId {
    format!("bpfield:00000000-0000-4000-8000-{n:012}")
        .parse()
        .unwrap()
}
fn variant_id(n: u8) -> VariantId {
    format!("bpvariant:00000000-0000-4000-8000-{n:012}")
        .parse()
        .unwrap()
}
fn primitive_library() -> LibrarySpec {
    serde_json::from_str(include_str!(
        "../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap()
}
fn declarations() -> Vec<TypeDeclaration> {
    vec![
        TypeDeclaration {
            id: type_id(1),
            name: "Points".into(),
            body: TypeDeclarationKind::Array {
                element_numeric: None,
                element: PinType::Number,
                max_items: 8,
            },
        },
        TypeDeclaration {
            id: type_id(2),
            name: "Sample".into(),
            body: TypeDeclarationKind::Struct {
                fields: vec![
                    StructFieldDeclaration {
                        numeric: None,
                        id: field_id(4),
                        name: "position".into(),
                        data_type: PinType::NamedType(type_id(1)),
                    },
                    StructFieldDeclaration {
                        numeric: None,
                        id: field_id(5),
                        name: "label".into(),
                        data_type: PinType::String,
                    },
                ],
            },
        },
        TypeDeclaration {
            id: type_id(3),
            name: "Mode".into(),
            body: TypeDeclarationKind::Enum {
                variants: vec![
                    EnumVariantDeclaration {
                        id: variant_id(6),
                        name: "Compact".into(),
                    },
                    EnumVariantDeclaration {
                        id: variant_id(7),
                        name: "Full".into(),
                    },
                ],
            },
        },
    ]
}
fn named_library() -> LibrarySpec {
    let mut library = primitive_library();
    library.types = declarations();
    let function = &mut library.functions[0];
    function.inputs = vec![CallablePortSpec {
        key: "sample".into(),
        name: "Sample".into(),
        value_type: ScalarType::Named(type_id(2)),
        default: None,
        constraints: ScalarConstraints::None,
    }];
    function.outputs = function.inputs.clone();
    function.outputs[0].key = "result".into();
    library
}

#[test]
fn independent_type_contract_byte_and_domain_sha256_vector() {
    let mut library = primitive_library();
    library.types = vec![declarations().pop().unwrap()];
    const EXPECTED: &str = r#"{"types":[{"body":{"kind":"enum","variants":[{"id":"bpvariant:00000000-0000-4000-8000-000000000006","name":"Compact"},{"id":"bpvariant:00000000-0000-4000-8000-000000000007","name":"Full"}]},"id":"bptype:00000000-0000-4000-8000-000000000003","name":"Mode"}],"version":"1"}"#;
    assert_eq!(
        canonical_library_type_contract_bytes(&library).unwrap(),
        EXPECTED.as_bytes()
    );
    assert_eq!(
        library_type_contract_digest(&library).unwrap(),
        "sha256:27442539d051a99c82d12d58bf6bf1e7051702a15e67688220b47ca6e5b34d38"
    );
    // Pure type shape has its own digest; publication/identity is branded by
    // LibraryTypeSource rather than weakening the whole callable identity.
    let digest = library_type_contract_digest(&library).unwrap();
    library.version = "1.0.1".into();
    assert_eq!(library_type_contract_digest(&library).unwrap(), digest);
    library.types.clear();
    assert_eq!(
        canonical_library_type_contract_bytes(&library).unwrap(),
        br#"{"types":[],"version":"1"}"#
    );
}

#[test]
fn declaration_member_order_is_canonical_and_whole_closure_is_frozen() {
    let mut library = named_library();
    let type_digest = library_type_contract_digest(&library).unwrap();
    let callable_digest = contract_digest(&library, "lerp").unwrap();
    library.types.reverse();
    for declaration in &mut library.types {
        match &mut declaration.body {
            TypeDeclarationKind::Array { .. } => {}
            TypeDeclarationKind::Struct { fields } => fields.reverse(),
            TypeDeclarationKind::Enum { variants } => variants.reverse(),
        }
    }
    assert_eq!(library_type_contract_digest(&library).unwrap(), type_digest);
    assert_eq!(contract_digest(&library, "lerp").unwrap(), callable_digest);
    let projection: serde_json::Value =
        serde_json::from_slice(&canonical_contract_bytes(&library, "lerp").unwrap()).unwrap();
    assert_eq!(
        projection["function"]["library_type_contract_digest"],
        type_digest
    );
    // The enum is not reachable from Sample; the shared contract still freezes it.
    let declaration = library
        .types
        .iter_mut()
        .find(|d| d.id == type_id(3))
        .unwrap();
    declaration.name = "RenamedMode".into();
    assert_ne!(library_type_contract_digest(&library).unwrap(), type_digest);
    assert_ne!(contract_digest(&library, "lerp").unwrap(), callable_digest);
}

#[test]
fn every_runtime_name_type_member_and_array_bound_changes_the_contract() {
    let library = named_library();
    let original = library_type_contract_digest(&library).unwrap();
    for change in 0..8 {
        let mut variant = library.clone();
        match change {
            0 => variant.types[0].name = "OtherPoints".into(),
            1 => {
                let TypeDeclarationKind::Array { max_items, .. } = &mut variant.types[0].body
                else {
                    panic!()
                };
                *max_items = 9;
            }
            2 => {
                let TypeDeclarationKind::Array { element, .. } = &mut variant.types[0].body else {
                    panic!()
                };
                *element = PinType::Integer;
            }
            3 => {
                let TypeDeclarationKind::Struct { fields } = &mut variant.types[1].body else {
                    panic!()
                };
                fields[0].name = "otherPosition".into();
            }
            4 => {
                let TypeDeclarationKind::Struct { fields } = &mut variant.types[1].body else {
                    panic!()
                };
                fields[0].id = field_id(9);
            }
            5 => {
                let TypeDeclarationKind::Struct { fields } = &mut variant.types[1].body else {
                    panic!()
                };
                fields[1].data_type = PinType::Text;
            }
            6 => {
                let TypeDeclarationKind::Enum { variants } = &mut variant.types[2].body else {
                    panic!()
                };
                variants[0].name = "OtherCompact".into();
            }
            7 => {
                let TypeDeclarationKind::Enum { variants } = &mut variant.types[2].body else {
                    panic!()
                };
                variants[0].id = variant_id(9);
            }
            _ => unreachable!(),
        }
        assert_ne!(
            library_type_contract_digest(&variant).unwrap(),
            original,
            "change {change}"
        );
        assert_ne!(
            contract_digest(&variant, "lerp").unwrap(),
            contract_digest(&library, "lerp").unwrap()
        );
    }
    let mut primitive = primitive_library();
    let original = canonical_contract_bytes(&primitive, "lerp").unwrap();
    primitive.types = declarations();
    assert_eq!(
        canonical_contract_bytes(&primitive, "lerp").unwrap(),
        original
    );
}

#[test]
fn type_helpers_reject_invalid_closures_before_canonicalization() {
    for change in 0..6 {
        let mut library = named_library();
        match change {
            0 => {
                library.types.remove(0);
            }
            1 => {
                let TypeDeclarationKind::Array { element, .. } = &mut library.types[0].body else {
                    panic!()
                };
                *element = PinType::NamedType(type_id(2));
            }
            2 => library.types.push(library.types[0].clone()),
            3 => {
                let TypeDeclarationKind::Struct { fields } = &mut library.types[1].body else {
                    panic!()
                };
                fields[1].id = fields[0].id;
            }
            4 => {
                library.functions[0].inputs[0].default =
                    Some(blueprint_definition::AuthorValue::String(
                        "compound JSON is not a scalar default".into(),
                    ))
            }
            5 => {
                let TypeDeclarationKind::Array { element, .. } = &mut library.types[0].body else {
                    panic!()
                };
                *element = PinType::Any;
            }
            _ => unreachable!(),
        };
        assert!(canonical_library_type_contract_bytes(&library).is_err());
        assert!(library_type_contract_digest(&library).is_err());
        assert!(canonical_contract_bytes(&library, "lerp").is_err());
    }
}

fn never_invoke(_: &PreparedInputs) -> NodeResult<OwnedOutputs> {
    panic!("old ABI invoked named body")
}
fn never_buffer(
    _: &buffer::PreparedInputs,
    _: &mut buffer::BufferContext<'_>,
) -> NodeResult<buffer::OwnedOutputs> {
    panic!("old buffer ABI invoked named body")
}

#[test]
fn scalar_buffer_native_guest_and_all_wire_directions_refuse_named_fields() {
    let mut library = named_library();
    library.functions[0].call_kind = CallableKind::Task;
    let spec = &library.functions[0];
    let callable = NativeCallable::new(spec.clone(), NativeInvoker::Compute(never_invoke));
    assert!(
        NativeLibrary::new(
            library.identity(),
            "Typed".into(),
            "".into(),
            vec![callable.clone()],
            "typed-1".into(),
            vec![LibraryTarget::Native]
        )
        .is_err()
    );
    assert!(
        guest::GuestLibrary::new(
            library.identity(),
            "Typed".into(),
            "".into(),
            vec![callable]
        )
        .is_err()
    );
    let buffer_callable =
        NativeCallable::new(spec.clone(), NativeInvoker::BufferCompute(never_buffer));
    assert!(
        NativeLibrary::new_buffer(
            library.identity(),
            "Typed".into(),
            "".into(),
            vec![buffer_callable.clone()],
            "typed-1".into(),
            vec![LibraryTarget::Native]
        )
        .is_err()
    );
    assert!(
        guest::GuestLibrary::new_buffer(
            library.identity(),
            "Typed".into(),
            "".into(),
            vec![buffer_callable]
        )
        .is_err()
    );
    assert!(wire::encode_request(spec, &CallArguments::default(), Default::default()).is_err());
    assert!(
        wire::decode_request(
            spec,
            br#"{"wire_version":1,"inputs":{},"parameters":{}}"#,
            Default::default()
        )
        .is_err()
    );
    assert!(wire::encode_response(spec, Ok(OwnedOutputs::default()), Default::default()).is_err());
    for status in [0, 1, 2] {
        assert_eq!(
            wire::decode_response(spec, status, b"{}", Default::default())
                .unwrap_err()
                .kind(),
            NodeErrorKind::InvalidContract
        );
        assert_eq!(
            buffer::validate_completed_lengths(
                spec,
                status,
                b"{}",
                &BTreeMap::new(),
                Default::default()
            )
            .unwrap_err()
            .kind(),
            NodeErrorKind::InvalidContract
        );
        assert_eq!(
            buffer::validate_completed_control(
                spec,
                status,
                b"{}",
                &BTreeMap::new(),
                Default::default()
            )
            .unwrap_err()
            .kind(),
            NodeErrorKind::InvalidContract
        );
    }
    assert!(
        buffer::HostCall::prepare(spec, buffer::CallArguments::default(), Default::default())
            .is_err()
    );
    assert!(buffer::HostCall::from_wire(spec, b"{}", BTreeMap::new(), Default::default()).is_err());
    assert!(
        buffer::validate_request_lengths(spec, b"{}", &BTreeMap::new(), Default::default())
            .is_err()
    );
    let field = guest::StaticField {
        key: "named",
        name: "Named",
        value_type: ScalarType::Named(type_id(2)),
        default: None,
        constraints: guest::StaticConstraints::None,
    };
    assert!(std::panic::catch_unwind(|| field.checked()).is_err());
    assert!(std::panic::catch_unwind(|| field.checked_buffer(false)).is_err());
    assert!(std::panic::catch_unwind(|| field.checked_buffer(true)).is_err());
}
#[test]
fn numeric_member_mode_and_range_enter_the_same_type_and_callable_digest() {
    use blueprint_definition::{
        NumericContract,
        function_library::{ScalarConstraints, ScalarType},
    };
    let mut library = named_library();
    let Some(record) = library
        .types
        .iter_mut()
        .find(|d| matches!(d.body, TypeDeclarationKind::Struct { .. }))
    else {
        unreachable!()
    };
    let TypeDeclarationKind::Struct { fields } = &mut record.body else {
        unreachable!()
    };
    fields[0].data_type = PinType::Number;
    fields[0].numeric = Some(NumericContract {
        value_type: ScalarType::Number32,
        constraints: ScalarConstraints::Number {
            min: Some(-0.0),
            max: Some(2.0),
        },
    });
    let type_digest = library_type_contract_digest(&library).unwrap();
    let function = &library.functions[0].id;
    let callable_digest = contract_digest(&library, function).unwrap();
    let mut zero = library.clone();
    let TypeDeclarationKind::Struct { fields } = &mut zero
        .types
        .iter_mut()
        .find(|d| matches!(d.body, TypeDeclarationKind::Struct { .. }))
        .unwrap()
        .body
    else {
        unreachable!()
    };
    fields[0].numeric.as_mut().unwrap().constraints = ScalarConstraints::Number {
        min: Some(0.0),
        max: Some(2.0),
    };
    assert_eq!(type_digest, library_type_contract_digest(&zero).unwrap());
    assert_eq!(callable_digest, contract_digest(&zero, function).unwrap());
    let mut mode = library.clone();
    let TypeDeclarationKind::Struct { fields } = &mut mode
        .types
        .iter_mut()
        .find(|d| matches!(d.body, TypeDeclarationKind::Struct { .. }))
        .unwrap()
        .body
    else {
        unreachable!()
    };
    fields[0].numeric.as_mut().unwrap().value_type = ScalarType::Number;
    assert_ne!(type_digest, library_type_contract_digest(&mode).unwrap());
    assert_ne!(callable_digest, contract_digest(&mode, function).unwrap());
    let mut range = zero;
    let TypeDeclarationKind::Struct { fields } = &mut range
        .types
        .iter_mut()
        .find(|d| matches!(d.body, TypeDeclarationKind::Struct { .. }))
        .unwrap()
        .body
    else {
        unreachable!()
    };
    fields[0].numeric.as_mut().unwrap().constraints = ScalarConstraints::Number {
        min: Some(0.0),
        max: Some(1.0),
    };
    assert_ne!(type_digest, library_type_contract_digest(&range).unwrap());
    assert_ne!(callable_digest, contract_digest(&range, function).unwrap());
}
