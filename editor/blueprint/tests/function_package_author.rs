//! Authorized exact package sources survive author history and resource identity remapping.
#![cfg(feature = "memory-first-authoring")]
#[path = "function_package_import.rs"]
mod package_tests;
use blueprint_definition::LibraryPackageSource;
use blueprint_editor::{function_library::*, *};
use cell_id::{IdGenerator, IdGeneratorExt};
use cell_project::*;
use cell_semantics::*;
use package_tests::session_tests::Fixture;
use std::{collections::BTreeMap, sync::Arc};

async fn accept(f: &mut Fixture, command: ProjectCommand) -> ProjectSessionEditResult {
    let command = f.request(command);
    let expected = f.session.edit_cursor();
    f.session
        .accept_in_session(&ProjectSessionEditRequest { command, expected })
        .await
}
fn expect_applied(result: ProjectSessionEditResult) {
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        result.diagnostics
    );
}
async fn action(
    f: &mut Fixture,
    asset: db::AssetId,
    entry: &LibraryCatalogEntry,
) -> SemanticActionRequest {
    let copy = f
        .session
        .read_domain_document(&f.principal, asset)
        .await
        .unwrap();
    let document = decode_program(&copy.bytes).unwrap();
    let definition = document.attachment.inline_definition().unwrap();
    let mut request = SemanticActionRequest {
        request_id: f.ids.generate(),
        expected_revision: Some(copy.revision),
        dry_run: false,
        target: graph_semantic_ref(
            asset.into_raw(),
            GraphTarget::Definition {
                definition: definition.id,
                graph: document.main_graph,
            },
        ),
        operation: "blueprint.library_call_create".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                "blueprint.library_spec".parse().unwrap(),
                SemanticValue::Text(serde_json::to_string(entry.library.as_ref()).unwrap()),
            ),
            (
                "blueprint.callable_ref".parse().unwrap(),
                SemanticValue::Text(serde_json::to_string(&entry.reference).unwrap()),
            ),
            (
                "blueprint.package_source".parse().unwrap(),
                SemanticValue::Text(serde_json::to_string(&entry.package_source).unwrap()),
            ),
            (
                "blueprint.position_x".parse().unwrap(),
                SemanticValue::Number(10.),
            ),
            (
                "blueprint.position_y".parse().unwrap(),
                SemanticValue::Number(20.),
            ),
        ]),
    };
    if entry.package_source.is_none() {
        request
            .arguments
            .remove(&"blueprint.package_source".parse().unwrap());
    }
    request
}
async fn authorized_source_authoring() {
    let bytes = package_tests::archive(false);
    let descriptor =
        function_package_document::FunctionPackageDocument::from_archive(&bytes).unwrap();
    let mut f = Fixture::new(88_310_000).await;
    f.session
        .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
        .unwrap();
    let prepared = f.prepare(&bytes).await;
    let source = *prepared.imported_assets().values().next().unwrap();
    let cursor = f.session.edit_cursor();
    expect_applied(f.session.accept_prepared_in_session(prepared, cursor).await);
    let save = f.request(ProjectCommand::SaveAll);
    let saved = f
        .session
        .save_all_in_session(&save, f.session.edit_cursor())
        .await;
    assert_eq!(
        saved.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        saved.command.diagnostics
    );
    let project = f.session.state().catalog.project_id;
    expect_applied(
        accept(
            &mut f,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: "Caller.bp".into(),
                kind: db::AssetKind::Blueprint,
            },
        )
        .await,
    );
    let asset = f
        .session
        .state()
        .catalog
        .assets
        .iter()
        .find(|(_, value)| value.kind == db::AssetKind::Blueprint)
        .map(|(key, _)| *key)
        .unwrap();
    f.session
        .read_domain_document(&f.principal, asset)
        .await
        .unwrap();
    let module = &descriptor.modules[0];
    let callable = &module.entries[0];
    let entry = LibraryCatalogEntry {
        library: Arc::new(descriptor.library.clone()),
        package_source: Some(LibraryPackageSource {
            project: project.into_raw(),
            asset: source.asset.into_raw(),
            revision: source.revision.unwrap().into_raw(),
        }),
        reference: ExactCallableRef {
            identity: CallableIdentity {
                library: descriptor.library.identity(),
                function_id: callable.function_id.clone(),
                contract_version: callable.contract_version.clone(),
                contract_digest: callable.contract_digest.clone(),
            },
            implementation: ImplementationRef::Wasm {
                package_digest: descriptor.package_digest.clone(),
                module_digest: module.sha256.clone(),
                entry_key: callable.entry_key,
                abi_version: module.abi_version,
                profile: module.profile.clone(),
            },
        },
    };
    for mismatch in ["contract", "module", "revision", "project"] {
        let mut forged = entry.clone();
        match mismatch {
            "contract" => Arc::make_mut(&mut forged.library).functions[0]
                .name
                .push_str(" forged"),
            "module" => {
                if let ImplementationRef::Wasm { entry_key, .. } =
                    &mut forged.reference.implementation
                {
                    *entry_key += 1;
                }
            }
            "revision" => forged.package_source.as_mut().unwrap().revision = f.ids.next_raw(),
            "project" => forged.package_source.as_mut().unwrap().project = f.ids.next_raw(),
            _ => unreachable!(),
        }
        let before = f
            .session
            .read_domain_document(&f.principal, asset)
            .await
            .unwrap();
        let cursor = f.session.edit_cursor();
        let undo = f.session.history_state().undo_len;
        let request = action(&mut f, asset, &forged).await;
        let result = accept(
            &mut f,
            ProjectCommand::ApplySemanticAction { asset, request },
        )
        .await;
        assert_ne!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{mismatch}"
        );
        let after = f
            .session
            .read_domain_document(&f.principal, asset)
            .await
            .unwrap();
        assert_eq!(after.bytes, before.bytes);
        assert_eq!(after.revision, before.revision);
        assert_eq!(after.dirty, before.dirty);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.session.history_state().undo_len, undo);
    }
    let request = action(&mut f, asset, &entry).await;
    let history = f.session.history_state().undo_len;
    expect_applied(
        accept(
            &mut f,
            ProjectCommand::ApplySemanticAction { asset, request },
        )
        .await,
    );
    assert_eq!(f.session.history_state().undo_len, history + 1);
    let authored = decode_program(
        &f.session
            .read_domain_document(&f.principal, asset)
            .await
            .unwrap()
            .bytes,
    )
    .unwrap();
    assert_eq!(
        authored
            .attachment
            .inline_definition()
            .unwrap()
            .library_imports[0]
            .package_source,
        entry.package_source
    );
    expect_applied(accept(&mut f, ProjectCommand::Undo).await);
    assert!(
        decode_program(
            &f.session
                .read_domain_document(&f.principal, asset)
                .await
                .unwrap()
                .bytes
        )
        .unwrap()
        .attachment
        .inline_definition()
        .unwrap()
        .library_imports
        .is_empty()
    );
    expect_applied(accept(&mut f, ProjectCommand::Redo).await);
    assert_eq!(
        decode_program(
            &f.session
                .read_domain_document(&f.principal, asset)
                .await
                .unwrap()
                .bytes
        )
        .unwrap(),
        authored
    );
    let before = authored.attachment.inline_definition().unwrap();
    let mut remapped = before.clone();
    let target_project: db::ProjectId = f.ids.generate();
    remap_package_sources(
        &mut remapped,
        &ProjectDocumentIdentityMap {
            destination_project: Some(target_project),
            ..Default::default()
        },
    );
    assert_eq!(remapped.library_imports[0].package_source, None);
    assert_eq!(remapped.graphs, before.graphs);
    let target_asset = f.ids.generate();
    let target_revision = f.ids.generate();
    let mut remapped = before.clone();
    remap_package_sources(
        &mut remapped,
        &ProjectDocumentIdentityMap {
            destination_project: Some(target_project),
            assets: BTreeMap::from([(source.asset, target_asset)]),
            revisions: BTreeMap::from([(
                (source.asset, source.revision.unwrap()),
                target_revision,
            )]),
        },
    );
    assert_eq!(
        remapped.library_imports[0].package_source,
        Some(LibraryPackageSource {
            project: target_project.into_raw(),
            asset: target_asset.into_raw(),
            revision: target_revision.into_raw()
        })
    );
    let save = f.request(ProjectCommand::SaveAll);
    let saved = f
        .session
        .save_all_in_session(&save, f.session.edit_cursor())
        .await;
    assert_eq!(
        saved.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        saved.command.diagnostics
    );
    let mut reopened = ProjectResourceSession::open(
        f.session.into_storage(),
        ProjectAccessMode::Writable,
        cell_id::SequenceIdGenerator::new(88_410_000),
        Default::default(),
    )
    .await
    .unwrap();
    reopened
        .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
        .unwrap();
    reopened
        .register_domain_adapter(Arc::new(
            function_package_adapter::FunctionPackageProjectAdapter,
        ))
        .unwrap();
    let reopened = reopened
        .read_domain_document(&f.principal, asset)
        .await
        .unwrap();
    assert_eq!(decode_program(&reopened.bytes).unwrap(), authored);
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn exact_author_source_is_authorized_atomic_and_retained_by_history() {
    pollster::block_on(authorized_source_authoring());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn exact_author_source_is_authorized_atomic_and_retained_by_history() {
    authorized_source_authoring().await;
}

fn archive_with_different_module(bytes: &[u8]) -> Vec<u8> {
    use cell_blueprint_function_wasm::{
        pack::pack_library,
        package::{PackageFile, read_zip, write_zip},
    };
    let package = read_zip(bytes).unwrap();
    let modules = package
        .modules()
        .iter()
        .map(|(path, module)| {
            let mut bytes = module.bytes().to_vec();
            // Valid ordinary WASM custom section: implementation bytes differ while
            // static library identity and callable contract remain exactly the same.
            bytes.extend_from_slice(&[0, 7, 5, b'b', b'u', b'i', b'l', b'd', 1]);
            PackageFile::new(path, bytes)
        })
        .collect();
    let license = &package.manifest().license;
    let rebuilt = pack_library(
        modules,
        PackageFile::new(license, package.files()[license].clone()),
        vec![],
    )
    .unwrap();
    assert_eq!(rebuilt.library(), package.library());
    assert_ne!(rebuilt.digest(), package.digest());
    write_zip(&rebuilt).unwrap()
}

async fn multiple_exact_sources() {
    let archive = package_tests::archive(false);
    let alternative = archive_with_different_module(&archive);
    let mut f = Fixture::new(89_310_000).await;
    f.session
        .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
        .unwrap();
    let project = f.session.state().catalog.project_id;
    let mut entries = Vec::new();
    for (name, bytes) in [
        ("A.cellfunclib", archive.as_slice()),
        ("B.cellfunclib", archive.as_slice()),
        ("OtherBuild.cellfunclib", alternative.as_slice()),
    ] {
        let plan = f.prepare_named(bytes, name).await;
        let identity = *plan.imported_assets().values().next().unwrap();
        let cursor = f.session.edit_cursor();
        expect_applied(f.session.accept_prepared_in_session(plan, cursor).await);
        let document =
            function_package_document::FunctionPackageDocument::from_archive(bytes).unwrap();
        entries.push(
            document
                .catalog_entries(LibraryPackageSource {
                    project: project.into_raw(),
                    asset: identity.asset.into_raw(),
                    revision: identity.revision.unwrap().into_raw(),
                })
                .unwrap()
                .remove(0),
        );
    }
    assert_eq!(entries[0].reference, entries[1].reference);
    assert_ne!(entries[0].package_source, entries[1].package_source);
    assert_eq!(entries[0].library, entries[2].library);
    assert_ne!(
        entries[0].reference.implementation,
        entries[2].reference.implementation
    );
    let save = f.request(ProjectCommand::SaveAll);
    let result = f
        .session
        .save_all_in_session(&save, f.session.edit_cursor())
        .await;
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.command.diagnostics
    );
    expect_applied(
        accept(
            &mut f,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: "Caller.bp".into(),
                kind: db::AssetKind::Blueprint,
            },
        )
        .await,
    );
    let asset = f
        .session
        .state()
        .catalog
        .assets
        .values()
        .find(|asset| asset.kind == db::AssetKind::Blueprint)
        .unwrap()
        .id;
    for index in [0, 1, 2, 0] {
        let request = action(&mut f, asset, &entries[index]).await;
        expect_applied(
            accept(
                &mut f,
                ProjectCommand::ApplySemanticAction { asset, request },
            )
            .await,
        );
    }
    let copy = f
        .session
        .read_domain_document(&f.principal, asset)
        .await
        .unwrap();
    let before = decode_program(&copy.bytes).unwrap();
    let definition = before.attachment.inline_definition().unwrap();
    assert_eq!(
        definition.library_imports.len(),
        3,
        "same exact source reuses its import; other sources coexist"
    );
    let nodes: Vec<_> = definition
        .graph(before.main_graph)
        .unwrap()
        .nodes
        .iter()
        .filter(|node| matches!(node.property, NodeProperty::LibraryCall(_)))
        .collect();
    assert_eq!(nodes.len(), 4);
    for (node, index) in nodes.iter().zip([0, 1, 2, 0]) {
        let NodeProperty::LibraryCall(property) = &node.property else {
            unreachable!()
        };
        let (import, _, reference) = definition.library_callable(property).unwrap();
        assert_eq!(import.package_source, entries[index].package_source);
        assert_eq!(reference, &entries[index].reference);
    }
    // Even the structural reducer rejects a different module under the same
    // exact import source; it cannot rewrite or silently replace earlier calls.
    let mut candidate = definition.clone();
    let unchanged = candidate.clone();
    let mut forged = entries[0].clone();
    if let ImplementationRef::Wasm { module_digest, .. } = &mut forged.reference.implementation {
        *module_digest = format!("sha256:{}", "f".repeat(64));
    }
    assert!(create_call(&mut candidate, before.main_graph, forged, [0., 0.]).is_err());
    assert_eq!(candidate, unchanged);

    // A genuine cross-project clipboard carries no access grant. Normalization
    // clears the foreign source but must not collide with the bound A import.
    let payload = blueprint_editor::copy_blueprint_fragment_for_definition(
        definition,
        before.main_graph,
        &[nodes[0].id, nodes[1].id],
    )
    .unwrap();
    let mut foreign: serde_json::Value = serde_json::from_str(&payload).unwrap();
    let foreign_project = serde_json::to_value(f.ids.next_raw()).unwrap();
    for import in foreign["library_imports"].as_array_mut().unwrap() {
        import["package_source"]["project"] = foreign_project.clone();
    }
    let mut request = action(&mut f, asset, &entries[0]).await;
    request.operation = "blueprint.fragment_paste".parse().unwrap();
    request.arguments = BTreeMap::from([
        (
            "blueprint.payload".parse().unwrap(),
            SemanticValue::Text(foreign.to_string()),
        ),
        (
            "blueprint.offset_x".parse().unwrap(),
            SemanticValue::Number(20.),
        ),
        (
            "blueprint.offset_y".parse().unwrap(),
            SemanticValue::Number(20.),
        ),
    ]);
    expect_applied(
        accept(
            &mut f,
            ProjectCommand::ApplySemanticAction { asset, request },
        )
        .await,
    );
    let authored = decode_program(
        &f.session
            .read_domain_document(&f.principal, asset)
            .await
            .unwrap()
            .bytes,
    )
    .unwrap();
    let after = authored.attachment.inline_definition().unwrap();
    assert_eq!(after.library_imports.len(), 4);
    assert_eq!(&after.library_imports[..3], &definition.library_imports);
    let previous_nodes = &definition.graph(before.main_graph).unwrap().nodes;
    let after_nodes = &after.graph(before.main_graph).unwrap().nodes;
    assert_eq!(
        &after_nodes[..previous_nodes.len()],
        previous_nodes.as_slice()
    );
    assert_eq!(after_nodes.len(), previous_nodes.len() + 2);
    let unresolved: Vec<_> = after_nodes[previous_nodes.len()..]
        .iter()
        .map(|node| {
            let NodeProperty::LibraryCall(property) = &node.property else {
                unreachable!()
            };
            assert_eq!(
                after.library_callable(property).unwrap().0.package_source,
                None
            );
            property.import
        })
        .collect();
    assert_eq!(
        unresolved[0], unresolved[1],
        "foreign copies of the same package share one unresolved import"
    );
    let pasted = after_nodes.last().unwrap();
    let NodeProperty::LibraryCall(property) = &pasted.property else {
        unreachable!()
    };
    assert_eq!(
        after.library_callable(property).unwrap().0.package_source,
        None
    );
    assert_ne!(pasted.id, nodes[0].id);
    assert_ne!(pasted.pins, nodes[0].pins);
    assert_eq!(pasted.dynamic_pins, nodes[0].dynamic_pins);
    expect_applied(accept(&mut f, ProjectCommand::Undo).await);
    assert_eq!(
        decode_program(
            &f.session
                .read_domain_document(&f.principal, asset)
                .await
                .unwrap()
                .bytes
        )
        .unwrap(),
        before
    );
    expect_applied(accept(&mut f, ProjectCommand::Redo).await);
    let save = f.request(ProjectCommand::SaveAll);
    let saved = f
        .session
        .save_all_in_session(&save, f.session.edit_cursor())
        .await;
    assert_eq!(
        saved.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        saved.command.diagnostics
    );
    let mut reopened = ProjectResourceSession::open(
        f.session.into_storage(),
        ProjectAccessMode::Writable,
        cell_id::SequenceIdGenerator::new(89_410_000),
        Default::default(),
    )
    .await
    .unwrap();
    reopened
        .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
        .unwrap();
    reopened
        .register_domain_adapter(Arc::new(FunctionPackageProjectAdapter))
        .unwrap();
    let reopened = reopened
        .read_domain_document(&f.principal, asset)
        .await
        .unwrap();
    assert_eq!(
        decode_program(&reopened.bytes).unwrap(),
        authored,
        "all independent sources, local IDs and pins survive cold reopen"
    );
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn independent_exact_sources_and_foreign_placeholders_coexist_through_project_commands() {
    pollster::block_on(multiple_exact_sources());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn independent_exact_sources_and_foreign_placeholders_coexist_through_project_commands() {
    multiple_exact_sources().await;
}

async fn read_program(f: &Fixture, asset: db::AssetId) -> BlueprintProgramDocument {
    decode_program(
        &f.session
            .read_domain_document(&f.principal, asset)
            .await
            .unwrap()
            .bytes,
    )
    .unwrap()
}
async fn author_kind(
    f: &mut Fixture,
    asset: db::AssetId,
    kind: author_commands::BlueprintEditKind,
) -> ProjectSessionEditResult {
    let copy = f
        .session
        .read_domain_document(&f.principal, asset)
        .await
        .unwrap();
    let program = decode_program(&copy.bytes).unwrap();
    let definition = program.attachment.inline_definition().unwrap();
    let graph = GraphTarget::Definition {
        definition: definition.id,
        graph: program.main_graph,
    };
    let projection =
        BlueprintEditor::from_graph_data(definition.graph(program.main_graph).unwrap()).unwrap();
    let plan =
        author_commands::BlueprintAuthorPlan::from_kind_for_graph(asset, graph, &projection, kind)
            .unwrap()
            .unwrap();
    let request = SemanticActionRequest {
        request_id: f.ids.generate(),
        target: plan.target,
        operation: plan.operation.parse().unwrap(),
        arguments: plan.arguments,
        expected_revision: Some(copy.revision),
        dry_run: false,
    };
    accept(f, ProjectCommand::ApplySemanticAction { asset, request }).await
}
async fn save_and_reopen(mut f: Fixture, asset: db::AssetId) -> Fixture {
    let saved = read_program(&f, asset).await;
    let command = f.request(ProjectCommand::SaveAll);
    let result = f
        .session
        .save_all_in_session(&command, f.session.edit_cursor())
        .await;
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.command.diagnostics
    );
    let seed = 99_810_000 + u128::from(f.session.edit_cursor().seq) * 1_000_000;
    let mut session = ProjectResourceSession::open(
        f.session.into_storage(),
        ProjectAccessMode::Writable,
        cell_id::SequenceIdGenerator::new(seed),
        Default::default(),
    )
    .await
    .unwrap();
    session
        .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(FunctionPackageProjectAdapter))
        .unwrap();
    let result = Fixture {
        session,
        principal: f.principal,
        ids: f.ids,
    };
    assert_eq!(read_program(&result, asset).await, saved);
    result
}
fn can_compile(program: &BlueprintProgramDocument, catalog: &[LibraryCatalogEntry]) -> bool {
    let definition = program.attachment.inline_definition().unwrap();
    let mut ids = cell_id::SequenceIdGenerator::new(98_910_000);
    let owner = blueprint::SourceOwner {
        project: ids.next_raw(),
        resource: ids.next_raw(),
        definition: definition.id,
    };
    compile_definition(CompileDefinitionInput {
        owner,
        definition,
        library_catalog: catalog,
        source: blueprint::DefinitionSourceKey {
            definition: definition.id,
            resource: blueprint::FrozenResourceRef {
                project: owner.project,
                resource: owner.resource,
                kind: blueprint::ResourceKind::Blueprint,
                version: blueprint::ResourceVersion::Author {
                    project_revision: 1,
                    document_revision: 1,
                    fingerprint: [1; 32],
                },
            },
        },
        required_bindings: &BTreeMap::new(),
        imports: &BTreeMap::new(),
        host_specs: &[],
        module: CompileModuleKind::Blueprint {
            main_graph: program.main_graph,
        },
    })
    .is_ok()
}
fn archive_with_changed_default() -> Vec<u8> {
    use cell_blueprint_function_wasm::{
        pack::pack_library,
        package::{PackageFile, write_zip},
    };
    let mut section = package_tests::wasm_fixture::section();
    section.library.functions[0].inputs[0].default =
        Some(blueprint_definition::AuthorValue::Number(7.));
    section.entries[0].contract_digest =
        cell_blueprint_function::contract_digest(&section.library, "lerp").unwrap();
    let module = package_tests::wasm_fixture::module(package_tests::wasm_fixture::Options {
        section_bytes: Some(section.canonical_bytes().unwrap()),
        ..Default::default()
    });
    write_zip(
        &pack_library(
            vec![PackageFile::new("code/math.wasm", module)],
            PackageFile::new("license.txt", b"fixture license\n".to_vec()),
            vec![],
        )
        .unwrap(),
    )
    .unwrap()
}
async fn placeholder_repair_and_upgrade() {
    use author_commands::BlueprintEditKind as Edit;
    let bytes = package_tests::archive(false);
    let descriptor = FunctionPackageDocument::from_archive(&bytes).unwrap();
    let mut f = Fixture::new(99_310_000).await;
    f.session
        .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
        .unwrap();
    let project = f.session.state().catalog.project_id;
    let mut unresolved = descriptor
        .catalog_entries(LibraryPackageSource {
            project: project.into_raw(),
            asset: f.ids.next_raw(),
            revision: f.ids.next_raw(),
        })
        .unwrap()
        .remove(0);
    unresolved.package_source = None;
    expect_applied(
        accept(
            &mut f,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: "Missing.bp".into(),
                kind: db::AssetKind::Blueprint,
            },
        )
        .await,
    );
    let asset = f
        .session
        .state()
        .catalog
        .assets
        .values()
        .find(|a| a.kind == db::AssetKind::Blueprint)
        .unwrap()
        .id;
    for _ in 0..2 {
        let request = action(&mut f, asset, &unresolved).await;
        expect_applied(
            accept(
                &mut f,
                ProjectCommand::ApplySemanticAction { asset, request },
            )
            .await,
        );
    }
    let initial = read_program(&f, asset).await;
    let definition = initial.attachment.inline_definition().unwrap();
    let nodes: Vec<_> = definition
        .graph(initial.main_graph)
        .unwrap()
        .nodes
        .iter()
        .filter(|node| matches!(node.property, NodeProperty::LibraryCall(_)))
        .cloned()
        .collect();
    let first = nodes[0].id;
    let second = nodes[1].id;
    let port = derive_port_id(
        unresolved.library.namespace,
        "lerp",
        CallablePortRole::Input,
        "a",
    )
    .unwrap();
    expect_applied(
        author_kind(
            &mut f,
            asset,
            Edit::SetProperty {
                node: first,
                name: "blueprint.library_input".into(),
                value: SemanticValue::Object(BTreeMap::from([
                    (
                        "library.field".parse().unwrap(),
                        SemanticValue::Text(port.to_string()),
                    ),
                    (
                        "library.value".parse().unwrap(),
                        SemanticValue::Number(23.5),
                    ),
                ])),
            },
        )
        .await,
    );
    let pin = |node: &blueprint_definition::NodeData, key: &str| {
        node.pins[node
            .dynamic_pins
            .iter()
            .position(|pin| pin.id.as_ref() == key)
            .unwrap()]
    };
    expect_applied(
        author_kind(
            &mut f,
            asset,
            Edit::Connect {
                from_node: first,
                from_pin: pin(&nodes[0], "completed"),
                to_node: second,
                to_pin: pin(&nodes[1], "exec"),
            },
        )
        .await,
    );
    expect_applied(
        author_kind(
            &mut f,
            asset,
            Edit::Move {
                node: first,
                position: math::Vec2::new(180., 220.),
            },
        )
        .await,
    );
    let missing = read_program(&f, asset).await;
    assert!(!can_compile(&missing, &[]));
    f = save_and_reopen(f, asset).await;
    assert_eq!(
        read_program(&f, asset).await,
        missing,
        "unresolved node data, pins, edges and layout survive cold reopen without a package"
    );
    let mut installed = Vec::new();
    for (path, archive) in [
        ("Exact.cellfunclib", bytes.clone()),
        (
            "NewBuild.cellfunclib",
            archive_with_different_module(&bytes),
        ),
        (
            "ChangedContract.cellfunclib",
            archive_with_changed_default(),
        ),
    ] {
        let prepared = f.prepare_named(&archive, path).await;
        let identity = *prepared.imported_assets().values().next().unwrap();
        let cursor = f.session.edit_cursor();
        expect_applied(f.session.accept_prepared_in_session(prepared, cursor).await);
        installed.push(
            FunctionPackageDocument::from_archive(&archive)
                .unwrap()
                .catalog_entries(LibraryPackageSource {
                    project: project.into_raw(),
                    asset: identity.asset.into_raw(),
                    revision: identity.revision.unwrap().into_raw(),
                })
                .unwrap()
                .remove(0),
        );
    }
    let rebind =
        |entry: &LibraryCatalogEntry, old: &LibraryCatalogEntry, mode| Edit::RebindLibraryCall {
            node: first,
            expected_reference: old.reference.clone(),
            expected_source: old.package_source,
            source: entry.package_source.unwrap(),
            mode,
        };
    for (target, mode) in [
        (&installed[1], LibraryRebindMode::RestoreExact),
        (&installed[2], LibraryRebindMode::CompatibleUpgrade),
    ] {
        let cursor = f.session.edit_cursor();
        let history = f.session.history_state();
        let failed = author_kind(&mut f, asset, rebind(target, &unresolved, mode)).await;
        assert_ne!(failed.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(read_program(&f, asset).await, missing);
    }
    let history = f.session.history_state().undo_len;
    expect_applied(
        author_kind(
            &mut f,
            asset,
            rebind(&installed[0], &unresolved, LibraryRebindMode::RestoreExact),
        )
        .await,
    );
    assert_eq!(f.session.history_state().undo_len, history + 1);
    let restored = read_program(&f, asset).await;
    let restored_definition = restored.attachment.inline_definition().unwrap();
    let missing_definition = missing.attachment.inline_definition().unwrap();
    assert_eq!(
        restored_definition.graphs, missing_definition.graphs,
        "restoration preserves all nodes, PinIds, values, edges and presentation"
    );
    assert_eq!(restored_definition.library_imports.len(), 1);
    assert_eq!(
        restored_definition.library_imports[0].package_source,
        installed[0].package_source
    );
    assert_eq!(
        restored_definition.library_imports[0].callables,
        missing_definition.library_imports[0].callables
    );
    assert!(can_compile(&restored, &[installed[0].clone()]));
    // A published/accepted exact source cannot silently become an orphan through
    // ordinary Project deletion. Missing executable availability is distinct from
    // corrupt Catalog metadata, which requires Project recovery.
    let bound_asset = db::AssetId::from_raw(installed[0].package_source.unwrap().asset);
    let cursor = f.session.edit_cursor();
    let removed = accept(
        &mut f,
        ProjectCommand::DeleteEntries {
            targets: vec![ProjectEntryRef::Asset { id: bound_asset }],
        },
    )
    .await;
    assert_ne!(removed.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(f.session.edit_cursor(), cursor);
    assert!(f.session.state().catalog.assets.contains_key(&bound_asset));
    assert_eq!(read_program(&f, asset).await, restored);
    assert!(
        !can_compile(&restored, &[]),
        "a retained Some source is not an executable implementation"
    );
    let stale = author_kind(
        &mut f,
        asset,
        rebind(
            &installed[1],
            &unresolved,
            LibraryRebindMode::CompatibleUpgrade,
        ),
    )
    .await;
    assert_ne!(stale.status, ProjectSessionEditStatus::AcceptedInSession);
    expect_applied(
        author_kind(
            &mut f,
            asset,
            rebind(
                &installed[1],
                &installed[0],
                LibraryRebindMode::CompatibleUpgrade,
            ),
        )
        .await,
    );
    let upgraded = read_program(&f, asset).await;
    assert_eq!(
        upgraded.attachment.inline_definition().unwrap().graphs,
        restored_definition.graphs
    );
    assert_eq!(
        upgraded
            .attachment
            .inline_definition()
            .unwrap()
            .library_imports[0]
            .package_source,
        installed[1].package_source
    );
    assert!(can_compile(&upgraded, &[installed[1].clone()]));
    expect_applied(accept(&mut f, ProjectCommand::Undo).await);
    assert_eq!(read_program(&f, asset).await, restored);
    expect_applied(accept(&mut f, ProjectCommand::Redo).await);
    assert_eq!(read_program(&f, asset).await, upgraded);
    f = save_and_reopen(f, asset).await;
    assert_eq!(read_program(&f, asset).await, upgraded);
    expect_applied(
        author_kind(
            &mut f,
            asset,
            Edit::Move {
                node: first,
                position: math::Vec2::new(280., 320.),
            },
        )
        .await,
    );
    let retained = read_program(&f, asset).await;
    assert_eq!(
        retained
            .attachment
            .inline_definition()
            .unwrap()
            .library_imports,
        upgraded
            .attachment
            .inline_definition()
            .unwrap()
            .library_imports
    );
    assert!(!can_compile(&retained, &[]));
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn missing_package_restore_and_compatible_upgrade_keep_author_state_and_undo() {
    pollster::block_on(placeholder_repair_and_upgrade());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn missing_package_restore_and_compatible_upgrade_keep_author_state_and_undo() {
    placeholder_repair_and_upgrade().await;
}
