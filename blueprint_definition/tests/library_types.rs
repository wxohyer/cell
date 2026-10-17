#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
use blueprint_definition::{function_library::*, *};
use cell_id::{IdGenerator, IdGeneratorExt, NamespacedIdGenerator, SequenceIdGenerator};
fn fixture() -> (BlueprintDefinition, LibraryImportId, TypeId, TypeId, TypeId) {
    let mut ids = SequenceIdGenerator::new(840_000);
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    let record = derive_type_id(library.namespace, "measurement").unwrap();
    let list = derive_type_id(library.namespace, "measurements").unwrap();
    let tag = derive_type_id(library.namespace, "state").unwrap();
    library.types = vec![
        TypeDeclaration {
            id: record,
            name: "Measurement".into(),
            body: TypeDeclarationKind::Struct {
                fields: vec![StructFieldDeclaration {
                    numeric: None,
                    id: derive_type_field_id(library.namespace, "measurement", "amount").unwrap(),
                    name: "amount".into(),
                    data_type: PinType::Number,
                }],
            },
        },
        TypeDeclaration {
            id: list,
            name: "Measurements".into(),
            body: TypeDeclarationKind::Array {
                element_numeric: None,
                element: PinType::NamedType(record),
                max_items: 4,
            },
        },
        TypeDeclaration {
            id: tag,
            name: "State".into(),
            body: TypeDeclarationKind::Enum {
                variants: vec![EnumVariantDeclaration {
                    id: derive_type_variant_id(library.namespace, "state", "ready").unwrap(),
                    name: "Ready".into(),
                }],
            },
        },
    ];
    library.functions[0].inputs.truncate(1);
    library.functions[0].inputs[0].value_type = ScalarType::Named(record);
    library.functions[0].inputs[0].default = None;
    library.functions[0].inputs[0].constraints = ScalarConstraints::None;
    library.functions[0].outputs[0].value_type = ScalarType::Named(record);
    library.functions[0].outputs[0].constraints = ScalarConstraints::None;
    // Pure author shape gate. The real compiler must later verify this digest against an authorized implementation.
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: library.identity(),
            function_id: "lerp".into(),
            contract_version: "1.0.0".into(),
            contract_digest: format!("sha256:{}", "a".repeat(64)),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "library-type-author-test-1".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
    };
    let import = ids.generate();
    let mut definition = BlueprintDefinition::new(ids.generate());
    definition.library_imports.push(LibraryImport {
        reference_owner: None,
        id: import,
        library,
        callables: vec![reference],
        package_source: None,
    });
    (definition, import, record, list, tag)
}
fn signature(mut import: LibraryImport, ty: TypeId) -> PublicInterfaceSignature {
    let mut ids = SequenceIdGenerator::new(845_000);
    let qualified = QualifiedInterface {
        project: ids.next_raw(),
        owner_asset: ids.next_raw(),
        definition: ids.generate(),
        export: ids.generate(),
    };
    import.reference_owner = Some(DeclarationSource {
        project: qualified.project,
        asset: qualified.owner_asset,
        definition: qualified.definition,
        pinned_revision: None,
    });
    PublicInterfaceSignature {
        required_library_types: vec![import.clone()],
        required_types: vec![],
        required_import_types: vec![],
        declaration_source: None,
        qualified,
        kind: InterfaceKind::Function,
        inputs: vec![],
        outputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "result".into(),
            data_type: PinType::LibraryType {
                import: import.id,
                type_id: ty,
            },
        }],
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn named_library_wire_is_single_strict_type_and_empty_metadata_preserves_old_bytes() {
    let (def, _, record, _, _) = fixture();
    def.library_imports[0]
        .library
        .validate(Default::default())
        .unwrap();
    let encoded = serde_json::to_value(ScalarType::Named(record)).unwrap();
    assert_eq!(
        encoded,
        serde_json::json!({"kind":"named","type_id":record})
    );
    assert_eq!(
        serde_json::from_value::<ScalarType>(encoded.clone()).unwrap(),
        ScalarType::Named(record)
    );
    for invalid in [
        serde_json::json!({"kind":"named"}),
        serde_json::json!({"kind":"number","type_id":record}),
        serde_json::json!({"kind":"named","type_id":record,"extra":true}),
        serde_json::json!(["named", record]),
        serde_json::Value::Null,
    ] {
        assert!(serde_json::from_value::<ScalarType>(invalid).is_err());
    }
    let duplicate = format!(r#"{{"kind":"named","type_id":"{record}","type_id":"{record}"}}"#);
    assert!(serde_json::from_str::<ScalarType>(&duplicate).is_err());
    let old: LibrarySpec = serde_json::from_str(include_str!(
        "../fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    assert!(old.types.is_empty());
    assert!(serde_json::to_value(&old).unwrap().get("types").is_none());
    for (kind, ty) in [
        ("number32", ScalarType::Number32),
        ("number", ScalarType::Number),
        ("bytes", ScalarType::Bytes),
    ] {
        assert_eq!(serde_json::to_string(&ty).unwrap(), format!("\"{kind}\""));
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn named_scalar_mismatches_and_legacy_profiles_are_rejected_while_typed_parameters_are_supported() {
    let (def, _, record, _, _) = fixture();
    let library = &def.library_imports[0].library;
    for value in [
        ScalarValue::Boolean(false),
        ScalarValue::Integer(0),
        ScalarValue::Number(0.0),
        ScalarValue::String("{}".into()),
    ] {
        assert!(value.normalized_for(ScalarType::Named(record)).is_err());
        let mut bad = library.clone();
        bad.functions[0].inputs[0].default = Some(value.into());
        assert!(bad.validate(Default::default()).is_err());
    }
    let mut bad = library.clone();
    bad.functions[0].parameters.push(CallableParameterSpec {
        key: "compound".into(),
        name: "Compound".into(),
        value_type: ScalarType::Named(record),
        default: None,
        constraints: ScalarConstraints::None,
    });
    bad.validate(Default::default()).unwrap();
    assert!(
        ScalarConstraints::String { max_bytes: 8 }
            .validate_for(ScalarType::Named(record))
            .is_err()
    );
    for profile in [SCALAR_WASM_PROFILE, BUFFER_WASM_PROFILE] {
        let mut imported = def.library_imports[0].clone();
        imported.package_source = Some(LibraryPackageSource {
            project: library.namespace,
            asset: library.namespace,
            revision: library.namespace,
        });
        imported.library.functions[0].call_kind = CallableKind::Task;
        imported.callables[0].implementation = ImplementationRef::Wasm {
            package_digest: format!("sha256:{}", "b".repeat(64)),
            module_digest: format!("sha256:{}", "c".repeat(64)),
            entry_key: 0,
            abi_version: 1,
            profile: profile.into(),
        };
        assert!(imported.validate(Default::default()).is_err());
    }
    assert!(library_scalar_pin_type(ScalarType::Named(record)).is_err());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn library_type_tables_are_pure_closed_finite_and_external_struct_sequences_are_rejected() {
    let (def, _, record, _, _) = fixture();
    for leaf in [
        PinType::Bytes,
        PinType::Flow,
        PinType::Any,
        PinType::Object,
        PinType::Handle,
        PinType::Resource,
        PinType::ImportedType {
            import: ImportId::from_raw(*record.as_raw()),
            type_id: record,
        },
        PinType::LibraryType {
            import: LibraryImportId::from_raw(*record.as_raw()),
            type_id: record,
        },
    ] {
        let mut bad = def.library_imports[0].library.clone();
        let TypeDeclarationKind::Struct { fields } = &mut bad.types[0].body else {
            panic!()
        };
        fields[0].data_type = leaf;
        assert!(bad.validate(Default::default()).is_err(), "{leaf:?}");
    }
    let mut recursive = def.library_imports[0].library.clone();
    let TypeDeclarationKind::Struct { fields } = &mut recursive.types[0].body else {
        panic!()
    };
    fields[0].data_type = PinType::NamedType(record);
    assert!(recursive.validate(Default::default()).is_err());
    let mut missing = def.library_imports[0].library.clone();
    missing.types.clear();
    assert!(missing.validate(Default::default()).is_err());
    assert!(
        serde_json::from_value::<TypeDeclaration>(
            serde_json::json!([record,"Fake",{"kind":"struct","fields":[]}])
        )
        .is_err()
    );
    let schema: serde_json::Value = serde_json::from_str(include_str!(
        "../../docs/architecture/schemas/blueprint-function-library-v1.schema.json"
    ))
    .unwrap();
    assert_eq!(schema["properties"]["types"]["maxItems"], 64);
    assert_eq!(
        schema["$defs"]["field"]["properties"]["value_type"]["oneOf"][1]["properties"]["kind"]["const"],
        "named"
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn public_library_addresses_are_exact_and_never_use_definition_id_discovery() {
    let (def, import, record, _, _) = fixture();
    let mut sig = signature(def.library_imports[0].clone(), record);
    sig.validate().unwrap();
    assert!(sig.unique_definition_type_address(record).is_err());
    let contract = sig
        .type_contract(PublicTypeAddress::Library {
            import,
            type_id: record,
        })
        .unwrap();
    let PublicTypeContract::Library { import: actual } = contract else {
        panic!()
    };
    assert_eq!(actual.id, import);
    let mut wrong = SequenceIdGenerator::new(850_000);
    assert!(
        sig.type_contract(PublicTypeAddress::Library {
            import: wrong.generate(),
            type_id: record
        })
        .is_err()
    );
    let second = LibraryImportId::from_raw(wrong.next_raw());
    let mut other = sig.required_library_types[0].clone();
    other.id = second;
    other.library.id = "org.other.math".into();
    other.library.namespace = wrong.next_raw();
    other.callables[0].identity.library = other.library.identity();
    sig.required_library_types.push(other.clone());
    sig.outputs.push(PortDeclaration {
        id: wrong.generate(),
        name: "other".into(),
        data_type: PinType::LibraryType {
            import: second,
            type_id: record,
        },
    });
    sig.validate().unwrap();
    let PublicTypeContract::Library { import: actual } = sig
        .type_contract(PublicTypeAddress::Library {
            import: second,
            type_id: record,
        })
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(actual.library.id, other.library.id);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn library_children_and_author_values_reopen_and_copy_preserve_external_member_identity() {
    let (mut def, import, record, list, tag) = fixture();
    let mut ids = SequenceIdGenerator::new(855_000);
    let field = match &def.library_imports[0].library.types[0].body {
        TypeDeclarationKind::Struct { fields } => fields[0].id,
        _ => panic!(),
    };
    let ty = PinType::LibraryType {
        import,
        type_id: record,
    };
    let value = AuthorValue::Struct {
        ty,
        fields: [(field, AuthorValue::Number(0.3))].into(),
    };
    def.variables.push(VariableDeclaration {
        id: ids.generate(),
        name: "measurement".into(),
        data_type: ty,
        default: value.clone(),
    });
    def.validate(Default::default()).unwrap();
    assert_eq!(
        qualify_child(
            PinType::NamedType(record),
            PinType::LibraryType {
                import,
                type_id: list
            }
        ),
        ty
    );
    let variant = match &def.library_imports[0].library.types[2].body {
        TypeDeclarationKind::Enum { variants } => variants[0].id,
        _ => panic!(),
    };
    def.validate_author_value(
        &AuthorValue::Enum {
            ty: PinType::LibraryType {
                import,
                type_id: tag,
            },
            variant,
        },
        PinType::LibraryType {
            import,
            type_id: tag,
        },
        Default::default(),
    )
    .unwrap();
    let bytes = serde_json::to_vec(&def).unwrap();
    let reopened: BlueprintDefinition = serde_json::from_slice(&bytes).unwrap();
    reopened.validate(Default::default()).unwrap();
    assert_eq!(def, reopened);
    let owner = ids.next_raw();
    let map = BehaviorIdentityMap::for_namespace(owner, &def).unwrap();
    let embedded = EmbeddedBehavior {
        definition: def,
        slot: BehaviorSlot::<String, String>::default(),
    };
    let embedded = map.apply(&embedded).unwrap();
    let new_import = embedded.definition.library_imports[0].id;
    assert_ne!(new_import, import);
    assert_eq!(
        embedded.definition.library_imports[0].library.types[0].id,
        record
    );
    let AuthorValue::Struct { ty, fields } = &embedded.definition.variables[0].default else {
        panic!()
    };
    assert_eq!(
        *ty,
        PinType::LibraryType {
            import: new_import,
            type_id: record
        }
    );
    assert!(fields.contains_key(&field));
    embedded.definition.validate(Default::default()).unwrap();
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn library_call_pins_and_owner_connection_rule_use_full_source_not_shape_or_any() {
    let (mut def, import, record, _, _) = fixture();
    let mut ids = SequenceIdGenerator::new(860_000);
    let graph = ids.generate();
    let mut call = NodeData::new(ids.generate(), NodeTemplate::LibraryCall);
    call.property = NodeProperty::LibraryCall(LibraryCallProperty {
        import: Some(import),
        function_id: "lerp".into(),
        ..Default::default()
    });
    let pins = node_signature(&def, graph, &call, &[]).unwrap();
    assert!(pins.iter().all(|p| p.data_type
        == PinType::LibraryType {
            import,
            type_id: record
        }));
    let public_id = ids.generate();
    let binding = ids.generate();
    def.bindings.push(BindingDeclaration {
        id: binding,
        name: "provider".into(),
        kind: BindingKind::Resource,
    });
    def.imports.push(InterfaceImport {
        id: public_id,
        name: "provider".into(),
        binding,
        signature: signature(def.library_imports[0].clone(), record),
    });
    let a = PinType::LibraryType {
        import,
        type_id: record,
    };
    let b = PinType::ImportedLibraryType {
        import: public_id,
        library: import,
        type_id: record,
    };
    assert!(def.pin_types_compatible(a, b));
    assert!(!a.accepts(PinType::Any));
    assert!(!PinType::Any.accepts(b));
    let mut alien = def.clone();
    alien.imports[0].signature.required_library_types[0].callables[0].implementation =
        ImplementationRef::Builtin {
            implementation_release: "other-publication".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        };
    assert!(!alien.pin_types_compatible(a, b));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn public_forwarding_keeps_actual_shared_reference_owner_and_copy_context() {
    let (mut def, import, record, _, _) = fixture();
    let mut ids = SequenceIdGenerator::new(865_000);
    let field = match &def.library_imports[0].library.types[0].body {
        TypeDeclarationKind::Struct { fields } => fields[0].id,
        _ => panic!(),
    };
    let variable = ids.generate();
    let ty = PinType::LibraryType {
        import,
        type_id: record,
    };
    def.variables.push(VariableDeclaration {
        id: variable,
        name: "measurement".into(),
        data_type: ty,
        default: AuthorValue::Struct {
            ty,
            fields: [(field, AuthorValue::Number(1.0))].into(),
        },
    });
    let export = ids.generate();
    def.interfaces.push(InterfaceDeclaration {
        id: export,
        name: "value".into(),
        kind: InterfaceKind::Property,
        purity: FunctionPurity::Impure,
        visibility: InterfaceVisibility::Public,
        inputs: vec![],
        outputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "value".into(),
            data_type: ty,
        }],
        graph: None,
        variable: Some(variable),
        event: None,
    });
    let qualified = QualifiedInterface {
        project: ids.next_raw(),
        owner_asset: ids.next_raw(),
        definition: def.id,
        export,
    };
    let actual = DeclarationSource {
        project: qualified.project,
        asset: ids.next_raw(),
        definition: def.id,
        pinned_revision: Some(ids.next_raw()),
    };
    assert_ne!(
        actual.asset, qualified.owner_asset,
        "shared code source and endpoint are distinct in this fixture"
    );
    assert!(
        public_interface_signature(&def, qualified).is_err(),
        "unqualified code owner cannot be guessed from endpoint"
    );
    let sig = public_interface_signature_with_source(&def, qualified, actual).unwrap();
    assert_eq!(sig.required_library_types[0].reference_owner, Some(actual));
    assert_eq!(sig.declaration_source, Some(actual));
    let outer = ids.generate();
    let binding = ids.generate();
    def.bindings.push(BindingDeclaration {
        id: binding,
        name: "actual provider".into(),
        kind: BindingKind::Resource,
    });
    def.imports.push(InterfaceImport {
        id: outer,
        name: "actual provider".into(),
        binding,
        signature: sig.clone(),
    });
    let forwarded = PinType::ImportedLibraryType {
        import: outer,
        library: import,
        type_id: record,
    };
    assert_eq!(def.type_declaration(forwarded).unwrap().id, record);
    assert_eq!(
        qualify_child(PinType::NamedType(record), forwarded),
        forwarded
    );
    let node = NodeData {
        property: NodeProperty::PublicInterface(PublicInterfaceProperty {
            import: Some(outer),
            event: None,
        }),
        ..NodeData::new(ids.generate(), NodeTemplate::GetPublicProperty)
    };
    let pins = node_signature(&def, ids.generate(), &node, &[]).unwrap();
    assert!(pins.iter().any(|pin| pin.data_type == forwarded));
    // A second exporter forwards the real upstream import without rebranding it.
    let variable2 = ids.generate();
    def.variables.push(VariableDeclaration {
        id: variable2,
        name: "forwarded".into(),
        data_type: forwarded,
        default: AuthorValue::Struct {
            ty: forwarded,
            fields: [(field, AuthorValue::Number(2.0))].into(),
        },
    });
    let export2 = ids.generate();
    def.interfaces.push(InterfaceDeclaration {
        id: export2,
        name: "forwarded".into(),
        kind: InterfaceKind::Property,
        purity: FunctionPurity::Impure,
        visibility: InterfaceVisibility::Public,
        inputs: vec![],
        outputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "value".into(),
            data_type: forwarded,
        }],
        graph: None,
        variable: Some(variable2),
        event: None,
    });
    let second = QualifiedInterface {
        export: export2,
        ..qualified
    };
    let source2 = DeclarationSource {
        asset: ids.next_raw(),
        pinned_revision: None,
        ..actual
    };
    let projected = public_interface_signature_with_source(&def, second, source2).unwrap();
    assert_eq!(projected.required_library_types[0].id, import);
    assert_eq!(
        projected.required_library_types[0].reference_owner,
        Some(actual)
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn typed_constructor_connection_uses_owned_policy_and_readonly_table_order_is_semantic() {
    let (mut def, import, record, _, _) = fixture();
    let mut ids = SequenceIdGenerator::new(870_000);
    let graph = ids.generate();
    let outer = ids.generate();
    let binding = ids.generate();
    def.bindings.push(BindingDeclaration {
        id: binding,
        name: "provider".into(),
        kind: BindingKind::Resource,
    });
    let mut sig = signature(def.library_imports[0].clone(), record);
    sig.kind = InterfaceKind::Property;
    def.imports.push(InterfaceImport {
        id: outer,
        name: "provider".into(),
        binding,
        signature: sig,
    });
    let mut public = NodeData::new(ids.generate(), NodeTemplate::GetPublicProperty);
    public.property = NodeProperty::PublicInterface(PublicInterfaceProperty {
        import: Some(outer),
        event: None,
    });
    public.dynamic_pins = node_signature(&def, graph, &public, &[]).unwrap();
    public.pins = public
        .dynamic_pins
        .iter()
        .map(|pin| {
            NamespacedIdGenerator::new(*public.id.as_raw()).derive(format!("pin/{}", pin.id))
        })
        .collect();
    let mut call = NodeData::new(ids.generate(), NodeTemplate::LibraryCall);
    call.property = NodeProperty::LibraryCall(LibraryCallProperty {
        import: Some(import),
        function_id: "lerp".into(),
        ..Default::default()
    });
    call.dynamic_pins = node_signature(&def, graph, &call, &[]).unwrap();
    call.pins = call
        .dynamic_pins
        .iter()
        .map(|pin| NamespacedIdGenerator::new(*call.id.as_raw()).derive(format!("pin/{}", pin.id)))
        .collect();
    let source = public
        .dynamic_pins
        .iter()
        .position(|pin| {
            pin.direction == PinDirection::Output
                && matches!(pin.data_type, PinType::ImportedLibraryType { .. })
        })
        .unwrap();
    let target = call
        .dynamic_pins
        .iter()
        .position(|pin| pin.direction == PinDirection::Input)
        .unwrap();
    let connection = ConnectionData {
        from_node: public.id,
        from_pin: public.pins[source],
        to_node: call.id,
        to_pin: call.pins[target],
    };
    let mut data = GraphData::default();
    data.push_node(public, [0., 0.]);
    data.push_node(call, [300., 0.]);
    data.connections.push(connection);
    def.graphs.push(GraphDefinition {
        id: graph,
        name: "library aliases".into(),
        locals: vec![],
        data,
    });
    def.validate(Default::default()).unwrap();
    def.imports[0].signature.required_library_types[0]
        .library
        .types
        .reverse();
    def.validate(Default::default()).unwrap();
    let mut changed = def.clone();
    changed.imports[0].signature.required_library_types[0]
        .library
        .types[0]
        .name
        .push_str(" changed");
    assert!(changed.validate(Default::default()).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn borrowed_string_constraints_match_owned_policy_and_declared_member_bounds_remain_finite() {
    let bound = ScalarConstraints::String { max_bytes: 3 };
    assert!(bound.validate_string_value("🙂").is_err());
    assert!(
        bound
            .validate_value(ScalarType::String, &ScalarValue::String("🙂".into()))
            .is_err()
    );
    assert!(bound.validate_string_value("abc").is_ok());
    assert!(ScalarConstraints::None.validate_string_value("abc").is_ok());
    assert!(
        ScalarConstraints::Integer {
            min: None,
            max: None
        }
        .validate_string_value("1")
        .is_err()
    );
    let (def, _, _, _, _) = fixture();
    let mut bad = def.library_imports[0].library.clone();
    let TypeDeclarationKind::Array { max_items, .. } = &mut bad.types[1].body else {
        panic!()
    };
    *max_items = 0;
    assert!(bad.validate(Default::default()).is_err());
    let TypeDeclarationKind::Array { max_items, .. } = &mut bad.types[1].body else {
        panic!()
    };
    *max_items = 4097;
    assert!(bad.validate(Default::default()).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn definition_public_addresses_keep_ambiguity_rejection_and_unknown_source_cannot_fall_back() {
    let (def, _, record, _, _) = fixture();
    let declaration = def.library_imports[0].library.types[0].clone();
    let mut ids = SequenceIdGenerator::new(875_000);
    let source = DeclarationSource {
        project: ids.next_raw(),
        asset: ids.next_raw(),
        definition: ids.generate(),
        pinned_revision: Some(ids.next_raw()),
    };
    let mut sig = PublicInterfaceSignature {
        required_library_types: vec![],
        required_import_types: vec![],
        declaration_source: Some(source),
        required_types: vec![declaration.clone()],
        qualified: QualifiedInterface {
            project: source.project,
            owner_asset: source.asset,
            definition: source.definition,
            export: ids.generate(),
        },
        kind: InterfaceKind::Function,
        inputs: vec![],
        outputs: vec![],
    };
    let address = sig.unique_definition_type_address(record).unwrap();
    assert!(
        matches!(sig.type_contract(address).unwrap(),PublicTypeContract::Definition{source:actual,..}if actual==source)
    );
    let wrong = DeclarationSource {
        asset: ids.next_raw(),
        ..source
    };
    assert!(
        sig.type_contract(PublicTypeAddress::Definition {
            source: wrong,
            type_id: record
        })
        .is_err()
    );
    sig.required_import_types.push(ImportedTypeContract {
        import: ids.generate(),
        source: wrong,
        types: vec![declaration],
    });
    assert!(sig.validate().is_err());
    assert!(sig.unique_definition_type_address(record).is_err());
    assert!(sig.type_contract(address).is_err());
}
