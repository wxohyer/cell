//! Library values use formal author actions and exact static catalog provenance.
use blueprint_editor::{author_commands::*, function_library::*, program_compiler::*, *};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDocumentIdentityMap, ProjectDomainAdapter};
use cell_semantics::*;
use std::{collections::BTreeMap, sync::Arc};
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

fn catalog() -> (LibraryCatalogEntry, TypeId, FieldId, TypeId) {
    let mut ids = SequenceIdGenerator::new(319_000_000);
    let point = ids.generate();
    let field = ids.generate();
    let unused = ids.generate();
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    library.types = vec![
        TypeDeclaration {
            id: point,
            name: "Point".into(),
            body: TypeDeclarationKind::Struct {
                fields: vec![StructFieldDeclaration {
                    numeric: None,
                    id: field,
                    name: "x".into(),
                    data_type: PinType::Number,
                }],
            },
        },
        TypeDeclaration {
            id: unused,
            name: "Unused".into(),
            body: TypeDeclarationKind::Array {
                element_numeric: None,
                element: PinType::Number,
                max_items: 3,
            },
        },
    ];
    let spec = &mut library.functions[0];
    spec.inputs.truncate(1);
    spec.inputs[0].value_type = ScalarType::Named(point);
    spec.inputs[0].default = None;
    spec.outputs[0].value_type = ScalarType::Named(point);
    library.validate(Default::default()).unwrap();
    let entry = LibraryCatalogEntry {
        reference: ExactCallableRef {
            identity: CallableIdentity {
                library: library.identity(),
                function_id: "lerp".into(),
                contract_version: "1.0.0".into(),
                contract_digest: cell_blueprint_function::contract_digest(&library, "lerp")
                    .unwrap(),
            },
            implementation: ImplementationRef::Builtin {
                implementation_release: "trusted-types-fixture".into(),
                targets: vec![LibraryTarget::Native, LibraryTarget::Web],
            },
        },
        package_source: None,
        library: Arc::new(library),
    };
    (entry, point, field, unused)
}
fn fresh() -> (db::AssetId, Vec<u8>) {
    let mut ids = SequenceIdGenerator::new(319_100_000);
    let asset = ids.generate();
    (
        asset,
        BlueprintProjectAdapter::new()
            .create_document(asset)
            .unwrap(),
    )
}
fn plan_request(
    asset: db::AssetId,
    bytes: &[u8],
    kind: BlueprintEditKind,
    revision: u64,
) -> SemanticActionRequest {
    let doc = decode_program(bytes).unwrap();
    let def = doc.attachment.inline_definition().unwrap();
    let plan = BlueprintAuthorPlan::from_kind_for_graph(
        asset,
        GraphTarget::Definition {
            definition: def.id,
            graph: doc.main_graph,
        },
        &BlueprintEditor::from_graph_data(def.graph(doc.main_graph).unwrap()).unwrap(),
        kind,
    )
    .unwrap()
    .unwrap();
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: plan.target,
        operation: plan.operation.parse().unwrap(),
        arguments: plan.arguments,
        expected_revision: Some(revision),
        dry_run: false,
    }
}
fn apply(
    asset: db::AssetId,
    bytes: &[u8],
    revision: u64,
    request: SemanticActionRequest,
) -> Vec<u8> {
    let prepared = BlueprintProjectAdapter::new()
        .apply_action(asset, bytes, revision, &request)
        .unwrap();
    assert!(!prepared.diff.changes.is_empty());
    prepared.bytes
}
fn authored() -> (db::AssetId, Vec<u8>, LibraryCatalogEntry, PinType, FieldId) {
    let (entry, point, field, _) = catalog();
    let (asset, bytes) = fresh();
    let request = plan_request(
        asset,
        &bytes,
        BlueprintEditKind::CreateLibraryCall {
            entry: entry.clone(),
            position: math::Vec2::ZERO,
        },
        0,
    );
    let bytes = apply(asset, &bytes, 0, request);
    let doc = decode_program(&bytes).unwrap();
    let import = doc.attachment.inline_definition().unwrap().library_imports[0].id;
    (
        asset,
        bytes,
        entry,
        PinType::LibraryType {
            import,
            type_id: point,
        },
        field,
    )
}
fn value(ty: PinType, field: FieldId) -> AuthorValue {
    AuthorValue::Struct {
        ty,
        fields: BTreeMap::from([(field, AuthorValue::Number(2.5))]),
    }
}
fn variable_request(
    asset: db::AssetId,
    bytes: &[u8],
    ty: PinType,
    field: FieldId,
    revision: u64,
    local: bool,
) -> SemanticActionRequest {
    let doc = decode_program(bytes).unwrap();
    let def = doc.attachment.inline_definition().unwrap();
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: if local {
            graph_semantic_ref(
                asset.into_raw(),
                GraphTarget::Definition {
                    definition: def.id,
                    graph: doc.main_graph,
                },
            )
        } else {
            behavior::definition_ref(asset.into_raw(), def.id)
        },
        operation: if local {
            "behavior.local_create"
        } else {
            "behavior.variable_create"
        }
        .parse()
        .unwrap(),
        arguments: BTreeMap::from([
            (
                "behavior.name".parse().unwrap(),
                SemanticValue::Text("point".into()),
            ),
            (
                "behavior.type".parse().unwrap(),
                public_interface::pin_type_semantic(ty),
            ),
            (
                "behavior.value".parse().unwrap(),
                behavior::author_value_semantic(&value(ty, field)),
            ),
        ]),
        expected_revision: Some(revision),
        dry_run: false,
    }
}
fn connect(
    asset: db::AssetId,
    bytes: &[u8],
    from: NodeId,
    from_name: &str,
    to: NodeId,
    to_name: &str,
    revision: u64,
) -> Vec<u8> {
    let doc = decode_program(bytes).unwrap();
    let def = doc.attachment.inline_definition().unwrap();
    let pin = |id, name: &str| {
        let node = def
            .graph(doc.main_graph)
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.id == id)
            .unwrap();
        (0..node.pin_count())
            .find(|i| node.pin(*i).unwrap().id.as_ref() == name)
            .map(|i| node.pins[i])
            .unwrap()
    };
    apply(
        asset,
        bytes,
        revision,
        plan_request(
            asset,
            bytes,
            BlueprintEditKind::Connect {
                from_node: from,
                from_pin: pin(from, from_name),
                to_node: to,
                to_pin: pin(to, to_name),
            },
            revision,
        ),
    )
}
fn add_constructor(
    asset: db::AssetId,
    mut bytes: Vec<u8>,
    ty: PinType,
    field: FieldId,
    revision: u64,
) -> (Vec<u8>, NodeId) {
    bytes = apply(
        asset,
        &bytes,
        revision,
        plan_request(
            asset,
            &bytes,
            BlueprintEditKind::Create {
                template: NodeTemplate::StructMake,
                position: math::Vec2::ZERO,
            },
            revision,
        ),
    );
    let constructor = decode_program(&bytes)
        .unwrap()
        .attachment
        .inline_definition()
        .unwrap()
        .graphs[0]
        .data
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::StructMake)
        .unwrap()
        .id;
    bytes = apply(
        asset,
        &bytes,
        revision + 1,
        plan_request(
            asset,
            &bytes,
            BlueprintEditKind::SetProperty {
                node: constructor,
                name: "blueprint.collection_type".into(),
                value: public_interface::pin_type_semantic(ty),
            },
            revision + 1,
        ),
    );
    bytes = apply(
        asset,
        &bytes,
        revision + 2,
        plan_request(
            asset,
            &bytes,
            BlueprintEditKind::Create {
                template: NodeTemplate::Float,
                position: math::Vec2::ZERO,
            },
            revision + 2,
        ),
    );
    let number = decode_program(&bytes)
        .unwrap()
        .attachment
        .inline_definition()
        .unwrap()
        .graphs[0]
        .data
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::Float)
        .unwrap()
        .id;
    bytes = connect(
        asset,
        &bytes,
        number,
        "value",
        constructor,
        &field.to_string(),
        revision + 3,
    );
    (bytes, constructor)
}
fn compile(
    asset: db::AssetId,
    bytes: &[u8],
    catalog: &[LibraryCatalogEntry],
) -> Result<blueprint::CompiledProgram, ProgramCompileError> {
    let doc = decode_program(bytes).unwrap();
    let def = doc.attachment.inline_definition().unwrap();
    let project = SequenceIdGenerator::new(319_200_000)
        .generate::<db::ProjectId>()
        .into_raw();
    let owner = blueprint::SourceOwner {
        project,
        resource: asset.into_raw(),
        definition: def.id,
    };
    compile_definition(CompileDefinitionInput {
        owner,
        source: blueprint::DefinitionSourceKey {
            definition: def.id,
            resource: blueprint::FrozenResourceRef {
                project,
                resource: asset.into_raw(),
                kind: ResourceKind::Blueprint,
                version: blueprint::ResourceVersion::Author {
                    project_revision: 1,
                    document_revision: 1,
                    fingerprint: [1; 32],
                },
            },
        },
        definition: def,
        required_bindings: &BTreeMap::new(),
        host_specs: &[],
        library_catalog: catalog,
        imports: &BTreeMap::new(),
        module: CompileModuleKind::Blueprint {
            main_graph: doc.main_graph,
        },
    })
}
#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn type_only_slots_and_constructor_use_verified_catalog_and_keep_external_symbols_on_copy() {
    let (asset, mut bytes, entry, ty, field) = authored();
    let call = decode_program(&bytes)
        .unwrap()
        .attachment
        .inline_definition()
        .unwrap()
        .graphs[0]
        .data
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::LibraryCall)
        .unwrap()
        .id;
    bytes = apply(
        asset,
        &bytes,
        6,
        variable_request(asset, &bytes, ty, field, 6, false),
    );
    bytes = apply(
        asset,
        &bytes,
        2,
        variable_request(asset, &bytes, ty, field, 2, true),
    );
    let (constructed, _) = add_constructor(asset, bytes, ty, field, 3);
    bytes = constructed;
    bytes = apply(
        asset,
        &bytes,
        7,
        plan_request(asset, &bytes, BlueprintEditKind::Delete { node: call }, 7),
    );
    let doc = decode_program(&bytes).unwrap();
    let def = doc.attachment.inline_definition().unwrap();
    let selected: Vec<_> = def.graphs[0]
        .data
        .nodes
        .iter()
        .filter(|n| matches!(n.template, NodeTemplate::StructMake | NodeTemplate::Float))
        .map(|n| n.id)
        .collect();
    let payload = copy_blueprint_fragment_for_definition(def, doc.main_graph, &selected).unwrap();
    bytes = apply(
        asset,
        &bytes,
        8,
        plan_request(
            asset,
            &bytes,
            BlueprintEditKind::Paste {
                payload,
                offset: math::Vec2::new(10., 10.),
            },
            8,
        ),
    );
    let program = compile(asset, &bytes, &[entry.clone()]).unwrap();
    assert!(program.required_library_calls.is_empty());
    assert_eq!(
        program.types.len(),
        1,
        "unused full-contract declarations do not inflate reachable table"
    );
    assert_eq!(program.library_type_sources.len(), 1);
    assert!(
        compile(asset, &bytes, &[])
            .unwrap_err()
            .message
            .contains("trusted catalog")
    );
    let local = program
        .locals
        .values()
        .next()
        .unwrap()
        .values()
        .next()
        .unwrap();
    assert_eq!(local.default.value_type(), local.data_type);
    assert!(matches!(
        program.variables.values().next().unwrap().1,
        blueprint::Value::Struct(_)
    ));
    let destination: db::AssetId = cell_id::SystemIdGenerator.generate();
    let copied = BlueprintProjectAdapter::new()
        .duplicate_document_with_identities(
            asset,
            destination,
            &bytes,
            &ProjectDocumentIdentityMap {
                destination_project: None,
                assets: BTreeMap::from([(asset, destination)]),
                revisions: BTreeMap::new(),
            },
        )
        .unwrap();
    let def = decode_program(&copied).unwrap();
    let def = def.attachment.inline_definition().unwrap();
    let copied_ty = def.variables[0].data_type;
    assert_ne!(copied_ty, ty);
    assert_eq!(def.library_imports[0].library.types, entry.library.types);
    let AuthorValue::Struct { fields, .. } = &def.variables[0].default else {
        panic!("struct")
    };
    assert_eq!(fields.keys().copied().collect::<Vec<_>>(), [field]);
    assert!(compile(destination, &copied, &[entry]).is_ok());
}
#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn retained_types_are_not_authority_and_named_scalar_overrides_are_refused() {
    let (asset, bytes, entry, ty, field) = authored();
    let call = decode_program(&bytes)
        .unwrap()
        .attachment
        .inline_definition()
        .unwrap()
        .graphs[0]
        .data
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::LibraryCall)
        .unwrap()
        .id;
    let (bytes, constructor) = add_constructor(asset, bytes, ty, field, 1);
    let bytes = connect(
        asset,
        &bytes,
        constructor,
        "out",
        call,
        &derive_port_id(
            entry.library.namespace,
            "lerp",
            CallablePortRole::Input,
            "a",
        )
        .unwrap()
        .to_string(),
        5,
    );
    let program = compile(asset, &bytes, &[entry.clone()]).unwrap();
    assert_eq!(
        program.required_library_calls[0].type_source(),
        program.library_type_sources.values().next()
    );
    let mut impostor = entry.clone();
    Arc::make_mut(&mut impostor.library).types[0].name = "Impostor".into();
    assert!(compile(asset, &bytes, &[impostor]).is_err());
    let definition = decode_program(&bytes).unwrap();
    let definition = definition.attachment.inline_definition().unwrap();
    let retained = &definition.library_imports[0];
    assert!(resolve_library_type_source(retained, &[entry.clone(), entry.clone()]).is_err());
    let mut different = entry.clone();
    different.reference.implementation = ImplementationRef::Builtin {
        implementation_release: "different".into(),
        targets: vec![LibraryTarget::Native, LibraryTarget::Web],
    };
    assert!(resolve_library_type_source(retained, &[different]).is_err());
    let mut property = definition.graphs[0]
        .data
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::LibraryCall)
        .unwrap()
        .property
        .clone();
    let port = derive_port_id(
        entry.library.namespace,
        "lerp",
        CallablePortRole::Input,
        "a",
    )
    .unwrap();
    assert!(
        function_library::apply_override(
            definition,
            &mut property,
            "blueprint.library_input",
            &SemanticValue::Object(BTreeMap::from([
                (
                    "library.field".parse().unwrap(),
                    SemanticValue::Text(port.to_string())
                ),
                ("library.value".parse().unwrap(), SemanticValue::Number(2.5)),
            ]))
        )
        .is_err()
    );
    assert!(
        compile(
            asset,
            &apply(
                asset,
                &bytes,
                6,
                variable_request(asset, &bytes, ty, field, 6, false)
            ),
            &[entry]
        )
        .is_ok()
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn public_forwarded_library_copy_uses_actual_reference_owner_and_roundtrips_full_contract() {
    let (_, bytes, entry, ty, _) = authored();
    let doc = decode_program(&bytes).unwrap();
    let mut retained = doc.attachment.inline_definition().unwrap().library_imports[0].clone();
    let PinType::LibraryType { import, type_id } = ty else {
        unreachable!()
    };
    let mut ids = SequenceIdGenerator::new(319_300_000);
    let project: db::ProjectId = ids.generate();
    let endpoint: db::AssetId = ids.generate();
    let actual_owner: db::AssetId = ids.generate();
    let endpoint_def = ids.generate();
    let actual_def = ids.generate();
    retained.reference_owner = Some(DeclarationSource {
        project: project.into_raw(),
        asset: actual_owner.into_raw(),
        definition: actual_def,
        pinned_revision: None,
    });
    let signature = PublicInterfaceSignature {
        qualified: QualifiedInterface {
            project: project.into_raw(),
            owner_asset: endpoint.into_raw(),
            definition: endpoint_def,
            export: ids.generate(),
        },
        kind: InterfaceKind::Function,
        inputs: vec![],
        outputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "point".into(),
            data_type: ty,
        }],
        declaration_source: Some(DeclarationSource {
            project: project.into_raw(),
            asset: endpoint.into_raw(),
            definition: endpoint_def,
            pinned_revision: None,
        }),
        required_types: vec![],
        required_import_types: vec![],
        required_library_types: vec![retained],
    };
    signature.validate().unwrap();
    assert_eq!(
        public_interface::parse_signature_value(&public_interface::signature_value(&signature))
            .unwrap(),
        signature
    );
    let copied_owner: db::AssetId = ids.generate();
    let copied_endpoint: db::AssetId = ids.generate();
    let identities = ProjectDocumentIdentityMap {
        destination_project: None,
        assets: BTreeMap::from([(actual_owner, copied_owner), (endpoint, copied_endpoint)]),
        revisions: BTreeMap::new(),
    };
    let mut copied = signature.clone();
    public_interface::remap_public_signature(&mut copied, &identities).unwrap();
    let expected = blueprint_definition::copied_behavior_identity(
        copied_owner.into_raw(),
        "library_import",
        import,
    );
    assert_eq!(copied.required_library_types[0].id, expected);
    assert_eq!(
        copied.outputs[0].data_type,
        PinType::LibraryType {
            import: expected,
            type_id
        }
    );
    assert_eq!(copied.required_library_types[0].library, *entry.library);
    assert_eq!(
        copied.required_library_types[0]
            .reference_owner
            .unwrap()
            .asset,
        copied_owner.into_raw()
    );
    copied.validate().unwrap();
    let mut literal = value(ty, catalog().2);
    public_interface::remap_public_value(
        &mut literal,
        &signature,
        &ProjectDocumentIdentityMap {
            assets: BTreeMap::from([(actual_owner, copied_owner)]),
            ..identities.clone()
        },
    )
    .unwrap();
    assert_eq!(
        literal.data_type(),
        Some(PinType::LibraryType {
            import: expected,
            type_id
        })
    );
    let mut unsupported = signature.clone();
    unsupported.required_library_types[0].reference_owner = None;
    assert!(public_interface::remap_public_signature(&mut unsupported, &identities).is_err());
    // Copying only the real owner still rewrites its library address, even when
    // the forwarding endpoint remains in the same project and is not copied.
    let mut copied = signature.clone();
    public_interface::remap_public_signature(
        &mut copied,
        &ProjectDocumentIdentityMap {
            assets: BTreeMap::from([(actual_owner, copied_owner)]),
            ..identities
        },
    )
    .unwrap();
    assert_eq!(
        copied.outputs[0].data_type,
        PinType::LibraryType {
            import: expected,
            type_id
        }
    );
}

#[cfg(feature = "memory-first-authoring")]
mod session {
    use super::*;
    use cell_permission::{Effect, PolicyRule, PrincipalContext, ScopePath, SubjectSelector};
    use cell_project::*;
    use cell_storage::MemoryStorage;
    type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;
    async fn accept(
        session: &mut Session,
        principal: &PrincipalContext,
        ids: &mut SequenceIdGenerator,
        command: ProjectCommand,
    ) {
        let request = ProjectCommandRequest {
            command_id: ids.generate(),
            expected_revision: session.revision(),
            principal: principal.clone(),
            label: "库类型正式作者回归".into(),
            merge_key: None,
            dry_run: false,
            command,
        };
        let result = session
            .accept_in_session(&ProjectSessionEditRequest {
                command: request,
                expected: session.edit_cursor(),
            })
            .await;
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            result.diagnostics
        );
    }
    async fn save_reopen() {
        let mut ids = SequenceIdGenerator::new(319_500_000);
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = db::ResourceCatalog::new(project, "Typed library commands");
        let scope = "project"
            .parse::<ScopePath>()
            .unwrap()
            .child(project.to_string())
            .unwrap();
        for capability in [
            "asset.view",
            "project.resource.create",
            "project.domain.edit",
            "project.domain.commit",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    scope.clone(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let mut session = Session::create(
            MemoryStorage::default(),
            ProjectResourceState::new(catalog, Default::default()).unwrap(),
            ProjectAccessMode::Writable,
            ids.clone(),
            Default::default(),
        )
        .await
        .unwrap();
        session
            .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
            .unwrap();
        accept(
            &mut session,
            &principal,
            &mut ids,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: "LibraryValues.bp".into(),
                kind: db::AssetKind::Blueprint,
            },
        )
        .await;
        let asset = *session.state().catalog.assets.keys().next().unwrap();
        let (entry, point, field, _) = super::catalog();
        let copy = session
            .read_domain_document(&principal, asset)
            .await
            .unwrap();
        let request = plan_request(
            asset,
            &copy.bytes,
            BlueprintEditKind::CreateLibraryCall {
                entry: entry.clone(),
                position: math::Vec2::ZERO,
            },
            copy.revision,
        );
        accept(
            &mut session,
            &principal,
            &mut ids,
            ProjectCommand::ApplySemanticAction { asset, request },
        )
        .await;
        let copy = session
            .read_domain_document(&principal, asset)
            .await
            .unwrap();
        let doc = decode_program(&copy.bytes).unwrap();
        let def = doc.attachment.inline_definition().unwrap();
        let ty = PinType::LibraryType {
            import: def.library_imports[0].id,
            type_id: point,
        };
        let call = def.graphs[0]
            .data
            .nodes
            .iter()
            .find(|n| n.template == NodeTemplate::LibraryCall)
            .unwrap()
            .id;
        for local in [false, true] {
            let copy = session
                .read_domain_document(&principal, asset)
                .await
                .unwrap();
            let request = variable_request(asset, &copy.bytes, ty, field, copy.revision, local);
            accept(
                &mut session,
                &principal,
                &mut ids,
                ProjectCommand::ApplySemanticAction { asset, request },
            )
            .await;
        }
        let copy = session
            .read_domain_document(&principal, asset)
            .await
            .unwrap();
        let request = plan_request(
            asset,
            &copy.bytes,
            BlueprintEditKind::Delete { node: call },
            copy.revision,
        );
        accept(
            &mut session,
            &principal,
            &mut ids,
            ProjectCommand::ApplySemanticAction { asset, request },
        )
        .await;
        let before = session
            .read_domain_document(&principal, asset)
            .await
            .unwrap();
        let cursor = session.edit_cursor();
        let history = session.history_state();
        let query = session
            .query_domain(&principal, &ProjectDomainQuery::new(asset))
            .await
            .unwrap();
        let metadata = query
            .snapshot
            .nodes
            .iter()
            .find_map(|n| n.properties.get(&"behavior.library_types".parse().unwrap()))
            .expect("complete readonly library type metadata");
        assert!(!metadata.mutable);
        let SemanticValue::List(libraries) = &metadata.value else {
            panic!("complete library list")
        };
        assert_eq!(libraries.len(), 1);
        assert_eq!(session.edit_cursor(), cursor);
        assert_eq!(session.history_state(), history);

        assert!(
            compile(asset, &before.bytes, &[entry.clone()])
                .unwrap()
                .required_library_calls
                .is_empty()
        );
        let save = ProjectCommandRequest {
            command_id: ids.generate(),
            expected_revision: session.revision(),
            principal: principal.clone(),
            label: "保存库类型".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::SaveAll,
        };
        let result = session
            .save_all_in_session(&save, session.edit_cursor())
            .await;
        assert_eq!(
            result.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.command.diagnostics
        );
        let mut reopened = Session::open(
            session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(319_600_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
            .unwrap();
        let after = reopened
            .read_domain_document(&principal, asset)
            .await
            .unwrap();
        assert_eq!(
            decode_program(&before.bytes).unwrap(),
            decode_program(&after.bytes).unwrap()
        );
        let restored = compile(asset, &after.bytes, &[entry]).unwrap();
        assert!(restored.required_library_calls.is_empty());
        assert_eq!(restored.types.len(), 1);
        assert_eq!(
            restored.variables.values().next().unwrap().1.value_type(),
            restored
                .locals
                .values()
                .next()
                .unwrap()
                .values()
                .next()
                .unwrap()
                .default
                .value_type()
        );
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn project_commands_keep_type_only_library_values_through_save_and_cold_reopen() {
        pollster::block_on(save_reopen());
    }
    #[cfg(target_arch = "wasm32")]
    #[wasm_bindgen_test::wasm_bindgen_test]
    async fn project_commands_keep_type_only_library_values_through_save_and_cold_reopen() {
        save_reopen().await;
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn oversized_readonly_library_metadata_is_omitted_without_truncating_author_contract() {
    let (mut entry, _, _, _) = catalog();
    let mut ids = SequenceIdGenerator::new(319_700_000);
    let TypeDeclarationKind::Struct { fields } =
        &mut Arc::make_mut(&mut entry.library).types[0].body
    else {
        unreachable!()
    };
    fields.extend((0..200).map(|index| StructFieldDeclaration {
        numeric: None,
        id: ids.generate(),
        name: format!("field_{index:03}_with_long_name"),
        data_type: PinType::Number,
    }));
    entry.reference.identity.contract_digest =
        cell_blueprint_function::contract_digest(&entry.library, "lerp").unwrap();
    let (asset, before) = fresh();
    let bytes = apply(
        asset,
        &before,
        0,
        plan_request(
            asset,
            &before,
            BlueprintEditKind::CreateLibraryCall {
                entry: entry.clone(),
                position: math::Vec2::ZERO,
            },
            0,
        ),
    );
    let document = decode_program(&bytes).unwrap();
    let mut snapshot =
        cell_semantics::SemanticSnapshot::new("blueprint.program".parse().unwrap(), 0);
    snapshot.nodes.push(cell_semantics::SemanticNode {
        reference: attachment_authoring::attachment_ref(
            asset.into_raw(),
            document.attachment.slot_id,
        ),
        kind: "behavior.attachment".parse().unwrap(),
        label: "attachment".into(),
        description: None,
        origin: None,
        state: Default::default(),
        properties: Default::default(),
        relations: vec![],
        affordances: vec![],
    });
    attachment_authoring::enrich_attachment_slot_types(
        &mut snapshot,
        asset.into_raw(),
        document.attachment.slot_id,
        document.attachment.inline_definition().unwrap(),
    );
    let metadata = &snapshot.nodes[0].properties[&"behavior.library_types".parse().unwrap()];
    assert_eq!(metadata.value, SemanticValue::Null);
    assert!(!metadata.mutable);
    assert_eq!(encode_program(&document).unwrap(), bytes);
    assert_eq!(
        document
            .attachment
            .inline_definition()
            .unwrap()
            .library_imports[0]
            .library
            .types,
        entry.library.types
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn legacy_definition_discovery_propagates_ambiguity_in_literal_and_signature_copy() {
    let (entry, ty, field, _) = catalog();
    let mut ids = SequenceIdGenerator::new(319_800_000);
    let project: db::ProjectId = ids.generate();
    let endpoint: db::AssetId = ids.generate();
    let export_def = ids.generate();
    let first_import = ids.generate();
    let second_import = ids.generate();
    let source = |asset, definition| DeclarationSource {
        project: project.into_raw(),
        asset,
        definition,
        pinned_revision: None,
    };
    let first = source(ids.generate::<db::AssetId>().into_raw(), ids.generate());
    let second = source(ids.generate::<db::AssetId>().into_raw(), ids.generate());
    let original = PublicInterfaceSignature {
        qualified: QualifiedInterface {
            project: project.into_raw(),
            owner_asset: endpoint.into_raw(),
            definition: export_def,
            export: ids.generate(),
        },
        kind: InterfaceKind::Function,
        inputs: vec![],
        outputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "ambiguous".into(),
            data_type: PinType::ImportedType {
                import: first_import,
                type_id: ty,
            },
        }],
        declaration_source: Some(source(endpoint.into_raw(), export_def)),
        required_types: vec![],
        required_library_types: vec![],
        required_import_types: vec![
            ImportedTypeContract {
                import: first_import,
                source: first,
                types: vec![entry.library.types[0].clone()],
            },
            ImportedTypeContract {
                import: second_import,
                source: second,
                types: vec![entry.library.types[0].clone()],
            },
        ],
    };
    let destination = ids.generate();
    let identities = ProjectDocumentIdentityMap {
        destination_project: None,
        assets: BTreeMap::from([(endpoint, destination)]),
        revisions: BTreeMap::new(),
    };
    let mut signature = original.clone();
    assert!(public_interface::remap_public_signature(&mut signature, &identities).is_err());
    let mut literal = value(
        PinType::ImportedType {
            import: first_import,
            type_id: ty,
        },
        field,
    );
    assert!(public_interface::remap_public_value(&mut literal, &original, &identities).is_err());
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn imported_library_constructor_roots_include_full_contract_types_beyond_public_ports() {
    let (_, bytes, entry, port_type, _) = authored();
    let mut retained = decode_program(&bytes)
        .unwrap()
        .attachment
        .inline_definition()
        .unwrap()
        .library_imports[0]
        .clone();
    let mut ids = SequenceIdGenerator::new(319_900_000);
    let project: db::ProjectId = ids.generate();
    let exporter: db::AssetId = ids.generate();
    let caller: db::AssetId = ids.generate();
    let exporter_def = ids.generate();
    let outer = ids.generate();
    let binding = ids.generate();
    let source = blueprint::DefinitionSourceKey {
        definition: exporter_def,
        resource: blueprint::FrozenResourceRef {
            project: project.into_raw(),
            resource: exporter.into_raw(),
            kind: ResourceKind::Blueprint,
            version: blueprint::ResourceVersion::Author {
                project_revision: 1,
                document_revision: 0,
                fingerprint: [2; 32],
            },
        },
    };
    retained.reference_owner = Some(DeclarationSource {
        project: project.into_raw(),
        asset: exporter.into_raw(),
        definition: exporter_def,
        pinned_revision: None,
    });
    let signature = PublicInterfaceSignature {
        qualified: QualifiedInterface {
            project: project.into_raw(),
            owner_asset: exporter.into_raw(),
            definition: exporter_def,
            export: ids.generate(),
        },
        kind: InterfaceKind::Function,
        inputs: vec![],
        outputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "point".into(),
            data_type: port_type,
        }],
        declaration_source: retained.reference_owner,
        required_types: vec![],
        required_import_types: vec![],
        required_library_types: vec![retained.clone()],
    };
    signature.validate().unwrap();
    let (library_source, _) = resolve_library_type_source(&retained, &[entry.clone()]).unwrap();
    let PinType::LibraryType { type_id: point, .. } = port_type else {
        unreachable!()
    };
    let compiled = blueprint::CompiledPublicSignature {
        declaration: signature.clone(),
        definition_source: source,
        inputs: vec![],
        outputs: vec![blueprint::EntryPort {
            id: signature.outputs[0].id,
            name: "point".into(),
            ty: blueprint::ValueType::Typed(blueprint::TypeKey {
                source: blueprint::TypeSource::Library(library_source.clone()),
                id: point,
            }),
        }],
        type_sources: BTreeMap::new(),
        library_type_sources: BTreeMap::from([(retained.id, library_source.clone())]),
    };
    let ty = PinType::ImportedLibraryType {
        import: outer,
        library: retained.id,
        type_id: catalog().3,
    };
    let mut definition = BlueprintDefinition::new(ids.generate());
    definition.bindings.push(BindingDeclaration {
        id: binding,
        name: "provider".into(),
        kind: BindingKind::Resource,
    });
    definition.imports.push(InterfaceImport {
        id: outer,
        name: "public".into(),
        binding,
        signature,
    });
    definition.variables.push(VariableDeclaration {
        id: ids.generate(),
        name: "array".into(),
        data_type: ty,
        default: AuthorValue::Array {
            ty,
            items: vec![AuthorValue::Number(2.5)],
        },
    });
    let program = compile_definition(CompileDefinitionInput {
        owner: blueprint::SourceOwner {
            project: project.into_raw(),
            resource: caller.into_raw(),
            definition: definition.id,
        },
        source: blueprint::DefinitionSourceKey {
            definition: definition.id,
            resource: blueprint::FrozenResourceRef {
                project: project.into_raw(),
                resource: caller.into_raw(),
                kind: ResourceKind::Blueprint,
                version: blueprint::ResourceVersion::Author {
                    project_revision: 1,
                    document_revision: 0,
                    fingerprint: [3; 32],
                },
            },
        },
        definition: &definition,
        required_bindings: &BTreeMap::from([(
            binding,
            blueprint::CompiledBindingRequirement::Resource {
                resource_kind: ResourceKind::Blueprint,
            },
        )]),
        host_specs: &[],
        library_catalog: &[entry],
        imports: &BTreeMap::from([(outer, compiled)]),
        module: CompileModuleKind::Utility,
    })
    .unwrap();
    assert_eq!(program.types.len(), 2);
    let value = &program.variables.values().next().unwrap().1;
    assert_eq!(
        value.value_type(),
        blueprint::ValueType::Typed(blueprint::TypeKey {
            source: blueprint::TypeSource::Library(library_source),
            id: catalog().3
        })
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn forwarded_public_property_compiles_nested_literal_only_for_its_actual_inner_import() {
    let (mut entry, record_id, amount, list_id) = catalog();
    let mut ids = SequenceIdGenerator::new(320_000_000);
    let status = ids.generate();
    let ready = ids.generate();
    let state_field = ids.generate();
    let library = Arc::make_mut(&mut entry.library);
    let TypeDeclarationKind::Struct { fields } = &mut library.types[0].body else {
        unreachable!()
    };
    fields.push(StructFieldDeclaration {
        numeric: None,
        id: state_field,
        name: "state".into(),
        data_type: PinType::NamedType(status),
    });
    library.types[1].body = TypeDeclarationKind::Array {
        element_numeric: None,
        element: PinType::NamedType(record_id),
        max_items: 3,
    };
    library.types.push(TypeDeclaration {
        id: status,
        name: "State".into(),
        body: TypeDeclarationKind::Enum {
            variants: vec![EnumVariantDeclaration {
                id: ready,
                name: "Ready".into(),
            }],
        },
    });
    entry.reference.identity.contract_digest =
        cell_blueprint_function::contract_digest(library, "lerp").unwrap();
    let project: db::ProjectId = ids.generate();
    let provider_asset: db::AssetId = ids.generate();
    let forward_asset: db::AssetId = ids.generate();
    let library_import = ids.generate();
    let outer = ids.generate();
    let binding = ids.generate();
    let mut provider = BlueprintDefinition::new(ids.generate());
    provider.library_imports.push(LibraryImport {
        reference_owner: None,
        id: library_import,
        library: entry.library.as_ref().clone(),
        callables: vec![entry.reference.clone()],
        package_source: None,
    });
    let owned = |type_id| PinType::LibraryType {
        import: library_import,
        type_id,
    };
    let variable = ids.generate();
    let provider_export = ids.generate();
    let make_value = |ty: &dyn Fn(TypeId) -> PinType| AuthorValue::Array {
        ty: ty(list_id),
        items: vec![AuthorValue::Struct {
            ty: ty(record_id),
            fields: BTreeMap::from([
                (amount, AuthorValue::Number(2.5)),
                (
                    state_field,
                    AuthorValue::Enum {
                        ty: ty(status),
                        variant: ready,
                    },
                ),
            ]),
        }],
    };
    provider.variables.push(VariableDeclaration {
        id: variable,
        name: "samples".into(),
        data_type: owned(list_id),
        default: make_value(&owned),
    });
    let interface = |id, variable, ty, input, output| InterfaceDeclaration {
        id,
        name: "Samples".into(),
        kind: InterfaceKind::Property,
        purity: FunctionPurity::Impure,
        visibility: InterfaceVisibility::Public,
        inputs: vec![PortDeclaration {
            id: input,
            name: "value".into(),
            data_type: ty,
        }],
        outputs: vec![PortDeclaration {
            id: output,
            name: "value".into(),
            data_type: ty,
        }],
        graph: None,
        variable: Some(variable),
        event: None,
    };
    provider.interfaces.push(interface(
        provider_export,
        variable,
        owned(list_id),
        ids.generate(),
        ids.generate(),
    ));
    let source = |asset: db::AssetId, definition| blueprint::DefinitionSourceKey {
        definition,
        resource: blueprint::FrozenResourceRef {
            project: project.into_raw(),
            resource: asset.into_raw(),
            kind: ResourceKind::BlueprintLibrary,
            version: blueprint::ResourceVersion::Author {
                project_revision: 1,
                document_revision: 0,
                fingerprint: [5; 32],
            },
        },
    };
    let provider_program = compile_definition(CompileDefinitionInput {
        owner: blueprint::SourceOwner {
            project: project.into_raw(),
            resource: provider_asset.into_raw(),
            definition: provider.id,
        },
        source: source(provider_asset, provider.id),
        definition: &provider,
        required_bindings: &BTreeMap::new(),
        imports: &BTreeMap::new(),
        host_specs: &[],
        library_catalog: &[entry.clone()],
        module: CompileModuleKind::Utility,
    })
    .unwrap();
    let provider_signature = provider_program.public_signatures[&provider_export].clone();
    let mut forward = BlueprintDefinition::new(ids.generate());
    forward.bindings.push(BindingDeclaration {
        id: binding,
        name: "provider".into(),
        kind: BindingKind::Resource,
    });
    forward.imports.push(InterfaceImport {
        id: outer,
        name: "provider".into(),
        binding,
        signature: provider_signature.declaration.clone(),
    });
    let imported = |type_id| PinType::ImportedLibraryType {
        import: outer,
        library: library_import,
        type_id,
    };
    let forwarded_variable = ids.generate();
    let forwarded_export = ids.generate();
    forward.variables.push(VariableDeclaration {
        id: forwarded_variable,
        name: "samples".into(),
        data_type: imported(list_id),
        default: make_value(&imported),
    });
    forward.interfaces.push(interface(
        forwarded_export,
        forwarded_variable,
        imported(list_id),
        ids.generate(),
        ids.generate(),
    ));
    let forward_program = compile_definition(CompileDefinitionInput {
        owner: blueprint::SourceOwner {
            project: project.into_raw(),
            resource: forward_asset.into_raw(),
            definition: forward.id,
        },
        source: source(forward_asset, forward.id),
        definition: &forward,
        required_bindings: &BTreeMap::from([(
            binding,
            blueprint::CompiledBindingRequirement::Resource {
                resource_kind: ResourceKind::BlueprintLibrary,
            },
        )]),
        imports: &BTreeMap::from([(outer, provider_signature)]),
        host_specs: &[],
        library_catalog: &[entry],
        module: CompileModuleKind::Utility,
    })
    .unwrap();
    let signature = &forward_program.public_signatures[&forwarded_export];
    let expected = &signature.inputs[0].ty;
    let literal = make_value(&imported);
    let result = typed_compiler::compile_public_literal(
        &forward_program.types,
        signature,
        &literal,
        expected,
    )
    .unwrap();
    assert_eq!(&result.value_type(), expected);
    assert_eq!(signature.declaration.inputs[0].data_type, imported(list_id));
    let fake_outer = ids.generate();
    let fake_library = ids.generate();
    let wrong_outer = make_value(&|type_id| PinType::ImportedLibraryType {
        import: fake_outer,
        library: library_import,
        type_id,
    });
    assert!(
        typed_compiler::compile_public_literal(
            &forward_program.types,
            signature,
            &wrong_outer,
            expected
        )
        .is_err()
    );
    let wrong_library = make_value(&|type_id| PinType::ImportedLibraryType {
        import: outer,
        library: fake_library,
        type_id,
    });
    assert!(
        typed_compiler::compile_public_literal(
            &forward_program.types,
            signature,
            &wrong_library,
            expected
        )
        .is_err()
    );
    let mut wrong_body = literal.clone();
    let AuthorValue::Array { items, .. } = &mut wrong_body else {
        unreachable!()
    };
    let AuthorValue::Struct { fields, .. } = &mut items[0] else {
        unreachable!()
    };
    fields.insert(amount, AuthorValue::Integer(2));
    assert!(
        typed_compiler::compile_public_literal(
            &forward_program.types,
            signature,
            &wrong_body,
            expected
        )
        .is_err()
    );
    let AuthorValue::Array { items, .. } = &mut wrong_body else {
        unreachable!()
    };
    let AuthorValue::Struct { fields, .. } = &mut items[0] else {
        unreachable!()
    };
    fields.insert(amount, AuthorValue::Number(2.5));
    fields.insert(
        state_field,
        AuthorValue::Enum {
            ty: imported(status),
            variant: ids.generate(),
        },
    );
    assert!(
        typed_compiler::compile_public_literal(
            &forward_program.types,
            signature,
            &wrong_body,
            expected
        )
        .is_err()
    );
}
#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn numeric_library_values_are_normalized_by_formal_variable_local_and_slot_commands() {
    let (mut entry, point, field, _) = catalog();
    let library = Arc::make_mut(&mut entry.library);
    let TypeDeclarationKind::Struct { fields } = &mut library.types[0].body else {
        unreachable!()
    };
    fields[0].numeric = Some(NumericContract {
        value_type: ScalarType::Number32,
        constraints: ScalarConstraints::Number {
            min: Some(0.0),
            max: Some(1.0),
        },
    });
    entry.reference.identity.contract_digest =
        cell_blueprint_function::contract_digest(&entry.library, "lerp").unwrap();
    let (asset, bytes) = fresh();
    let request = plan_request(
        asset,
        &bytes,
        BlueprintEditKind::CreateLibraryCall {
            entry,
            position: math::Vec2::ZERO,
        },
        0,
    );
    let bytes = apply(asset, &bytes, 0, request);
    let doc = decode_program(&bytes).unwrap();
    let def = doc.attachment.inline_definition().unwrap();
    let ty = PinType::LibraryType {
        import: def.library_imports[0].id,
        type_id: point,
    };
    let author = |v| AuthorValue::Struct {
        ty,
        fields: BTreeMap::from([(field, AuthorValue::Number(v))]),
    };
    let mut bytes = bytes;
    for (local, revision) in [(false, 1), (true, 2)] {
        let mut request = variable_request(asset, &bytes, ty, field, revision, local);
        request.arguments.insert(
            "behavior.value".parse().unwrap(),
            behavior::author_value_semantic(&author(0.1)),
        );
        bytes = apply(asset, &bytes, revision, request);
        let doc = decode_program(&bytes).unwrap();
        let def = doc.attachment.inline_definition().unwrap();
        let default = if local {
            &def.graphs
                .iter()
                .find(|g| g.id == doc.main_graph)
                .unwrap()
                .locals[0]
                .default
        } else {
            &def.variables[0].default
        };
        assert_eq!(default, &author(f64::from(0.1f32)));
    }
    let doc = decode_program(&bytes).unwrap();
    let def = doc.attachment.inline_definition().unwrap();
    let request = SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: behavior::member_ref(asset.into_raw(), def.id, "variables", def.variables[0].id),
        operation: "behavior.slot_initial_set".parse().unwrap(),
        arguments: BTreeMap::from([(
            "behavior.value".parse().unwrap(),
            behavior::author_value_semantic(&author(-0.0)),
        )]),
        expected_revision: Some(3),
        dry_run: false,
    };
    let mut invalid = request.clone();
    invalid.arguments.insert(
        "behavior.value".parse().unwrap(),
        behavior::author_value_semantic(&author(2.0)),
    );
    assert!(
        BlueprintProjectAdapter::new()
            .apply_action(asset, &bytes, 3, &invalid)
            .is_err()
    );
    let bytes = apply(asset, &bytes, 3, request);
    let reopened = decode_program(&bytes).unwrap();
    let AuthorValue::Struct { fields, .. } = reopened
        .attachment
        .slot
        .initial_values
        .values()
        .next()
        .unwrap()
    else {
        unreachable!()
    };
    let AuthorValue::Number(zero) = fields[&field] else {
        unreachable!()
    };
    assert_eq!(zero.to_bits(), 0.0f64.to_bits());
    assert_eq!(encode_program(&reopened).unwrap(), bytes);
}
