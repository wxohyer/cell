use blueprint_editor::*;
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDocumentIdentityMap, ProjectDomainAdapter};
use cell_semantics::*;
use std::collections::BTreeMap;
fn name(s: &str) -> SemanticName {
    s.parse().unwrap()
}
fn request(
    ids: &mut SequenceIdGenerator,
    target: SemanticRef,
    op: &str,
    args: BTreeMap<SemanticName, SemanticValue>,
    revision: u64,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: ids.generate(),
        target,
        operation: name(op),
        arguments: args,
        expected_revision: Some(revision),
        dry_run: false,
    }
}
#[test]
fn builtin_catalog_and_all_templates_have_unique_real_pin_and_kind_identities() {
    let specs = blueprint::builtin_operation_specs();
    program_compiler::host_signatures(&specs).unwrap();
    let registry = BlueprintNodeRegistry::new();
    let mut kinds = std::collections::BTreeSet::new();
    for template in NodeTemplate::ALL {
        let definition = registry.definition(template);
        assert!(kinds.insert(definition.kind.clone()), "{template:?}");
    }
}
#[test]
fn schema4_is_explicit_and_preserves_old_wire_and_stable_migration_slot() {
    let mut ids = SequenceIdGenerator::new(100_110_000);
    let asset = ids.generate();
    let old = BlueprintProjectAdapter::public_interface_authoring()
        .create_document(asset)
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&old).unwrap()["schema_version"],
        3
    );
    let adapter = BlueprintProjectAdapter::reuse_authoring();
    assert_eq!(
        adapter.create_document(asset).unwrap(),
        adapter.create_document(asset).unwrap(),
        "read-only default image must be deterministic"
    );
    let library = BlueprintLibraryProjectAdapter::new();
    assert_eq!(
        library.create_document(asset).unwrap(),
        library.create_document(asset).unwrap()
    );
    let migrated = adapter.migrate_document(asset, &old).unwrap().unwrap();
    let again = adapter.migrate_document(asset, &old).unwrap().unwrap();
    assert_eq!(migrated.bytes, again.bytes);
    let mut doc = decode_program(&migrated.bytes).unwrap();
    let local = LocalVariableDeclaration {
        id: ids.generate(),
        name: "frame count".into(),
        data_type: PinType::Integer,
        default: AuthorValue::Integer(0),
    };
    doc.attachment.inline_definition_mut().unwrap().graphs[0]
        .locals
        .push(local);
    let saved = encode_program(&doc).unwrap();
    assert_eq!(decode_program(&saved).unwrap(), doc);
    let mut legacy = decode_definition(&old).unwrap();
    legacy.behavior.definition = doc.attachment.inline_definition().unwrap().clone();
    assert!(
        encode_definition(&legacy)
            .unwrap_err()
            .message
            .contains("NeedsMigration")
    );
    assert_eq!(
        BlueprintProjectAdapter::public_interface_authoring()
            .encode_definition(&decode_definition(&old).unwrap())
            .unwrap(),
        old
    );
}
#[test]
fn lexical_author_commands_scope_refs_copy_and_reject_binding_defaults() {
    let mut ids = SequenceIdGenerator::new(100_210_000);
    let asset = ids.generate();
    let adapter = BlueprintProjectAdapter::reuse_authoring();
    let bytes = adapter.create_document(asset).unwrap();
    let doc = decode_program(&bytes).unwrap();
    let definition = doc.attachment.source.definition_id();
    let graph = doc.main_graph;
    let action = request(
        &mut ids,
        graph_semantic_ref(
            asset.into_raw(),
            GraphTarget::Definition { definition, graph },
        ),
        "behavior.local_create",
        BTreeMap::from([
            (name("behavior.name"), SemanticValue::Text("counter".into())),
            (name("behavior.type"), SemanticValue::Text("integer".into())),
            (
                name("behavior.value"),
                behavior::author_value_semantic(&AuthorValue::Integer(4)),
            ),
        ]),
        0,
    );
    let result = adapter.apply_action(asset, &bytes, 0, &action).unwrap();
    let doc = decode_program(&result.bytes).unwrap();
    let local = &doc.attachment.inline_definition().unwrap().graphs[0].locals[0];
    assert_eq!(local.default, AuthorValue::Integer(4));
    assert!(!result.diff.changes.is_empty());
    let destination = ids.generate();
    let identities = ProjectDocumentIdentityMap {
        destination_project: None,
        assets: BTreeMap::from([(asset, destination)]),
        revisions: Default::default(),
    };
    let copied = adapter
        .duplicate_document_with_identities(asset, destination, &result.bytes, &identities)
        .unwrap();
    let copied = decode_program(&copied).unwrap();
    let copied_def = copied.attachment.inline_definition().unwrap();
    assert_ne!(copied_def.graphs[0].locals[0].id, local.id);
    assert_ne!(copied.attachment.slot_id, doc.attachment.slot_id);
    let stale = request(
        &mut ids,
        local_authoring::local_ref(asset.into_raw(), definition, graph, local.id),
        "behavior.local_delete",
        BTreeMap::new(),
        1,
    );
    assert!(
        adapter
            .apply_action(destination, &encode_program(&copied).unwrap(), 1, &stale)
            .is_err()
    );
    let mut invalid = doc;
    let binding = ids.generate();
    let d = invalid.attachment.inline_definition_mut().unwrap();
    d.bindings.push(BindingDeclaration {
        id: binding,
        name: "host".into(),
        kind: BindingKind::Resource,
    });
    d.graphs[0].locals[0].data_type = PinType::Resource;
    d.graphs[0].locals[0].default = AuthorValue::Binding(binding);
    assert!(encode_program(&invalid).is_err());
}
#[test]
fn atomic_function_creation_retains_port_identity_during_rename() {
    let mut ids = SequenceIdGenerator::new(100_310_000);
    let asset = ids.generate();
    let adapter = BlueprintProjectAdapter::reuse_authoring();
    let bytes = adapter.create_document(asset).unwrap();
    let doc = decode_program(&bytes).unwrap();
    let def = doc.attachment.source.definition_id();
    let ports = SemanticValue::List(vec![SemanticValue::Object(BTreeMap::from([
        (name("behavior.name"), SemanticValue::Text("input".into())),
        (name("behavior.type"), SemanticValue::Text("integer".into())),
    ]))]);
    let action = request(
        &mut ids,
        behavior::definition_ref(asset.into_raw(), def),
        "behavior.function_create",
        BTreeMap::from([
            (name("behavior.name"), SemanticValue::Text("Counter".into())),
            (name("behavior.inputs"), ports),
        ]),
        0,
    );
    let created = adapter.apply_action(asset, &bytes, 0, &action).unwrap();
    let doc = decode_program(&created.bytes).unwrap();
    let d = doc.attachment.inline_definition().unwrap();
    let export = &d.interfaces[0];
    let graph = export.graph.unwrap();
    assert_eq!(
        d.graphs
            .iter()
            .find(|g| g.id == graph)
            .unwrap()
            .data
            .nodes
            .len(),
        2
    );
    let id = export.inputs[0].id;
    let port_ref =
        behavior::declaration_port_ref(asset.into_raw(), def, "interfaces", export.id, id);
    let ports = SemanticValue::List(vec![SemanticValue::Object(BTreeMap::from([
        (name("behavior.name"), SemanticValue::Text("renamed".into())),
        (name("behavior.type"), SemanticValue::Text("integer".into())),
        (
            name("behavior.port"),
            SemanticValue::Reference(Box::new(port_ref)),
        ),
    ]))]);
    let edit = request(
        &mut ids,
        behavior::member_ref(asset.into_raw(), def, "interfaces", export.id),
        "behavior.interface_set",
        BTreeMap::from([(name("behavior.inputs"), ports)]),
        1,
    );
    let result = adapter
        .apply_action(asset, &created.bytes, 1, &edit)
        .unwrap();
    let d = decode_program(&result.bytes).unwrap();
    let export = &d.attachment.inline_definition().unwrap().interfaces[0];
    assert_eq!(export.inputs[0].id, id);
    assert_eq!(export.inputs[0].name, "renamed");
}
#[test]
fn two_layer_imported_type_retains_real_source_and_nominal_literal_wire() {
    let mut ids = SequenceIdGenerator::new(100_410_000);
    let project = ids.next_raw();
    let c_asset = ids.next_raw();
    let b_asset = ids.next_raw();
    let a_asset = ids.next_raw();
    let c_def: DefinitionId = ids.generate();
    let b_def: DefinitionId = ids.generate();
    let a_def: DefinitionId = ids.generate();
    let ty: TypeId = ids.generate();
    let field = ids.generate();
    let export = ids.generate();
    let inner = ids.generate();
    let outer = ids.generate();
    let declaration = TypeDeclaration {
        id: ty,
        name: "Point".into(),
        body: TypeDeclarationKind::Struct {
            fields: vec![StructFieldDeclaration {
                id: field,
                name: "x".into(),
                data_type: PinType::Number,
            }],
        },
    };
    let source = DeclarationSource {
        project,
        asset: c_asset,
        definition: c_def,
        pinned_revision: None,
    };
    let raw = PublicInterfaceSignature {
        qualified: QualifiedInterface {
            project,
            owner_asset: b_asset,
            definition: b_def,
            export,
        },
        kind: InterfaceKind::Function,
        inputs: vec![],
        outputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "point".into(),
            data_type: PinType::ImportedType {
                import: inner,
                type_id: ty,
            },
        }],
        declaration_source: Some(DeclarationSource {
            project,
            asset: b_asset,
            definition: b_def,
            pinned_revision: None,
        }),
        required_types: vec![],
        required_import_types: vec![ImportedTypeContract {
            import: inner,
            source,
            types: vec![declaration.clone()],
        }],
    };
    raw.validate().unwrap();
    let decoded =
        public_interface::parse_signature_value(&public_interface::signature_value(&raw)).unwrap();
    assert_eq!(decoded, raw);
    let mut def = BlueprintDefinition::new(a_def);
    let binding = ids.generate();
    def.bindings.push(BindingDeclaration {
        id: binding,
        name: "source".into(),
        kind: BindingKind::Resource,
    });
    def.imports.push(InterfaceImport {
        id: outer,
        name: "B".into(),
        binding,
        signature: raw.clone(),
    });
    let value = AuthorValue::Struct {
        ty: PinType::ImportedType {
            import: outer,
            type_id: ty,
        },
        fields: BTreeMap::from([(field, AuthorValue::Number(3.))]),
    };
    def.validate_author_value(
        &value,
        PinType::ImportedType {
            import: outer,
            type_id: ty,
        },
        Default::default(),
    )
    .unwrap();
    assert_eq!(
        behavior::parse_author_value(&behavior::author_value_semantic(&value)).unwrap(),
        value
    );
    let frozen = |asset, definition| blueprint::DefinitionSourceKey {
        resource: blueprint::FrozenResourceRef {
            project,
            resource: asset,
            kind: ResourceKind::BlueprintLibrary,
            version: blueprint::ResourceVersion::Author {
                project_revision: 1,
                document_revision: 0,
                fingerprint: [1; 32],
            },
        },
        definition,
    };
    let c_source = frozen(c_asset, c_def);
    let b_source = frozen(b_asset, b_def);
    let compiled = blueprint::CompiledPublicSignature {
        declaration: raw,
        definition_source: b_source,
        inputs: vec![],
        outputs: vec![blueprint::EntryPort {
            id: decoded.outputs[0].id,
            name: "point".into(),
            ty: blueprint::ValueType::Typed(blueprint::TypeKey {
                source: c_source,
                id: ty,
            }),
        }],
        type_sources: BTreeMap::from([(inner, c_source)]),
    };
    let ty_resolved = typed_compiler::resolve_author_type(
        frozen(a_asset, a_def),
        &BTreeMap::from([(outer, compiled)]),
        PinType::ImportedType {
            import: outer,
            type_id: ty,
        },
    )
    .unwrap();
    assert_eq!(
        ty_resolved,
        blueprint::ValueType::Typed(blueprint::TypeKey {
            source: c_source,
            id: ty
        })
    );
    let mut bad = decoded;
    bad.required_import_types.push(ImportedTypeContract {
        import: ids.generate(),
        source: DeclarationSource {
            asset: ids.next_raw(),
            ..source
        },
        types: vec![declaration],
    });
    assert!(
        bad.validate()
            .unwrap_err()
            .to_string()
            .contains("Ambiguous")
    );
}
