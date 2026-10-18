//! Official Project imports/author Commands/compiler -> exact Task resolver.
//! This test does not launch a helper or claim an application window run.
use super::function_library_tests::{prepare_external_program, static_pin};
use super::*;
use crate::frozen_function_input::{FunctionExecutionGrant, PreparedFunctionLibraries};
use blueprint::{CompiledLibraryCall, LibraryCallErrorKind};
use cell_blueprint_function::{CallablePortRole, ImplementationRef, derive_port_id};
use cell_id::IdGenerator;
fn call(
    controller: &mut ProjectController,
    entry: blueprint_editor::LibraryCatalogEntry,
) -> NodeId {
    let input_fields = ["a", "b"].map(|key| {
        derive_port_id(
            entry.library.namespace,
            &entry.reference.identity.function_id,
            CallablePortRole::Input,
            key,
        )
        .unwrap()
    });
    let before = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|node| node.id)
        .collect::<Vec<_>>();
    edit(
        controller,
        BlueprintEditKind::CreateLibraryCall {
            entry,
            position: math::Vec2::new(200.0, 160.0),
        },
    );
    let node = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|node| !before.contains(&node.id))
        .unwrap()
        .id;
    // The imported lerp requires a/b; only t has a package default. Configure
    // the real author input overrides instead of bypassing compiler validation.
    for (field, value) in input_fields.into_iter().zip([10.0, 20.0]) {
        edit(
            controller,
            BlueprintEditKind::SetProperty {
                node,
                name: "blueprint.library_input".into(),
                value: SemanticValue::Object(BTreeMap::from([
                    (
                        "library.field".parse().unwrap(),
                        SemanticValue::Text(field.to_string()),
                    ),
                    (
                        "library.value".parse().unwrap(),
                        SemanticValue::Number(value),
                    ),
                ])),
            },
        );
    }
    node
}
fn connect(
    controller: &mut ProjectController,
    from: NodeId,
    output: &str,
    to: NodeId,
    input: &str,
) {
    let from_pin = static_pin(controller, from, output);
    let to_pin = static_pin(controller, to, input);
    edit(
        controller,
        BlueprintEditKind::Connect {
            from_node: from,
            from_pin,
            to_node: to,
            to_pin,
        },
    );
}
fn prepared_two_sources() -> (tempfile::TempDir, Arc<crate::run_compile::PreparedRunInput>) {
    let (directory, mut controller, asset) = fixture();
    // Keep the actual default event entry while removing the unrelated sample
    // graph through Project Commands, including its edges and presentation.
    let snapshot = controller.blueprint_snapshot().unwrap();
    let ready = snapshot
        .document
        .nodes
        .iter()
        .find(|node| node.template == blueprint_editor::NodeTemplate::BeginPlay)
        .unwrap()
        .id;
    let sample = snapshot
        .document
        .nodes
        .iter()
        .filter(|node| node.id != ready)
        .map(|node| node.id)
        .collect::<Vec<_>>();
    if !sample.is_empty() {
        edit(
            &mut controller,
            BlueprintEditKind::DeleteMany { nodes: sample },
        );
    }
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .iter()
            .map(|node| node.id)
            .collect::<Vec<_>>(),
        vec![ready]
    );
    let project = controller.current_project_id().unwrap();
    for name in ["SourceA.cellfn", "SourceB.cellfn"] {
        let (_, revision, _) = controller.application_run_source().unwrap();
        let outcome = controller.import_function_package(
            crate::function_package_picker::SelectedFunctionPackage {
                project,
                destination: ProjectEntryRef::Project { id: project },
                revision,
                name: name.into(),
                bytes: include_bytes!(
                    "../../../../blueprint_function_wasm/fixtures/function-library-probe.cellfn"
                )
                .to_vec(),
            },
        );
        assert!(outcome.error_code.is_none(), "{outcome:?}");
        settle(&mut controller);
    }
    let (_, revision, _) = controller.application_run_source().unwrap();
    let packages = pollster::block_on(
        crate::function_library_catalog::read_project_function_catalog(
            controller.session.as_ref().unwrap().as_ref(),
            project,
            revision,
            Default::default(),
        ),
    )
    .unwrap();
    assert_eq!(packages.len(), 2);
    let a = packages[0]
        .entries
        .iter()
        .find(|entry| entry.reference.identity.function_id == "lerp")
        .unwrap()
        .clone();
    let b = packages[1]
        .entries
        .iter()
        .find(|entry| entry.reference.identity.function_id == "lerp")
        .unwrap()
        .clone();
    assert_eq!(
        a.reference, b.reference,
        "same original package/module/entry/contract"
    );
    assert_eq!(a.library, b.library);
    assert_ne!(
        a.package_source.unwrap().asset,
        b.package_source.unwrap().asset
    );
    assert_ne!(
        a.package_source.unwrap().revision,
        b.package_source.unwrap().revision
    );
    let first = call(&mut controller, a);
    let second = call(&mut controller, b);
    connect(&mut controller, ready, "then", first, "exec");
    connect(&mut controller, first, "completed", second, "exec");
    let prepared = prepare_external_program(&controller, asset, true).unwrap();
    drop(controller);
    (directory, prepared)
}
fn bindings(prepared: &crate::run_compile::PreparedRunInput) -> Vec<Arc<CompiledLibraryCall>> {
    prepared
        .programs
        .values()
        .flat_map(|program| &program.required_library_calls)
        .filter(|call| {
            matches!(
                call.reference().implementation,
                ImplementationRef::Wasm { .. }
            )
        })
        .cloned()
        .collect()
}
#[test]
fn c3_formal_duplicate_package_compiler_and_task_resolver_keep_exact_asset_revision() {
    let (_directory, prepared) = prepared_two_sources();
    let calls = bindings(&prepared);
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].reference(), calls[1].reference());
    assert_ne!(
        calls[0], calls[1],
        "runtime identity includes compiler-resolved source"
    );
    let libraries = &prepared.function_libraries;
    assert_eq!(libraries.implementations.len(), 2);
    assert!(
        Arc::ptr_eq(
            &libraries.implementations[0].module,
            &libraries.implementations[1].module
        ),
        "immutable module cache can remain content addressed"
    );
    for call in &calls {
        assert_eq!(
            libraries.resolve(call).unwrap().entry.package_source,
            call.package_source()
        );
    }
    // Reverse the directory so source selection can never be explained by first-match order.
    let reversed = PreparedFunctionLibraries {
        implementations: libraries.implementations.iter().cloned().rev().collect(),
    };
    for call in &calls {
        assert_eq!(
            reversed.resolve(call).unwrap().entry.package_source,
            call.package_source()
        );
    }
}
#[test]
fn c3_actual_compiled_task_source_cannot_be_omitted_crossed_or_retargeted_to_another_lease() {
    let (_directory, prepared) = prepared_two_sources();
    let calls = bindings(&prepared);
    let mut libraries = (*prepared.function_libraries).clone();
    // Production approvals are (Project,digest), intentionally shared for these
    // aliases. Distinct leases below exercise the internal resolver defense;
    // they do not claim the public GUI currently grants permission per asset.
    for implementation in &mut libraries.implementations {
        implementation.grant = FunctionExecutionGrant::approved();
    }
    let requested = &calls[1];
    let source = requested.package_source().unwrap();
    let index = libraries
        .implementations
        .iter()
        .position(|implementation| implementation.entry.package_source == Some(source))
        .unwrap();
    libraries.implementations[index].grant.revoke();
    assert_eq!(
        libraries.resolve(requested).err().unwrap().kind,
        LibraryCallErrorKind::Permission
    );
    assert!(
        libraries.resolve(&calls[0]).is_ok(),
        "revoked source must not bind another active same-digest source"
    );
    let missing = requested
        .as_ref()
        .clone()
        .with_package_source(None)
        .unwrap();
    assert_eq!(
        libraries.resolve(&missing).err().unwrap().kind,
        LibraryCallErrorKind::Protocol
    );
    for field in 0..3 {
        let mut wrong = source;
        let id = cell_id::SystemIdGenerator.next_raw();
        match field {
            0 => wrong.project = id,
            1 => wrong.asset = id,
            _ => wrong.revision = id,
        }
        let crossed = requested
            .as_ref()
            .clone()
            .with_package_source(Some(wrong))
            .unwrap();
        assert!(libraries.resolve(&crossed).is_err());
    }
    let mut duplicate = (*prepared.function_libraries).clone();
    duplicate
        .implementations
        .push(duplicate.implementations[0].clone());
    let target = calls
        .iter()
        .find(|call| call.package_source() == duplicate.implementations[0].entry.package_source)
        .unwrap();
    assert_eq!(
        duplicate.resolve(target).err().unwrap().kind,
        LibraryCallErrorKind::Protocol
    );
}
