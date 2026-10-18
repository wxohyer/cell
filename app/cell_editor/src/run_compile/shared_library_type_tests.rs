//! Actual saved Library/Shared endpoint readers, not a signature equality stand-in.
use super::*;
use blueprint_editor::function_library::*;
use ui_editor::layout_document::IntoStoredSlot;

struct Fixture {
    input: FrozenRunInput,
    catalog: Vec<LibraryCatalogEntry>,
    provider_code: FrozenAssetKey,
    forward_code: FrozenAssetKey,
    provider_ui: FrozenAssetKey,
    forward_ui: FrozenAssetKey,
    export: ExportId,
    variable: VariableId,
    library: LibraryImportId,
    inner: ImportId,
    binding: BindingId,
    type_id: TypeId,
    provider_revision: db::AssetRevisionId,
}
fn published(mut asset: FrozenRunAsset, revision: db::AssetRevisionId) -> FrozenRunAsset {
    asset.key.pinned = Some(revision);
    asset.saved_revision = Some(revision);
    asset.author_revision = None;
    asset.dirty = false;
    asset
}
fn fixture() -> Fixture {
    let mut ids = SequenceIdGenerator::new(320_100_000);
    let project: db::ProjectId = ids.generate();
    let provider_code: db::AssetId = ids.generate();
    let forward_code: db::AssetId = ids.generate();
    let provider_ui: db::AssetId = ids.generate();
    let forward_ui: db::AssetId = ids.generate();
    let type_id = ids.generate();
    let library_id = ids.generate();
    let inner = ids.generate();
    let binding = ids.generate();
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    library.types.push(TypeDeclaration {
        id: type_id,
        name: "Samples".into(),
        body: TypeDeclarationKind::Array {
            element_numeric: None,
            element: PinType::Number,
            max_items: 4,
        },
    });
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
                implementation_release: "m4b-real-reader-fixture-1".into(),
                targets: vec![LibraryTarget::Native, LibraryTarget::Web],
            },
        },
        package_source: None,
        library: Arc::new(library),
    };
    let mut provider = BlueprintDefinition::new(ids.generate());
    provider.library_imports.push(LibraryImport {
        reference_owner: None,
        id: library_id,
        library: entry.library.as_ref().clone(),
        callables: vec![entry.reference.clone()],
        package_source: None,
    });
    let ty = PinType::LibraryType {
        import: library_id,
        type_id,
    };
    let provider_variable = ids.generate();
    let provider_export = ids.generate();
    provider.variables.push(VariableDeclaration {
        id: provider_variable,
        name: "samples".into(),
        data_type: ty,
        default: AuthorValue::Array {
            ty,
            items: vec![AuthorValue::Number(2.5)],
        },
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
        provider_variable,
        ty,
        ids.generate(),
        ids.generate(),
    ));
    let floating = public_interface_signature_with_source(
        &provider,
        QualifiedInterface {
            project: project.into_raw(),
            owner_asset: provider_ui.into_raw(),
            definition: provider.id,
            export: provider_export,
        },
        DeclarationSource {
            project: project.into_raw(),
            asset: provider_code.into_raw(),
            definition: provider.id,
            pinned_revision: None,
        },
    )
    .unwrap();
    let mut forward = BlueprintDefinition::new(ids.generate());
    forward.bindings.push(BindingDeclaration {
        id: binding,
        name: "provider".into(),
        kind: BindingKind::Resource,
    });
    forward.imports.push(InterfaceImport {
        id: inner,
        name: "provider".into(),
        binding,
        signature: floating,
    });
    let ty = PinType::ImportedLibraryType {
        import: inner,
        library: library_id,
        type_id,
    };
    let variable = ids.generate();
    let export = ids.generate();
    forward.variables.push(VariableDeclaration {
        id: variable,
        name: "samples".into(),
        data_type: ty,
        default: AuthorValue::Array {
            ty,
            items: vec![AuthorValue::Number(2.5)],
        },
    });
    forward.interfaces.push(interface(
        export,
        variable,
        ty,
        ids.generate(),
        ids.generate(),
    ));
    let provider_doc = BlueprintLibraryDocument::new(
        provider.clone(),
        LibraryRequirements {
            host_kind: LibraryHostKind::Utility,
            bindings: BTreeMap::new(),
        },
    );
    let forward_doc = BlueprintLibraryDocument::new(
        forward.clone(),
        LibraryRequirements {
            host_kind: LibraryHostKind::Utility,
            bindings: BTreeMap::from([(
                binding,
                BindingRequirement::Resource {
                    resource_kind: ResourceKind::Ui,
                    default: Some(cell_project::ProjectDomainAssetReference {
                        asset: provider_ui,
                        pinned_revision: None,
                        expected_kind: Some(AssetKind::Custom("ui".into())),
                    }),
                },
            )]),
        },
    );
    let provider_revision = ids.generate();
    let p_code = published(
        frozen_asset(
            provider_code,
            library_document::library_asset_kind(),
            library_document::encode_library(&provider_doc).unwrap(),
        ),
        provider_revision,
    );
    let f_code = published(
        frozen_asset(
            forward_code,
            library_document::library_asset_kind(),
            library_document::encode_library(&forward_doc).unwrap(),
        ),
        ids.generate(),
    );
    let p_ui = published(
        endpoint_asset(
            provider_ui,
            ResourceKind::Ui,
            provider,
            ids.generate(),
            BTreeMap::new(),
            Some(provider_code),
        ),
        ids.generate(),
    );
    let f_ui = published(
        endpoint_asset(
            forward_ui,
            ResourceKind::Ui,
            forward,
            ids.generate(),
            BTreeMap::new(),
            Some(forward_code),
        ),
        ids.generate(),
    );
    let keys = (p_code.key, f_code.key, p_ui.key, f_ui.key);
    let assets = BTreeMap::from([
        (p_code.key, p_code),
        (f_code.key, f_code),
        (p_ui.key, p_ui),
        (f_ui.key, f_ui),
    ]);
    let input = FrozenRunInput {
        project,
        project_revision: cell_project::ProjectRevision::new(2),
        root: keys.3,
        policy: crate::run_input::RunReadPolicy::SavedPublished,
        floating: assets.keys().map(|key| (key.asset, *key)).collect(),
        assets,
        fingerprint: db::BlobId::for_bytes(b"library-owner-reader"),
        payload_bytes_limit: 128 * 1024 * 1024,
        author_cursor: None,
    };
    Fixture {
        input,
        catalog: vec![entry],
        provider_code: keys.0,
        forward_code: keys.1,
        provider_ui: keys.2,
        forward_ui: keys.3,
        export,
        variable,
        library: library_id,
        inner,
        binding,
        type_id,
        provider_revision,
    }
}
fn compile(
    f: &Fixture,
    key: FrozenAssetKey,
) -> Result<
    (
        Arc<blueprint::CompiledProgram>,
        blueprint::InstanceBindingPlan,
    ),
    String,
> {
    let adapter = ui_editor::UiProjectAdapter::new();
    let document = adapter.decode_layout(&f.input.assets[&key].bytes).unwrap();
    let table = shared::frozen_types(&f.input)?;
    shared::compile_attachment(
        shared::AttachmentCompileContext {
            input: &f.input,
            specs: &[],
            library_catalog: &f.catalog,
            table: &table,
            cache: &mut BTreeMap::new(),
            trial: None,
        },
        &f.input.assets[&key],
        document.attachment.as_ref().unwrap(),
        LibraryHostKind::Ui,
        CompileModuleKind::Ui,
        Clone::clone,
        |target| Ok((ObjectKind::UiWidget, target.node().into_raw())),
    )
}
fn edit_forward_cache(f: &mut Fixture, edit: impl FnOnce(&mut PublicInterfaceSignature)) {
    let asset = f.input.assets.get_mut(&f.forward_code).unwrap();
    let mut doc = library_document::decode_library(&asset.bytes).unwrap();
    edit(&mut doc.definition.imports[0].signature);
    let bytes = library_document::encode_library(&doc).unwrap();
    asset.fingerprint = db::BlobId::for_bytes(&bytes);
    asset.bytes = Arc::new(bytes);
}
#[test]
fn floating_direct_library_owner_matches_saved_read_and_compiles_the_actual_binding_plan() {
    let fixture = fixture();
    let (program, plan) = compile(&fixture, fixture.forward_ui).unwrap();
    let resolved = &plan.imports[&fixture.inner];
    assert_eq!(
        resolved.definition_source.resource.resource,
        fixture.provider_code.asset.into_raw()
    );
    assert_eq!(
        resolved.definition_source.resource.version,
        ResourceVersion::Published {
            revision: fixture.provider_revision.into_raw()
        }
    );
    assert_eq!(
        resolved.signature.declaration.required_library_types[0]
            .reference_owner
            .unwrap()
            .pinned_revision,
        Some(fixture.provider_revision.into_raw())
    );
    let forward = &program.public_signatures[&fixture.export];
    assert_eq!(
        forward.declaration.required_library_types[0]
            .reference_owner
            .unwrap()
            .asset,
        fixture.provider_code.asset.into_raw()
    );
    assert_eq!(
        forward.declaration.required_library_types[0]
            .reference_owner
            .unwrap()
            .pinned_revision,
        None,
        "foreign floating ownership is not rewritten as the forwarding code pin"
    );
    assert_eq!(forward.inputs[0].ty, program.variables[&fixture.variable].0);
    assert!(program.required_library_calls.is_empty());
    for mismatch in ["asset", "definition", "pin"] {
        let mut fixture = self::fixture();
        let wrong = cell_id::SystemIdGenerator
            .generate::<db::AssetRevisionId>()
            .into_raw();
        edit_forward_cache(&mut fixture, |cache| {
            let owner = cache.required_library_types[0]
                .reference_owner
                .as_mut()
                .unwrap();
            match mismatch {
                "asset" => owner.asset = wrong,
                "definition" => owner.definition = DefinitionId::from_raw(wrong),
                _ => owner.pinned_revision = Some(wrong),
            }
        });
        assert!(
            compile(&fixture, fixture.forward_ui).is_err(),
            "{mismatch} must not be normalized away"
        );
    }
    let mut pinned = self::fixture();
    let pin = pinned.provider_revision.into_raw();
    edit_forward_cache(&mut pinned, |cache| {
        cache.required_library_types[0]
            .reference_owner
            .as_mut()
            .unwrap()
            .pinned_revision = Some(pin)
    });
    let (program, _) = compile(&pinned, pinned.forward_ui).unwrap();
    assert_eq!(
        program.public_signatures[&pinned.export]
            .declaration
            .required_library_types[0]
            .reference_owner
            .unwrap()
            .pinned_revision,
        Some(pin),
        "actual foreign pin survives forwarding"
    );
}
#[test]
fn shared_instance_slot_literal_uses_the_full_caller_import_context() {
    let mut f = fixture();
    let adapter = ui_editor::UiProjectAdapter::new();
    let asset = f.input.assets.get_mut(&f.forward_ui).unwrap();
    let mut document = adapter.decode_layout(&asset.bytes).unwrap();
    let ty = PinType::ImportedLibraryType {
        import: f.inner,
        library: f.library,
        type_id: f.type_id,
    };
    document
        .attachment
        .as_mut()
        .unwrap()
        .slot
        .initial_values
        .insert(
            f.variable,
            AuthorValue::Array {
                ty,
                items: vec![AuthorValue::Number(7.5)],
            },
        );
    let bytes = adapter.encode_layout(&document).unwrap();
    asset.fingerprint = db::BlobId::for_bytes(&bytes);
    asset.bytes = Arc::new(bytes);
    let (program, plan) = compile(&f, f.forward_ui).unwrap();
    assert_eq!(
        plan.initial_values[&f.variable].value_type(),
        program.variables[&f.variable].0
    );
    let signature = &program.public_signatures[&f.export];
    let literal = &document.attachment.as_ref().unwrap().slot.initial_values[&f.variable];
    let value = blueprint_editor::typed_compiler::compile_public_literal(
        &program.types,
        signature,
        literal,
        &signature.inputs[0].ty,
    )
    .unwrap();
    assert_eq!(value, plan.initial_values[&f.variable]);
    let fake_outer = cell_id::SystemIdGenerator.generate();
    let forged = AuthorValue::Array {
        ty: PinType::ImportedLibraryType {
            import: fake_outer,
            library: f.library,
            type_id: f.type_id,
        },
        items: vec![AuthorValue::Number(7.5)],
    };
    assert!(
        blueprint_editor::typed_compiler::compile_public_literal(
            &program.types,
            signature,
            &forged,
            &signature.inputs[0].ty
        )
        .is_err()
    );
}

#[test]
fn actual_composite_host_applies_forwarded_public_constructor_to_its_child_instance() {
    let mut f = fixture();
    let (provider, provider_plan) = compile(&f, f.provider_ui).unwrap();
    let (forward, forward_plan) = compile(&f, f.forward_ui).unwrap();
    assert!(
        matches!(forward_plan.bindings[&f.binding],blueprint::ResolvedBinding::Resource(reference) if reference.resource == f.provider_ui.asset.into_raw())
    );
    let mut signature = forward.public_interfaces[&f.export].signature.clone();
    signature.qualified.owner_asset = f.forward_ui.asset.into_raw();
    let ty = PinType::ImportedLibraryType {
        import: f.inner,
        library: f.library,
        type_id: f.type_id,
    };
    let literal = AuthorValue::Array {
        ty,
        items: vec![AuthorValue::Number(9.5)],
    };
    let expected = blueprint_editor::typed_compiler::compile_public_literal(
        &forward.types,
        &forward.public_signatures[&f.export],
        &literal,
        &forward.variables[&f.variable].0,
    )
    .unwrap();
    let mut ids = SequenceIdGenerator::new(320_200_000);
    let root: db::AssetId = ids.generate();
    let registry = eui::WidgetFactoryRegistry::default();
    let mut parent = ui_editor::layout_document::LayoutDocument::new(
        "caller",
        ui_editor::layout_document::UiLayoutNode::new("HBox"),
    );
    for (index, key) in [f.provider_ui, f.forward_ui].into_iter().enumerate() {
        let mut node = ui_editor::layout_document::UiLayoutNode::new("ResourceInstance");
        node.resource_instance = Some(ui_editor::resource_instance::UiResourceInstance {
            instance: ids.generate(),
            resource: cell_project::ProjectDomainAssetReference {
                asset: key.asset,
                pinned_revision: key.pinned,
                expected_kind: Some(AssetKind::Custom("ui".into())),
            },
            properties: if key == f.forward_ui {
                BTreeMap::from([(
                    f.export,
                    ui_editor::resource_instance::UiConstructorProperty {
                        signature: signature.clone(),
                        value: literal.clone(),
                    },
                )])
            } else {
                BTreeMap::new()
            },
        });
        parent
            .add_node(
                parent.root,
                index,
                node,
                eui::LinearSlot {
                    grow: 1.,
                    cross_align: eui::Align::Stretch,
                    ..Default::default()
                }
                .into_stored(),
                &registry,
                Default::default(),
            )
            .unwrap();
    }
    let adapter = ui_editor::UiProjectAdapter::new();
    let root_asset = published(
        frozen_asset(
            root,
            AssetKind::Custom("ui".into()),
            adapter.encode_layout(&parent).unwrap(),
        ),
        ids.generate(),
    );
    let root_key = root_asset.key;
    f.input.assets.insert(root_key, root_asset);
    f.input.floating.insert(root, root_key);
    f.input.root = root_key;
    let resources = f
        .input
        .assets
        .keys()
        .map(|key| frozen_reference(&f.input, key.asset, key.pinned).unwrap())
        .collect();
    let input = Arc::new(PreparedRunInput {
        compiled: cell_publish::compile::CompiledRunInput {
            frozen: Arc::new(f.input),
            entry: RunEntryKind::Ui,
            programs: BTreeMap::from([(f.provider_ui, provider), (f.forward_ui, forward)]),
            binding_plans: BTreeMap::from([
                (f.provider_ui, provider_plan),
                (f.forward_ui, forward_plan),
            ]),
            library_catalog: Arc::new(f.catalog),
            resources,
            compiler_fingerprint: db::BlobId::for_bytes(b"actual-forwarded-constructor"),
        },
        function_libraries: Arc::default(),
        sync_functions: Default::default(),
        scenes: BTreeMap::new(),
        trial_graph: None,
    });
    let ui = crate::runtime_ui_host::RuntimeUiHost::new(
        input.clone(),
        registry,
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        eui::Theme::dark(),
    );
    let mut host =
        crate::application_runtime_host::ApplicationRuntimeHost::new(input.clone(), ui).unwrap();
    let mut run = crate::application_run::ApplicationRun::start(input, &mut host).unwrap();
    let actual = run
        .session()
        .observe_owners()
        .iter()
        .flat_map(|owner| &owner.instances)
        .find_map(|instance| run.session().variable(*instance, f.variable).ok())
        .expect("forwarded child instance");
    assert_eq!(actual, expected);
    assert!(run.observe().diagnostics.is_empty());
    run.stop(&mut host);
    assert!(run.session().observe_owners().is_empty());
}
