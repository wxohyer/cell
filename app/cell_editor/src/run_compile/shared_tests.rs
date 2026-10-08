//! Compiler-layer frozen fixture. Project/GUI extraction is covered by its own command tests.
use super::*;
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;
fn frozen_asset(asset: db::AssetId, kind: AssetKind, bytes: Vec<u8>) -> FrozenRunAsset {
    let key = FrozenAssetKey {
        asset,
        pinned: None,
    };
    let fingerprint = db::BlobId::for_bytes(&bytes);
    FrozenRunAsset {
        key,
        path: db::AssetPath::new(format!("QA/{}", asset.into_raw())).unwrap(),
        kind,
        domain: "qa".into(),
        saved_revision: None,
        author_revision: Some(1),
        dirty: true,
        bytes: Arc::new(bytes),
        fingerprint,
        references: vec![],
        blobs: Default::default(),
    }
}

struct ImportFixture {
    prepared: PreparedRunInput,
    caller: FrozenAssetKey,
    target: FrozenAssetKey,
    import: ImportId,
    target_kind: cell_runtime::OwnerKind,
}
fn endpoint_kind(kind: ResourceKind) -> AssetKind {
    match kind {
        ResourceKind::Ui => AssetKind::Custom("ui".into()),
        ResourceKind::Scene => AssetKind::Scene,
        ResourceKind::Prefab => AssetKind::Prefab,
        ResourceKind::Blueprint => AssetKind::Blueprint,
        _ => panic!("not an endpoint fixture"),
    }
}
fn endpoint_asset(
    asset: db::AssetId,
    kind: ResourceKind,
    definition: BlueprintDefinition,
    slot_id: BehaviorSlotId,
    resources: BTreeMap<BindingId, cell_project::ProjectDomainAssetReference>,
    library: Option<db::AssetId>,
) -> FrozenRunAsset {
    let bytes = if kind == ResourceKind::Blueprint {
        let main_graph = definition.graphs[0].id;
        let source = if let Some(library) = library {
            BehaviorSource::Shared {
                resource: cell_project::ProjectDomainAssetReference {
                    asset: library,
                    pinned_revision: None,
                    expected_kind: Some(library_document::library_asset_kind()),
                },
                definition: definition.id,
            }
        } else {
            BehaviorSource::Inline { definition }
        };
        blueprint_editor::encode_program(&BlueprintProgramDocument {
            format_generation: "cell-baseline-1".into(),
            schema_id: blueprint_editor::program_document::BLUEPRINT_PROGRAM_SCHEMA_ID.into(),
            schema_version: blueprint_editor::program_document::BLUEPRINT_PROGRAM_SCHEMA_VERSION,
            attachment: BehaviorAttachment {
                slot_id,
                source,
                slot: BehaviorSlot {
                    resources,
                    ..Default::default()
                },
            },
            main_graph,
        })
        .unwrap()
    } else if kind == ResourceKind::Ui {
        let adapter = ui_editor::UiProjectAdapter::new();
        let mut document = adapter
            .decode_layout(&adapter.create_document(asset).unwrap())
            .unwrap();
        let source = if let Some(library) = library {
            BehaviorSource::Shared {
                resource: cell_project::ProjectDomainAssetReference {
                    asset: library,
                    pinned_revision: None,
                    expected_kind: Some(library_document::library_asset_kind()),
                },
                definition: definition.id,
            }
        } else {
            BehaviorSource::Inline { definition }
        };
        document.attachment = Some(BehaviorAttachment {
            slot_id,
            source,
            slot: BehaviorSlot {
                resources,
                ..Default::default()
            },
        });
        assert_eq!(
            document.schema_version,
            ui_editor::layout_document::LAYOUT_DOCUMENT_SCHEMA_VERSION
        );
        adapter.encode_layout(&document).unwrap()
    } else {
        let source = if let Some(library) = library {
            BehaviorSource::Shared {
                resource: cell_3d::document::SceneBehaviorResource {
                    asset: library,
                    revision: None,
                    kind: library_document::library_asset_kind(),
                },
                definition: definition.id,
            }
        } else {
            BehaviorSource::Inline { definition }
        };
        let attachment = BehaviorAttachment {
            slot_id,
            source,
            slot: BehaviorSlot {
                resources: resources
                    .into_iter()
                    .map(|(id, reference)| {
                        (
                            id,
                            cell_3d::document::SceneBehaviorResource {
                                asset: reference.asset,
                                revision: reference.pinned_revision,
                                kind: reference.expected_kind.unwrap(),
                            },
                        )
                    })
                    .collect(),
                ..Default::default()
            },
        };
        if kind == ResourceKind::Prefab {
            let mut document = cell_3d::document::PrefabDocument::new(asset, "endpoint");

            document.scene.attachment = Some(attachment);
            assert_eq!(
                document.schema_version,
                ui_editor::layout_document::LAYOUT_DOCUMENT_SCHEMA_VERSION
            );
            scene_editor::PrefabProjectAdapter::new()
                .encode(&document)
                .unwrap()
        } else {
            let mut document = cell_3d::document::SceneDocument::new("endpoint");

            document.attachment = Some(attachment);
            assert_eq!(
                document.schema_version,
                ui_editor::layout_document::LAYOUT_DOCUMENT_SCHEMA_VERSION
            );
            scene_editor::SceneProjectAdapter::new()
                .encode(&document)
                .unwrap()
        }
    };
    frozen_asset(asset, endpoint_kind(kind), bytes)
}
fn ui_import_fixture() -> ImportFixture {
    import_fixture(ResourceKind::Ui, false, false)
}
fn import_fixture(kind: ResourceKind, shared: bool, self_import: bool) -> ImportFixture {
    let mut ids = SequenceIdGenerator::new(103_930_000);
    let project: db::ProjectId = ids.generate();
    let caller: db::AssetId = ids.generate();
    let target: db::AssetId = if self_import { caller } else { ids.generate() };
    let library: Option<db::AssetId> = shared.then(|| ids.generate());
    let mut target_definition = BlueprintDefinition::new(ids.generate());
    if kind == ResourceKind::Blueprint {
        target_definition.graphs.push(GraphDefinition {
            locals: vec![],
            id: ids.generate(),
            name: "main".into(),
            data: GraphData {
                presentation: Default::default(),
                nodes: vec![NodeData::new(ids.generate(), NodeTemplate::BeginPlay)],
                connections: vec![],
            },
        });
    }
    let variable = ids.generate();
    let export = ids.generate();
    target_definition.variables.push(VariableDeclaration {
        id: variable,
        name: "value".into(),
        data_type: PinType::Integer,
        default: AuthorValue::Integer(7),
    });
    target_definition.interfaces.push(InterfaceDeclaration {
        purity: Default::default(),
        visibility: Default::default(),
        id: export,
        name: "Value".into(),
        kind: InterfaceKind::Property,
        inputs: vec![],
        outputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "value".into(),
            data_type: PinType::Integer,
        }],
        graph: None,
        variable: Some(variable),
        event: None,
    });
    let code_asset = library.unwrap_or(target);
    let mut signature = crate::run_compile::test_support::public_signature(
        &target_definition,
        QualifiedInterface {
            project: project.into_raw(),
            owner_asset: code_asset.into_raw(),
            definition: target_definition.id,
            export,
        },
    )
    .unwrap();
    if shared {
        signature.declaration_source = Some(DeclarationSource {
            project: project.into_raw(),
            asset: code_asset.into_raw(),
            definition: target_definition.id,
            pinned_revision: None,
        });
    }
    let mut caller_definition = if self_import {
        target_definition.clone()
    } else {
        BlueprintDefinition::new(ids.generate())
    };
    let binding = ids.generate();
    let import = ids.generate();
    caller_definition.bindings.push(BindingDeclaration {
        id: binding,
        name: "endpoint".into(),
        kind: BindingKind::Resource,
    });
    caller_definition.imports.push(InterfaceImport {
        id: import,
        name: "Value".into(),
        binding,
        signature,
    });
    if self_import {
        target_definition = caller_definition.clone();
    }
    let target_reference = cell_project::ProjectDomainAssetReference {
        asset: target,
        pinned_revision: None,
        expected_kind: Some(endpoint_kind(kind)),
    };
    let mut assets = BTreeMap::new();
    let caller_slot = ids.generate();
    let caller_library = if self_import { library } else { None };
    let caller_asset = endpoint_asset(
        caller,
        ResourceKind::Ui,
        caller_definition,
        caller_slot,
        [(binding, target_reference)].into(),
        caller_library,
    );
    assets.insert(caller_asset.key, caller_asset);
    if !self_import {
        let target_asset = endpoint_asset(
            target,
            kind,
            target_definition.clone(),
            ids.generate(),
            Default::default(),
            library,
        );
        assets.insert(target_asset.key, target_asset);
    }
    if let Some(library) = library {
        let requirements = LibraryRequirements {
            host_kind: match kind {
                ResourceKind::Ui => LibraryHostKind::Ui,
                ResourceKind::Scene => LibraryHostKind::Scene,
                ResourceKind::Prefab => LibraryHostKind::Prefab,
                ResourceKind::Blueprint => LibraryHostKind::Blueprint,
                _ => unreachable!(),
            },
            bindings: target_definition
                .bindings
                .iter()
                .map(|declaration| {
                    (
                        declaration.id,
                        BindingRequirement::Resource {
                            resource_kind: kind,
                            default: None,
                        },
                    )
                })
                .collect(),
        };
        let bytes = library_document::encode_library(&BlueprintLibraryDocument {
            format_generation: "cell-baseline-1".into(),
            schema_id: "cell.blueprint_library".into(),
            schema_version: 2,
            definition: target_definition,
            requirements,
        })
        .unwrap();
        let asset = frozen_asset(library, library_document::library_asset_kind(), bytes);
        assets.insert(asset.key, asset);
    }
    let caller = FrozenAssetKey {
        asset: caller,
        pinned: None,
    };
    let target = FrozenAssetKey {
        asset: target,
        pinned: None,
    };
    let input = Arc::new(FrozenRunInput {
        project,
        project_revision: cell_project::ProjectRevision::new(2),
        root: caller,
        policy: crate::run_input::RunReadPolicy::ConfirmedAuthor,
        floating: assets.keys().map(|key| (key.asset, *key)).collect(),
        assets,
        fingerprint: db::BlobId::for_bytes(b"formal-ui-public-import"),
        payload_bytes_limit: 128 * 1024 * 1024,
        author_cursor: None,
    });
    ImportFixture {
        prepared: prepare_run(input, &blueprint::builtin_operation_specs()).unwrap(),
        caller,
        target,
        import,
        target_kind: match kind {
            ResourceKind::Ui => cell_runtime::OwnerKind::Ui,
            ResourceKind::Scene => cell_runtime::OwnerKind::Scene,
            ResourceKind::Prefab => cell_runtime::OwnerKind::Prefab,
            ResourceKind::Blueprint => cell_runtime::OwnerKind::Application,
            _ => unreachable!(),
        },
    }
}
fn install_import_fixture(fixture: &ImportFixture) {
    use cell_runtime::{NullHost, OwnerKind, RunSession};
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session
        .freeze_resources(fixture.prepared.resources.clone())
        .unwrap();
    let mut host = NullHost;
    let target_owner = session.create_owner(fixture.target_kind, None).unwrap();
    let target = session
        .register_instance_plan(
            target_owner,
            fixture.prepared.programs[&fixture.target].clone(),
            fixture.prepared.binding_plans[&fixture.target].clone(),
            &host,
        )
        .unwrap();
    session.mount_owner(target_owner, &mut host).unwrap();
    let caller = if fixture.caller == fixture.target {
        target
    } else {
        let caller_owner = session.create_owner(OwnerKind::Ui, None).unwrap();
        let caller = session
            .register_instance_plan(
                caller_owner,
                fixture.prepared.programs[&fixture.caller].clone(),
                fixture.prepared.binding_plans[&fixture.caller].clone(),
                &host,
            )
            .unwrap();
        session.mount_owner(caller_owner, &mut host).unwrap();
        caller
    };
    let lease = session
        .resolve_public_endpoint(
            caller,
            fixture.import,
            blueprint::RuntimeHandle::Instance(target),
        )
        .unwrap_or_else(|error| {
            panic!(
                "public lease {:?}, shared={}, self={}: {error}",
                fixture.target_kind,
                fixture.prepared.binding_plans[&fixture.target]
                    .definition_source
                    .resource
                    .kind
                    == ResourceKind::BlueprintLibrary,
                fixture.caller == fixture.target
            )
        });
    assert_eq!(
        session.get_public_property(&lease).unwrap(),
        blueprint::Value::Int(7)
    );
}
#[test]
fn current_ui_public_import_uses_real_endpoint_binding_owner_through_prepare_and_instance_plan() {
    let fixture = ui_import_fixture();
    install_import_fixture(&fixture);
}
#[test]
fn public_import_cache_requires_complete_declaration_source_without_guessing_owner() {
    let fixture = ui_import_fixture();
    let mut input = (*fixture.prepared.frozen).clone();
    let adapter = ui_editor::UiProjectAdapter::new();
    let mut document = adapter
        .decode_layout(&input.assets[&fixture.caller].bytes)
        .unwrap();
    let signature = &mut document
        .attachment
        .as_mut()
        .unwrap()
        .inline_definition_mut()
        .unwrap()
        .imports[0]
        .signature;
    assert!(signature.declaration_source.is_some());
    signature.declaration_source = None;
    let asset = frozen_asset(
        fixture.caller.asset,
        AssetKind::Custom("ui".into()),
        adapter.encode_layout(&document).unwrap(),
    );
    input.assets.insert(fixture.caller, asset);
    let error = prepare_run(Arc::new(input), &blueprint::builtin_operation_specs())
        .err()
        .expect("missing exact declaration identity is rejected");
    assert!(error.contains("缺少完整声明来源"), "{error}");
}

#[test]
fn formal_public_import_matrix_keeps_host_endpoint_slot_and_library_code_separate() {
    for shared in [false, true] {
        for kind in [
            ResourceKind::Ui,
            ResourceKind::Scene,
            ResourceKind::Prefab,
            ResourceKind::Blueprint,
        ] {
            let fixture = import_fixture(kind, shared, false);
            let plan = &fixture.prepared.binding_plans[&fixture.caller];
            let target = &fixture.prepared.binding_plans[&fixture.target];
            let resolved = &plan.imports[&fixture.import];
            assert_eq!(resolved.binding_owner, target.binding_owner);
            assert_eq!(resolved.endpoint_source, target.endpoint_source);
            assert_eq!(resolved.definition_source, target.definition_source);
            assert_ne!(plan.binding_owner, resolved.binding_owner);
            assert_eq!(
                resolved.definition_source.resource.kind == ResourceKind::BlueprintLibrary,
                shared
            );
            install_import_fixture(&fixture);
        }
        let fixture = import_fixture(ResourceKind::Ui, shared, true);
        assert_eq!(
            fixture.prepared.binding_plans[&fixture.caller].imports[&fixture.import].binding_owner,
            fixture.prepared.binding_plans[&fixture.caller].binding_owner
        );
        install_import_fixture(&fixture);
    }
}
#[test]
fn public_import_plan_rejects_foreign_identity_type_contract_and_slot_lease() {
    use blueprint::{InstanceBindingPlan, RuntimeHandle};
    use cell_runtime::{NullHost, OwnerKind, RunSession};
    let fixture = import_fixture(ResourceKind::Ui, true, false);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session
        .freeze_resources(fixture.prepared.resources.clone())
        .unwrap();
    let mut host = NullHost;
    let target_owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let target = session
        .register_instance_plan(
            target_owner,
            fixture.prepared.programs[&fixture.target].clone(),
            fixture.prepared.binding_plans[&fixture.target].clone(),
            &host,
        )
        .unwrap();
    session.mount_owner(target_owner, &mut host).unwrap();
    let caller_owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let original = fixture.prepared.binding_plans[&fixture.caller].clone();
    let mutate = |change: fn(&mut blueprint::ResolvedPublicImport)| -> InstanceBindingPlan {
        let mut plan = original.clone();
        change(plan.imports.get_mut(&fixture.import).unwrap());
        plan
    };
    for bad in [
        mutate(|import| {
            import.binding_owner.project = cell_id::SystemIdGenerator
                .generate::<blueprint::OwnerId>()
                .into_raw()
        }),
        mutate(|import| {
            import.binding_owner.asset = cell_id::SystemIdGenerator
                .generate::<blueprint::OwnerId>()
                .into_raw()
        }),
        mutate(|import| import.qualified.definition = cell_id::SystemIdGenerator.generate()),
        mutate(|import| import.qualified.export = cell_id::SystemIdGenerator.generate()),
        mutate(|import| {
            import.definition_source.definition = cell_id::SystemIdGenerator.generate()
        }),
        mutate(|import| {
            import.signature.type_sources.insert(
                cell_id::SystemIdGenerator.generate(),
                import.definition_source,
            );
        }),
    ] {
        assert!(
            session
                .register_instance_plan(
                    caller_owner,
                    fixture.prepared.programs[&fixture.caller].clone(),
                    bad,
                    &host
                )
                .is_err()
        );
    }
    let mut foreign_slot = original.clone();
    foreign_slot
        .imports
        .get_mut(&fixture.import)
        .unwrap()
        .binding_owner
        .slot = cell_id::SystemIdGenerator.generate();
    let caller = session
        .register_instance_plan(
            caller_owner,
            fixture.prepared.programs[&fixture.caller].clone(),
            foreign_slot,
            &host,
        )
        .unwrap();
    session.mount_owner(caller_owner, &mut host).unwrap();
    assert!(
        session
            .resolve_public_endpoint(caller, fixture.import, RuntimeHandle::Instance(target))
            .is_err()
    );
}

#[test]
fn current_ui_self_and_prefab_imports_coexist_in_one_actual_binding_plan() {
    use cell_runtime::{NullHost, OwnerKind, RunSession};
    let fixture = import_fixture(ResourceKind::Prefab, false, false);
    let mut input = fixture.prepared.frozen.as_ref().clone();
    let adapter = ui_editor::UiProjectAdapter::new();
    let mut document = adapter
        .decode_layout(&input.assets[&fixture.caller].bytes)
        .unwrap();
    let attachment = document.attachment.as_mut().unwrap();
    let definition = attachment.inline_definition_mut().unwrap();
    let mut ids = cell_id::SystemIdGenerator;
    let variable = ids.generate();
    let export = ids.generate();
    definition.variables.push(VariableDeclaration {
        id: variable,
        name: "own_value".into(),
        data_type: PinType::Integer,
        default: AuthorValue::Integer(11),
    });
    definition.interfaces.push(InterfaceDeclaration {
        purity: Default::default(),
        visibility: Default::default(),
        id: export,
        name: "Own".into(),
        kind: InterfaceKind::Property,
        inputs: vec![],
        outputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "value".into(),
            data_type: PinType::Integer,
        }],
        graph: None,
        variable: Some(variable),
        event: None,
    });
    let signature = crate::run_compile::test_support::public_signature(
        definition,
        QualifiedInterface {
            project: input.project.into_raw(),
            owner_asset: fixture.caller.asset.into_raw(),
            definition: definition.id,
            export,
        },
    )
    .unwrap();
    let binding = ids.generate();
    let self_import = ids.generate();
    definition.bindings.push(BindingDeclaration {
        id: binding,
        name: "own_endpoint".into(),
        kind: BindingKind::Resource,
    });
    definition.imports.push(InterfaceImport {
        id: self_import,
        name: "Own".into(),
        binding,
        signature,
    });
    attachment.slot.resources.insert(
        binding,
        cell_project::ProjectDomainAssetReference {
            asset: fixture.caller.asset,
            pinned_revision: None,
            expected_kind: Some(AssetKind::Custom("ui".into())),
        },
    );
    let replaced = frozen_asset(
        fixture.caller.asset,
        AssetKind::Custom("ui".into()),
        adapter.encode_layout(&document).unwrap(),
    );
    input.assets.insert(fixture.caller, replaced);
    let before = input
        .assets
        .iter()
        .map(|(key, asset)| (*key, asset.bytes.clone()))
        .collect::<BTreeMap<_, _>>();
    let prepared = prepare_run(Arc::new(input), &blueprint::builtin_operation_specs()).unwrap();
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session
        .freeze_resources(prepared.resources.clone())
        .unwrap();
    let mut host = NullHost;
    let target_owner = session.create_owner(OwnerKind::Prefab, None).unwrap();
    let target = session
        .register_instance_plan(
            target_owner,
            prepared.programs[&fixture.target].clone(),
            prepared.binding_plans[&fixture.target].clone(),
            &host,
        )
        .unwrap();
    session.mount_owner(target_owner, &mut host).unwrap();
    let caller_owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let caller = session
        .register_instance_plan(
            caller_owner,
            prepared.programs[&fixture.caller].clone(),
            prepared.binding_plans[&fixture.caller].clone(),
            &host,
        )
        .unwrap();
    session.mount_owner(caller_owner, &mut host).unwrap();
    let own = session
        .resolve_public_endpoint(
            caller,
            self_import,
            blueprint::RuntimeHandle::Instance(caller),
        )
        .unwrap();
    let foreign = session
        .resolve_public_endpoint(
            caller,
            fixture.import,
            blueprint::RuntimeHandle::Instance(target),
        )
        .unwrap();
    assert_eq!(
        session.get_public_property(&own).unwrap(),
        blueprint::Value::Int(11)
    );
    assert_eq!(
        session.get_public_property(&foreign).unwrap(),
        blueprint::Value::Int(7)
    );
    let plan = &prepared.binding_plans[&fixture.caller];
    assert_eq!(plan.imports[&self_import].binding_owner, plan.binding_owner);
    assert_eq!(
        plan.imports[&fixture.import].binding_owner,
        prepared.binding_plans[&fixture.target].binding_owner
    );
    for (key, bytes) in before {
        assert_eq!(prepared.frozen.assets[&key].bytes, bytes);
    }
}
#[test]
fn public_import_nominal_property_preserves_actual_provider_brand_through_proxy() {
    use cell_runtime::{NullHost, OwnerKind, RunSession};
    let mut ids = cell_id::SystemIdGenerator;
    let project: db::ProjectId = ids.generate();
    let provider: db::AssetId = ids.generate();
    let proxy: db::AssetId = ids.generate();
    let caller: db::AssetId = ids.generate();
    let mut provider_definition = BlueprintDefinition::new(ids.generate());
    let ty = ids.generate();
    provider_definition.types.push(TypeDeclaration {
        id: ty,
        name: "Items".into(),
        body: TypeDeclarationKind::Array {
            element: PinType::Integer,
            max_items: 4,
        },
    });
    let variable = ids.generate();
    let provider_export = ids.generate();
    provider_definition.variables.push(VariableDeclaration {
        id: variable,
        name: "items".into(),
        data_type: PinType::NamedType(ty),
        default: AuthorValue::Array {
            ty: PinType::NamedType(ty),
            items: vec![AuthorValue::Integer(1)],
        },
    });
    provider_definition.interfaces.push(InterfaceDeclaration {
        purity: Default::default(),
        visibility: Default::default(),
        id: provider_export,
        name: "Items".into(),
        kind: InterfaceKind::Property,
        inputs: vec![],
        outputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "value".into(),
            data_type: PinType::NamedType(ty),
        }],
        graph: None,
        variable: Some(variable),
        event: None,
    });
    let mut provider_signature = crate::run_compile::test_support::public_signature(
        &provider_definition,
        QualifiedInterface {
            project: project.into_raw(),
            owner_asset: provider.into_raw(),
            definition: provider_definition.id,
            export: provider_export,
        },
    )
    .unwrap();
    provider_signature.declaration_source = Some(DeclarationSource {
        project: project.into_raw(),
        asset: provider.into_raw(),
        definition: provider_definition.id,
        pinned_revision: None,
    });
    let mut proxy_definition = BlueprintDefinition::new(ids.generate());
    let inner = ids.generate();
    let proxy_binding = ids.generate();
    proxy_definition.bindings.push(BindingDeclaration {
        id: proxy_binding,
        name: "provider".into(),
        kind: BindingKind::Resource,
    });
    proxy_definition.imports.push(InterfaceImport {
        id: inner,
        name: "Items".into(),
        binding: proxy_binding,
        signature: provider_signature,
    });
    let proxy_variable = ids.generate();
    let proxy_export = ids.generate();
    let imported = PinType::ImportedType {
        import: inner,
        type_id: ty,
    };
    proxy_definition.variables.push(VariableDeclaration {
        id: proxy_variable,
        name: "items".into(),
        data_type: imported,
        default: AuthorValue::Array {
            ty: imported,
            items: vec![AuthorValue::Integer(2), AuthorValue::Integer(3)],
        },
    });
    proxy_definition.interfaces.push(InterfaceDeclaration {
        purity: Default::default(),
        visibility: Default::default(),
        id: proxy_export,
        name: "Items".into(),
        kind: InterfaceKind::Property,
        inputs: vec![],
        outputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "value".into(),
            data_type: imported,
        }],
        graph: None,
        variable: Some(proxy_variable),
        event: None,
    });
    let mut proxy_signature = crate::run_compile::test_support::public_signature(
        &proxy_definition,
        QualifiedInterface {
            project: project.into_raw(),
            owner_asset: proxy.into_raw(),
            definition: proxy_definition.id,
            export: proxy_export,
        },
    )
    .unwrap();
    proxy_signature.declaration_source = Some(DeclarationSource {
        project: project.into_raw(),
        asset: proxy.into_raw(),
        definition: proxy_definition.id,
        pinned_revision: None,
    });
    let mut caller_definition = BlueprintDefinition::new(ids.generate());
    let outer = ids.generate();
    let caller_binding = ids.generate();
    caller_definition.bindings.push(BindingDeclaration {
        id: caller_binding,
        name: "proxy".into(),
        kind: BindingKind::Resource,
    });
    caller_definition.imports.push(InterfaceImport {
        id: outer,
        name: "Items".into(),
        binding: caller_binding,
        signature: proxy_signature,
    });
    let reference = |asset| cell_project::ProjectDomainAssetReference {
        asset,
        pinned_revision: None,
        expected_kind: Some(AssetKind::Custom("ui".into())),
    };
    let mut assets = BTreeMap::new();
    for (asset, definition, resources) in [
        (provider, provider_definition, BTreeMap::new()),
        (
            proxy,
            proxy_definition,
            [(proxy_binding, reference(provider))].into(),
        ),
        (
            caller,
            caller_definition,
            [(caller_binding, reference(proxy))].into(),
        ),
    ] {
        let asset = endpoint_asset(
            asset,
            ResourceKind::Ui,
            definition,
            ids.generate(),
            resources,
            None,
        );
        assets.insert(asset.key, asset);
    }
    let key = |asset| FrozenAssetKey {
        asset,
        pinned: None,
    };
    let input = Arc::new(FrozenRunInput {
        project,
        project_revision: cell_project::ProjectRevision::new(2),
        root: key(caller),
        policy: crate::run_input::RunReadPolicy::ConfirmedAuthor,
        floating: assets.keys().map(|key| (key.asset, *key)).collect(),
        assets,
        fingerprint: db::BlobId::for_bytes(b"nominal-proxy"),
        payload_bytes_limit: 128 * 1024 * 1024,
        author_cursor: None,
    });
    let prepared = prepare_run(input, &blueprint::builtin_operation_specs()).unwrap();
    let provider_source = prepared.binding_plans[&key(provider)].definition_source;
    let resolved = &prepared.binding_plans[&key(caller)].imports[&outer].signature;
    assert_eq!(resolved.type_sources[&inner], provider_source);
    assert_eq!(
        resolved.outputs[0].ty,
        blueprint::ValueType::Typed(blueprint::TypeKey {
            source: provider_source,
            id: ty
        })
    );
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session
        .freeze_resources(prepared.resources.clone())
        .unwrap();
    let mut host = NullHost;
    let mut instances = BTreeMap::new();
    for asset in [provider, proxy, caller] {
        let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
        let instance = session
            .register_instance_plan(
                owner,
                prepared.programs[&key(asset)].clone(),
                prepared.binding_plans[&key(asset)].clone(),
                &host,
            )
            .unwrap();
        session.mount_owner(owner, &mut host).unwrap();
        instances.insert(asset, instance);
    }
    let lease = session
        .resolve_public_endpoint(
            instances[&caller],
            outer,
            blueprint::RuntimeHandle::Instance(instances[&proxy]),
        )
        .unwrap();
    let blueprint::Value::Array(value) = session.get_public_property(&lease).unwrap() else {
        panic!("nominal array required")
    };
    assert_eq!(value.ty().source, provider_source);
    assert_eq!(
        value.items(),
        &[blueprint::Value::Int(2), blueprint::Value::Int(3)]
    );
}

#[test]
fn public_import_resource_cycle_is_bounded_and_context_payload_budget_is_enforced() {
    let fixture = ui_import_fixture();
    let mut input = fixture.prepared.frozen.as_ref().clone();
    let adapter = ui_editor::UiProjectAdapter::new();
    let mut caller = adapter
        .decode_layout(&input.assets[&fixture.caller].bytes)
        .unwrap();
    let definition = caller
        .attachment
        .as_mut()
        .unwrap()
        .inline_definition_mut()
        .unwrap();
    let mut ids = cell_id::SystemIdGenerator;
    let variable = ids.generate();
    let export = ids.generate();
    definition.variables.push(VariableDeclaration {
        id: variable,
        name: "value".into(),
        data_type: PinType::Integer,
        default: AuthorValue::Integer(7),
    });
    definition.interfaces.push(InterfaceDeclaration {
        purity: Default::default(),
        visibility: Default::default(),
        id: export,
        name: "Value".into(),
        kind: InterfaceKind::Property,
        inputs: vec![],
        outputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "value".into(),
            data_type: PinType::Integer,
        }],
        graph: None,
        variable: Some(variable),
        event: None,
    });
    let signature = crate::run_compile::test_support::public_signature(
        definition,
        QualifiedInterface {
            project: input.project.into_raw(),
            owner_asset: fixture.caller.asset.into_raw(),
            definition: definition.id,
            export,
        },
    )
    .unwrap();
    let caller_asset = frozen_asset(
        fixture.caller.asset,
        AssetKind::Custom("ui".into()),
        adapter.encode_layout(&caller).unwrap(),
    );
    input.assets.insert(fixture.caller, caller_asset);
    let mut target = adapter
        .decode_layout(&input.assets[&fixture.target].bytes)
        .unwrap();
    let attachment = target.attachment.as_mut().unwrap();
    let definition = attachment.inline_definition_mut().unwrap();
    let binding = ids.generate();
    let import = ids.generate();
    definition.bindings.push(BindingDeclaration {
        id: binding,
        name: "back".into(),
        kind: BindingKind::Resource,
    });
    definition.imports.push(InterfaceImport {
        id: import,
        name: "Back".into(),
        binding,
        signature,
    });
    attachment.slot.resources.insert(
        binding,
        cell_project::ProjectDomainAssetReference {
            asset: fixture.caller.asset,
            pinned_revision: None,
            expected_kind: Some(AssetKind::Custom("ui".into())),
        },
    );
    let target_asset = frozen_asset(
        fixture.target.asset,
        AssetKind::Custom("ui".into()),
        adapter.encode_layout(&target).unwrap(),
    );
    input.assets.insert(fixture.target, target_asset);
    let prepared = prepare_run(
        Arc::new(input.clone()),
        &blueprint::builtin_operation_specs(),
    )
    .unwrap();
    assert_eq!(
        prepared.binding_plans[&fixture.caller].imports[&fixture.import]
            .signature
            .type_sources
            .len(),
        2
    );
    let completed = ImportFixture {
        prepared,
        ..fixture
    };
    install_import_fixture(&completed);
    let reference = frozen_reference(&input, completed.caller.asset, None).unwrap();
    let qualified = input.assets[&completed.caller].bytes.clone();
    let document = adapter.decode_layout(&qualified).unwrap();
    let definition = document
        .attachment
        .unwrap()
        .inline_definition()
        .unwrap()
        .clone();
    input.payload_bytes_limit = 0;
    assert!(
        shared::signature(
            &input,
            reference,
            QualifiedInterface {
                project: input.project.into_raw(),
                owner_asset: completed.caller.asset.into_raw(),
                definition: definition.id,
                export
            },
            0
        )
        .unwrap_err()
        .contains("冻结载荷预算")
    );
}
#[test]
fn shared_code_endpoints_keep_distinct_host_resource_bindings_and_reject_code_substitution() {
    use cell_runtime::{NullHost, OwnerKind, RunSession};
    let fixture = import_fixture(ResourceKind::Ui, true, false);
    let mut input = fixture.prepared.frozen.as_ref().clone();
    let target_code = fixture.prepared.binding_plans[&fixture.target].definition_source;
    let code_key = FrozenAssetKey {
        asset: db::AssetId::from_raw(target_code.resource.resource),
        pinned: None,
    };
    let mut library = library_document::decode_library(&input.assets[&code_key].bytes).unwrap();
    let mut ids = cell_id::SystemIdGenerator;
    let provider_library: db::AssetId = ids.generate();
    let provider_a: db::AssetId = ids.generate();
    let provider_b: db::AssetId = ids.generate();
    let target_b: db::AssetId = ids.generate();
    let mut provider_definition = BlueprintDefinition::new(ids.generate());
    let variable = ids.generate();
    let export = ids.generate();
    provider_definition.variables.push(VariableDeclaration {
        id: variable,
        name: "value".into(),
        data_type: PinType::Integer,
        default: AuthorValue::Integer(4),
    });
    provider_definition.interfaces.push(InterfaceDeclaration {
        purity: Default::default(),
        visibility: Default::default(),
        id: export,
        name: "Value".into(),
        kind: InterfaceKind::Property,
        inputs: vec![],
        outputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "value".into(),
            data_type: PinType::Integer,
        }],
        graph: None,
        variable: Some(variable),
        event: None,
    });
    let mut signature = crate::run_compile::test_support::public_signature(
        &provider_definition,
        QualifiedInterface {
            project: input.project.into_raw(),
            owner_asset: provider_library.into_raw(),
            definition: provider_definition.id,
            export,
        },
    )
    .unwrap();
    signature.declaration_source = Some(DeclarationSource {
        project: input.project.into_raw(),
        asset: provider_library.into_raw(),
        definition: provider_definition.id,
        pinned_revision: None,
    });
    let binding = ids.generate();
    let import = ids.generate();
    library.definition.bindings.push(BindingDeclaration {
        id: binding,
        name: "provider".into(),
        kind: BindingKind::Resource,
    });
    library.definition.imports.push(InterfaceImport {
        id: import,
        name: "Provider".into(),
        binding,
        signature,
    });
    let reference = |asset| cell_project::ProjectDomainAssetReference {
        asset,
        pinned_revision: None,
        expected_kind: Some(AssetKind::Custom("ui".into())),
    };
    library.requirements.bindings.insert(
        binding,
        BindingRequirement::Resource {
            resource_kind: ResourceKind::Ui,
            default: Some(reference(provider_a)),
        },
    );
    let target_definition = library.definition.clone();
    let asset = frozen_asset(
        code_key.asset,
        library_document::library_asset_kind(),
        library_document::encode_library(&library).unwrap(),
    );
    input.assets.insert(code_key, asset);
    let provider_code = BlueprintLibraryDocument {
        format_generation: "cell-baseline-1".into(),
        schema_id: "cell.blueprint_library".into(),
        schema_version: 2,
        definition: provider_definition.clone(),
        requirements: LibraryRequirements {
            host_kind: LibraryHostKind::Ui,
            bindings: Default::default(),
        },
    };
    let asset = frozen_asset(
        provider_library,
        library_document::library_asset_kind(),
        library_document::encode_library(&provider_code).unwrap(),
    );
    input.assets.insert(asset.key, asset);
    for asset in [provider_a, provider_b] {
        let endpoint = endpoint_asset(
            asset,
            ResourceKind::Ui,
            provider_definition.clone(),
            ids.generate(),
            Default::default(),
            Some(provider_library),
        );
        input.assets.insert(endpoint.key, endpoint);
    }
    let adapter = ui_editor::UiProjectAdapter::new();
    let mut document = adapter
        .decode_layout(&input.assets[&fixture.target].bytes)
        .unwrap();
    document
        .attachment
        .as_mut()
        .unwrap()
        .slot
        .resources
        .insert(binding, reference(provider_a));
    let asset = frozen_asset(
        fixture.target.asset,
        AssetKind::Custom("ui".into()),
        adapter.encode_layout(&document).unwrap(),
    );
    input.assets.insert(asset.key, asset);
    let endpoint = endpoint_asset(
        target_b,
        ResourceKind::Ui,
        target_definition,
        ids.generate(),
        [(binding, reference(provider_b))].into(),
        Some(code_key.asset),
    );
    input.assets.insert(endpoint.key, endpoint);
    input.floating = input.assets.keys().map(|key| (key.asset, *key)).collect();
    let prepared = prepare_run(
        Arc::new(input.clone()),
        &blueprint::builtin_operation_specs(),
    )
    .unwrap();
    let key = |asset| FrozenAssetKey {
        asset,
        pinned: None,
    };
    assert!(Arc::ptr_eq(
        &prepared.programs[&fixture.target],
        &prepared.programs[&key(target_b)]
    ));
    assert_eq!(
        prepared.binding_plans[&fixture.target].imports[&import].binding_owner,
        prepared.binding_plans[&key(provider_a)].binding_owner
    );
    assert_eq!(
        prepared.binding_plans[&key(target_b)].imports[&import].binding_owner,
        prepared.binding_plans[&key(provider_b)].binding_owner
    );
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session
        .freeze_resources(prepared.resources.clone())
        .unwrap();
    let mut host = NullHost;
    let mut instances = BTreeMap::new();
    for asset in [provider_a, provider_b, fixture.target.asset, target_b] {
        let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
        let instance = session
            .register_instance_plan(
                owner,
                prepared.programs[&key(asset)].clone(),
                prepared.binding_plans[&key(asset)].clone(),
                &host,
            )
            .unwrap();
        session.mount_owner(owner, &mut host).unwrap();
        instances.insert(asset, instance);
    }
    for (site, provider) in [(fixture.target.asset, provider_a), (target_b, provider_b)] {
        let lease = session
            .resolve_public_endpoint(
                instances[&site],
                import,
                blueprint::RuntimeHandle::Instance(instances[&provider]),
            )
            .unwrap();
        assert_eq!(
            session.get_public_property(&lease).unwrap(),
            blueprint::Value::Int(4)
        );
    }
    assert!(
        session
            .resolve_public_endpoint(
                instances[&target_b],
                import,
                blueprint::RuntimeHandle::Instance(instances[&provider_a])
            )
            .is_err()
    );
    // A different actual code source cannot replace the declared Library contract,
    // even though it exposes the same scalar ABI and persistent member IDs.
    let replaced = endpoint_asset(
        provider_b,
        ResourceKind::Ui,
        provider_definition,
        ids.generate(),
        Default::default(),
        None,
    );
    input.assets.insert(replaced.key, replaced);
    let error = prepare_run(Arc::new(input), &blueprint::builtin_operation_specs())
        .err()
        .expect("code substitution must fail");
    assert!(error.contains("同一精确蓝图库合同"));
}

#[test]
fn two_ui_owners_share_exact_library_program_and_keep_slot_defaults_independent() {
    let mut ids = SequenceIdGenerator::new(102_910_000);
    let project = ids.generate();
    let library_asset: db::AssetId = ids.generate();
    let a: db::AssetId = ids.generate();
    let b: db::AssetId = ids.generate();
    let mut definition = behavior::deterministic_initial_behavior::<
        cell_project::ProjectDomainAssetReference,
        NoLocalTarget,
    >(library_asset.into_raw())
    .definition;
    let graph = definition.graphs[0].id;
    let entry: BlueprintNodeId = ids.generate();
    definition.graphs[0]
        .data
        .nodes
        .push(NodeData::new(entry, NodeTemplate::BeginPlay));
    let event = ids.generate();
    let variable = ids.generate();
    definition.variables.push(VariableDeclaration {
        id: variable,
        name: "counter".into(),
        data_type: PinType::Integer,
        default: AuthorValue::Integer(0),
    });
    definition.events.push(EventDeclaration {
        host_event: None,
        entry: None,
        id: event,
        name: "mount".into(),
        parameters: vec![],
    });
    definition.handlers.push(EventHandlerDeclaration {
        id: ids.generate(),
        event,
        graph,
        entry,
        target: None,
        host_event: "ui.mount".into(),
    });
    let definition_id = definition.id;
    let library = library_document::encode_library(&BlueprintLibraryDocument {
        format_generation: "cell-baseline-1".into(),
        schema_id: "cell.blueprint_library".into(),
        schema_version: 2,
        definition,
        requirements: LibraryRequirements {
            host_kind: LibraryHostKind::Ui,
            bindings: Default::default(),
        },
    })
    .unwrap();
    let adapter = ui_editor::UiProjectAdapter::new();
    let mut assets = BTreeMap::new();
    for (asset, value) in [(a, 3), (b, 9)] {
        let mut document = adapter
            .decode_layout(&adapter.create_document(asset).unwrap())
            .unwrap();
        document.attachment = Some(BehaviorAttachment {
            slot_id: ids.generate(),
            source: BehaviorSource::Shared {
                resource: cell_project::ProjectDomainAssetReference {
                    asset: library_asset,
                    pinned_revision: None,
                    expected_kind: Some(library_document::library_asset_kind()),
                },
                definition: definition_id,
            },
            slot: BehaviorSlot {
                initial_values: BTreeMap::from([(variable, AuthorValue::Integer(value))]),
                resources: Default::default(),
                targets: Default::default(),
            },
        });
        let frozen = frozen_asset(
            asset,
            AssetKind::Custom("ui".into()),
            adapter.encode_layout(&document).unwrap(),
        );
        assets.insert(frozen.key, frozen);
    }
    let frozen = frozen_asset(
        library_asset,
        library_document::library_asset_kind(),
        library,
    );
    assets.insert(frozen.key, frozen);
    let root = FrozenAssetKey {
        asset: a,
        pinned: None,
    };
    let original: BTreeMap<_, _> = assets
        .iter()
        .map(|(key, asset)| {
            (
                *key,
                (asset.bytes.clone(), asset.author_revision, asset.dirty),
            )
        })
        .collect();
    let input = Arc::new(FrozenRunInput {
        project,
        project_revision: cell_project::ProjectRevision::new(5),
        root,
        policy: crate::run_input::RunReadPolicy::ConfirmedAuthor,
        floating: assets.keys().map(|key| (key.asset, *key)).collect(),
        assets,
        fingerprint: db::BlobId::for_bytes(b"shared-two-ui"),
        payload_bytes_limit: 128 * 1024 * 1024,
        author_cursor: None,
    });
    let prepared = prepare_run(input.clone(), &blueprint::builtin_operation_specs()).unwrap();
    let bkey = FrozenAssetKey {
        asset: b,
        pinned: None,
    };
    assert!(Arc::ptr_eq(
        &prepared.programs[&root],
        &prepared.programs[&bkey]
    ));
    assert_eq!(
        prepared.programs[&root].owner.resource,
        library_asset.into_raw()
    );
    assert!(!prepared.programs.contains_key(&FrozenAssetKey {
        asset: library_asset,
        pinned: None
    }));
    let ap = &prepared.binding_plans[&root];
    let bp = &prepared.binding_plans[&bkey];
    assert_ne!(ap.binding_owner, bp.binding_owner);
    assert_eq!(ap.definition_source, bp.definition_source);
    assert_eq!(ap.initial_values[&variable], blueprint::Value::Int(3));
    assert_eq!(bp.initial_values[&variable], blueprint::Value::Int(9));
    for (key, (bytes, revision, dirty)) in original {
        assert_eq!(input.assets[&key].bytes, bytes);
        assert_eq!(input.assets[&key].author_revision, revision);
        assert_eq!(input.assets[&key].dirty, dirty);
    }
}
