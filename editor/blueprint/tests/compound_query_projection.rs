//! A real full author query must project typed FieldId map keys without panicking.
//! These retained descriptors exercise query authority, not guest installation.
#[path = "support/format_environment.rs"]
mod format_environment;
use blueprint_definition::{function_library::*, *};
use blueprint_editor::{function_library, public_interface, *};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;
use cell_semantics::{SemanticName, SemanticSnapshot, SemanticValue};
use std::{collections::BTreeMap, sync::Arc};

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

fn name(value: &str) -> SemanticName {
    value.parse().unwrap()
}
fn namespace() -> cell_id::CellId {
    "6ffb4604-f5bd-4f09-8c47-d77c27a1dba1".parse().unwrap()
}
fn tid(key: &str) -> TypeId {
    derive_type_id(namespace(), key).unwrap()
}
fn fid(key: &str) -> FieldId {
    derive_type_field_id(namespace(), "record", key).unwrap()
}
fn variant(key: &str) -> VariantId {
    derive_type_variant_id(namespace(), "mode", key).unwrap()
}
fn record(count: i64, caption: &str, selected: &str) -> AuthorValue {
    AuthorValue::Struct {
        ty: PinType::NamedType(tid("record")),
        fields: BTreeMap::from([
            (fid("count"), AuthorValue::Integer(count)),
            (fid("gain"), AuthorValue::Number(0.25)),
            (fid("caption"), AuthorValue::String(caption.into())),
            (
                fid("mode"),
                AuthorValue::Enum {
                    ty: PinType::NamedType(tid("mode")),
                    variant: variant(selected),
                },
            ),
        ]),
    }
}
fn library() -> LibrarySpec {
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    library.id = "org.cell.compound-query".into();
    library.namespace = namespace();
    library.types = vec![
        TypeDeclaration {
            id: tid("record"),
            name: "Record".into(),
            body: TypeDeclarationKind::Struct {
                fields: vec![
                    StructFieldDeclaration {
                        id: fid("count"),
                        name: "count".into(),
                        data_type: PinType::Integer,
                        numeric: None,
                    },
                    StructFieldDeclaration {
                        id: fid("gain"),
                        name: "gain".into(),
                        data_type: PinType::Number,
                        numeric: Some(NumericContract {
                            value_type: ScalarType::Number32,
                            constraints: ScalarConstraints::Number {
                                min: Some(0.),
                                max: Some(1.),
                            },
                        }),
                    },
                    StructFieldDeclaration {
                        id: fid("caption"),
                        name: "caption".into(),
                        data_type: PinType::String,
                        numeric: None,
                    },
                    StructFieldDeclaration {
                        id: fid("mode"),
                        name: "mode".into(),
                        data_type: PinType::NamedType(tid("mode")),
                        numeric: None,
                    },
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
        TypeDeclaration {
            id: tid("mode"),
            name: "Mode".into(),
            body: TypeDeclarationKind::Enum {
                variants: ["ready", "done"]
                    .into_iter()
                    .map(|key| EnumVariantDeclaration {
                        id: variant(key),
                        name: key.into(),
                    })
                    .collect(),
            },
        },
    ];
    let callable = &mut library.functions[0];
    callable.id = "probe".into();
    callable.inputs = vec![CallablePortSpec {
        key: "rows".into(),
        name: "rows".into(),
        value_type: ScalarType::Named(tid("rows")),
        default: Some(AuthorValue::Array {
            ty: PinType::NamedType(tid("rows")),
            items: vec![record(i64::MAX, "合同默认 汉字🦀", "ready")],
        }),
        constraints: ScalarConstraints::None,
    }];
    callable.parameters = vec![CallableParameterSpec {
        key: "settings".into(),
        name: "settings".into(),
        value_type: ScalarType::Named(tid("record")),
        default: Some(record(9_007_199_254_740_993, "参数默认", "done")),
        constraints: ScalarConstraints::None,
    }];
    callable.outputs = vec![];
    library.validate(Default::default()).unwrap();
    library
}

fn qualify(value: &mut AuthorValue, import: LibraryImportId) {
    match value {
        AuthorValue::Struct { ty, fields } => {
            if let PinType::NamedType(type_id) = *ty {
                *ty = PinType::LibraryType { import, type_id };
            }
            for value in fields.values_mut() {
                qualify(value, import);
            }
        }
        AuthorValue::Array { ty, items } => {
            if let PinType::NamedType(type_id) = *ty {
                *ty = PinType::LibraryType { import, type_id };
            }
            for value in items {
                qualify(value, import);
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

struct Fixture {
    project: db::ProjectId,
    asset: db::AssetId,
    document: BlueprintProgramDocument,
    bytes: Vec<u8>,
    node: NodeId,
    import: LibraryImportId,
    export: ExportId,
    parameter: FieldId,
    expected_override: AuthorValue,
    library: LibrarySpec,
}

impl Fixture {
    fn new(seed: u128, caption: &str) -> Self {
        let mut ids = SequenceIdGenerator::new(seed);
        let project = ids.generate();
        let asset = ids.generate();
        let adapter = format_environment::prepared_adapter();
        let mut document = decode_program(&adapter.create_document(asset).unwrap()).unwrap();
        let mut definition = document.attachment.inline_definition().unwrap().clone();
        let library = library();
        let reference = ExactCallableRef {
            identity: CallableIdentity {
                library: library.identity(),
                function_id: "probe".into(),
                contract_version: library.functions[0].version.clone(),
                contract_digest: cell_blueprint_function::contract_digest(&library, "probe")
                    .unwrap(),
            },
            implementation: ImplementationRef::Builtin {
                implementation_release: "query-metadata-only".into(),
                targets: vec![LibraryTarget::Native, LibraryTarget::Web],
            },
        };
        let node = function_library::create_call(
            &mut definition,
            document.main_graph,
            function_library::LibraryCatalogEntry {
                library: Arc::new(library.clone()),
                reference,
                package_source: None,
            },
            [10., 10.],
        )
        .unwrap();
        let import = definition.library_imports[0].id;
        let parameter = derive_parameter_id(namespace(), "probe", "settings").unwrap();
        let mut expected_override = record(i64::MIN, caption, "done");
        qualify(&mut expected_override, import);
        let node_index = definition.graphs[0]
            .data
            .nodes
            .iter()
            .position(|n| n.id == node)
            .unwrap();
        let mut property = definition.graphs[0].data.nodes[node_index].property.clone();
        function_library::apply_override(
            &definition,
            &mut property,
            "blueprint.library_parameter",
            &function_library::override_value(
                parameter,
                function_library::library_author_semantic(&expected_override),
            ),
        )
        .unwrap();
        definition.graphs[0].data.nodes[node_index].property = property;
        let variable = ids.generate();
        let export = ids.generate();
        let ty = PinType::LibraryType {
            import,
            type_id: tid("record"),
        };
        definition.variables.push(VariableDeclaration {
            id: variable,
            name: "published".into(),
            data_type: ty,
            default: expected_override.clone(),
        });
        definition.interfaces.push(InterfaceDeclaration {
            id: export,
            name: "Published compound".into(),
            kind: InterfaceKind::Property,
            purity: FunctionPurity::Impure,
            visibility: InterfaceVisibility::Public,
            inputs: vec![PortDeclaration {
                id: ids.generate(),
                name: "value".into(),
                data_type: ty,
            }],
            outputs: vec![PortDeclaration {
                id: ids.generate(),
                name: "value".into(),
                data_type: ty,
            }],
            graph: None,
            variable: Some(variable),
            event: None,
        });
        definition.validate(Default::default()).unwrap();
        document.attachment = BehaviorAttachment::from_inline(
            document.attachment.slot_id,
            EmbeddedBehavior {
                definition,
                slot: document.attachment.slot.clone(),
            },
        );
        let bytes = encode_program(&document).unwrap();
        Self {
            project,
            asset,
            document,
            bytes,
            node,
            import,
            export,
            parameter,
            expected_override,
            library,
        }
    }

    fn definition(&self) -> &BlueprintDefinition {
        self.document.attachment.inline_definition().unwrap()
    }

    fn source(&self) -> DeclarationSource {
        DeclarationSource {
            project: self.project.into_raw(),
            asset: self.asset.into_raw(),
            definition: self.definition().id,
            pinned_revision: None,
        }
    }

    fn query(&self) -> SemanticSnapshot {
        // This is the real complete Adapter query used before Project filters a
        // scoped/paginated request; all descendant nodes and metadata are built.
        format_environment::prepared_adapter()
            .query_snapshot_with_project(self.project, self.asset, &self.bytes, 7)
            .unwrap()
    }

    fn signature(&self, snapshot: &SemanticSnapshot) -> (SemanticValue, PublicInterfaceSignature) {
        let reference = behavior::member_ref(
            self.asset.into_raw(),
            self.definition().id,
            "interfaces",
            self.export,
        );
        let node = snapshot
            .nodes
            .iter()
            .find(|node| node.reference == reference)
            .expect("actual public export descendant");
        let property = node
            .properties
            .get(&name("behavior.public_signature"))
            .expect("complete public signature must not be omitted");
        assert!(!property.mutable);
        assert!(!matches!(property.value, SemanticValue::Null));
        let parsed = public_interface::parse_signature_value(&property.value).unwrap();
        (property.value.clone(), parsed)
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn full_adapter_query_and_public_signature_keep_compound_field_maps_without_author_writes() {
    let fixture = Fixture::new(397_000_000, "作品覆盖 / 汉字🦀");
    let bytes_before = fixture.bytes.clone();
    let snapshot = fixture.query(); // Formerly panicked on behavior.bpfield:<uuid>.
    assert_eq!(snapshot.revision, 7);
    assert!(snapshot.next_cursor.is_none());
    let graph = GraphTarget::Definition {
        definition: fixture.definition().id,
        graph: fixture.document.main_graph,
    };
    assert!(
        snapshot
            .nodes
            .iter()
            .any(|node| node.reference == graph_semantic_ref(fixture.asset.into_raw(), graph))
    );
    let node = snapshot
        .nodes
        .iter()
        .find(|node| {
            node.reference == node_semantic_ref(fixture.asset.into_raw(), graph, fixture.node)
        })
        .expect("actual call descendant");
    let actual_call = fixture
        .definition()
        .graph(fixture.document.main_graph)
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.id == fixture.node)
        .unwrap();
    assert!(!actual_call.pins.is_empty());
    for pin in &actual_call.pins {
        assert!(snapshot.nodes.iter().any(|node| node.reference
            == pin_semantic_ref(fixture.asset.into_raw(), graph, fixture.node, *pin)));
    }
    let variable = fixture.definition().variables.last().unwrap();
    assert!(snapshot.nodes.iter().any(|node| node.reference
        == behavior::member_ref(
            fixture.asset.into_raw(),
            fixture.definition().id,
            "variables",
            variable.id,
        )));
    let SemanticValue::Text(body) = &node.properties[&name("blueprint.value")].value else {
        panic!("complete call property, not an omitted projection")
    };
    let NodeProperty::LibraryCall(property) = serde_json::from_str(body).unwrap() else {
        panic!()
    };
    assert_eq!(property.import, Some(fixture.import));
    assert_eq!(
        property.parameter_overrides[&fixture.parameter],
        fixture.expected_override
    );
    let metadata = snapshot
        .nodes
        .iter()
        .find_map(|node| node.properties.get(&name("behavior.library_types")))
        .expect("actual readonly library metadata");
    assert!(!metadata.mutable);
    let SemanticValue::List(imports) = &metadata.value else {
        panic!("metadata must fit the unchanged 16 KiB query budget")
    };
    assert_eq!(imports.len(), 1);
    let (value, actual) = fixture.signature(&snapshot);
    let expected = public_interface_signature_with_source(
        fixture.definition(),
        QualifiedInterface {
            project: fixture.project.into_raw(),
            owner_asset: fixture.asset.into_raw(),
            definition: fixture.definition().id,
            export: fixture.export,
        },
        fixture.source(),
    )
    .unwrap();
    assert_eq!(actual, expected);
    assert_eq!(actual.declaration_source, Some(fixture.source()));
    assert_eq!(actual.required_library_types.len(), 1);
    let retained = &actual.required_library_types[0];
    assert_eq!(retained.id, fixture.import);
    assert_eq!(retained.reference_owner, Some(fixture.source()));
    assert_eq!(retained.library, fixture.library);
    assert_eq!(
        public_interface::parse_signature_value(&public_interface::signature_value(&actual))
            .unwrap(),
        actual
    );
    assert_eq!(public_interface::signature_value(&actual), value);
    let dto = serde_json::to_vec(&snapshot).unwrap();
    assert_eq!(
        serde_json::from_slice::<SemanticSnapshot>(&dto).unwrap(),
        snapshot
    );
    assert_eq!(
        fixture.query(),
        snapshot,
        "repeated full query remains stable"
    );
    assert_eq!(fixture.bytes, bytes_before);
    assert_eq!(encode_program(&fixture.document).unwrap(), bytes_before);
    assert_eq!(decode_program(&bytes_before).unwrap(), fixture.document);
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn equal_typed_member_ids_from_two_actual_owners_never_merge_in_query_dtos() {
    let first = Fixture::new(397_100_000, "owner A");
    let second = Fixture::new(397_200_000, "owner B");
    assert_ne!(first.asset, second.asset);
    assert_ne!(first.project, second.project);
    assert_ne!(first.import, second.import);
    let (first_value, first_signature) = first.signature(&first.query());
    let (second_value, second_signature) = second.signature(&second.query());
    assert_eq!(
        first_signature.required_library_types[0].library.types,
        second_signature.required_library_types[0].library.types
    );
    let wire = serde_json::to_vec(&SemanticValue::List(vec![first_value, second_value])).unwrap();
    let SemanticValue::List(values) = serde_json::from_slice::<SemanticValue>(&wire).unwrap()
    else {
        panic!()
    };
    let decoded = values
        .iter()
        .map(public_interface::parse_signature_value)
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(decoded, vec![first_signature, second_signature]);
    for (signature, fixture) in decoded.iter().zip([&first, &second]) {
        assert_eq!(signature.qualified.project, fixture.project.into_raw());
        assert_eq!(signature.qualified.owner_asset, fixture.asset.into_raw());
        assert_eq!(signature.declaration_source, Some(fixture.source()));
        assert_eq!(
            signature.required_library_types[0].reference_owner,
            Some(fixture.source())
        );
        assert_eq!(
            signature.inputs[0].data_type,
            PinType::LibraryType {
                import: fixture.import,
                type_id: tid("record")
            }
        );
        let CallableParameterSpec {
            default: Some(AuthorValue::Struct { ty, fields }),
            ..
        } = &signature.required_library_types[0].library.functions[0].parameters[0]
        else {
            panic!()
        };
        assert_eq!(*ty, PinType::NamedType(tid("record")));
        assert_eq!(
            fields[&fid("count")],
            AuthorValue::Integer(9_007_199_254_740_993)
        );
        assert_eq!(
            fields[&fid("mode")],
            AuthorValue::Enum {
                ty: PinType::NamedType(tid("mode")),
                variant: variant("done")
            }
        );
    }
    assert_ne!(
        decoded[0].required_library_types[0].reference_owner,
        decoded[1].required_library_types[0].reference_owner
    );
    assert_eq!(first.bytes, encode_program(&first.document).unwrap());
    assert_eq!(second.bytes, encode_program(&second.document).unwrap());
}
