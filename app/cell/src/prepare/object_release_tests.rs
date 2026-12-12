//! The published sample calls create and advance, leaving read_angle unrequested.
//! Use the same saved Blueprint with the Rust and C implementations separately.
use super::*;

#[test]
#[ignore = "requires a saved four-stroke .cellapp via CELL_OBJECT_RELEASE"]
fn object_release_grants_only_required_entries_of_the_verified_module() {
    let path = std::path::PathBuf::from(std::env::var_os("CELL_OBJECT_RELEASE").unwrap());
    let package = crate::package::open_file(&path, "", &crate::native::capabilities()).unwrap();
    package.verify_all().unwrap();
    let registry = cell_ui_eui::author_registry();
    let prepare = |allow_external_functions| {
        pollster::block_on(package.prepare_player(
            &registry,
            ExecutionPolicy {
                allow_external_functions,
            },
        ))
    };
    assert!(prepare(false).err().unwrap().contains("未授权外部函数执行"));
    let input = prepare(true).unwrap();
    input.validate_installation().unwrap();
    let lease = input.installation.as_ref().unwrap();
    assert_eq!(lease.content_id(), *package.manifest.content_id.as_bytes());
    let implementations = &input.function_libraries.implementations;
    assert_eq!(implementations.len(), 2);
    assert!(Arc::ptr_eq(
        &implementations[0].module,
        &implementations[1].module
    ));
    let module = &implementations[0].module;
    let object = module.object_module().unwrap();
    let source = implementations[0].entry.package_source.unwrap();
    let key = ResourceKey {
        source_project: db::ProjectId::from_raw(source.project),
        asset: db::AssetId::from_raw(source.asset),
        revision: db::AssetRevisionId::from_raw(source.revision),
    };
    let LoadedDomain::FunctionPackage(archive) = &package.resources[&key].domain else {
        panic!("published function archive missing")
    };
    let calls = &input.programs[&input.frozen.root].required_library_calls;
    assert_eq!(calls.len(), 2);
    for call in calls {
        let implementation = input.function_libraries.resolve(call).unwrap();
        let name = call.spec().id.as_str();
        assert!(matches!(name, "create" | "advance"));
        assert_eq!(call.package_source(), Some(source));
        assert_eq!(call.reference(), &archive.callable_ref(name).unwrap());
        assert_eq!(implementation.module.digest(), object.digest());
        let mut wrong_source = source;
        wrong_source.revision = source.asset;
        let redirected = call
            .as_ref()
            .clone()
            .with_package_source(Some(wrong_source))
            .unwrap();
        assert!(input.function_libraries.resolve(&redirected).is_err());
        let mut other = implementation.entry.clone();
        let ImplementationRef::Wasm { entry_key, .. } = &mut other.reference.implementation else {
            panic!("object method must be external")
        };
        assert_eq!(object.manifest().nodes[*entry_key as usize].id, name);
        *entry_key ^= 1;
        assert!(FunctionExecutionGrant::approved_for_installation(lease, &other).is_err());
        // A package-scoped grant cannot be promoted to a general node host grant.
        assert!(UnifiedNodeV2Host::new(Default::default(), implementation.grant.clone()).is_err());
    }
    let unrequested = input
        .library_catalog
        .iter()
        .find(|entry| {
            entry.package_source == Some(source)
                && entry.reference.identity.function_id == "read_angle"
        })
        .unwrap();
    assert!(FunctionExecutionGrant::approved_for_installation(lease, unrequested).is_err());
    let mut swapped = (*input.function_libraries).clone();
    swapped.implementations[0].grant = implementations[1].grant.clone();
    let call = calls
        .iter()
        .find(|call| call.reference() == &implementations[0].entry.reference)
        .unwrap();
    assert_eq!(
        swapped.resolve(call).err().unwrap().kind,
        blueprint::LibraryCallErrorKind::Permission
    );

    let next = prepare(true).unwrap();
    assert_ne!(
        lease.generation(),
        next.installation.as_ref().unwrap().generation()
    );
    lease.revoke();
    assert!(input.validate_installation().is_err());
    for call in calls {
        assert!(input.function_libraries.resolve(call).is_err());
        assert!(next.function_libraries.resolve(call).is_ok());
    }
}

#[test]
#[ignore = "requires a saved four-stroke .cellapp via CELL_OBJECT_RELEASE"]
fn inspection_rejects_rehashed_container_with_another_valid_archive() {
    use cell_release::{ChunkInput, ReleaseReader, SliceSource, encode_package};

    let path = std::path::PathBuf::from(std::env::var_os("CELL_OBJECT_RELEASE").unwrap());
    let capabilities = crate::native::capabilities();
    let package = crate::package::open_file(&path, "", &capabilities).unwrap();
    let descriptor = &package
        .manifest
        .resources
        .iter()
        .find(|record| record.kind == "blueprint_function_package")
        .unwrap()
        .runtime_descriptor_chunk;
    let context = Default::default();
    let inputs = package
        .manifest
        .chunks
        .iter()
        .map(|record| ChunkInput {
            id: record.id.clone(),
            role: record.role.clone(),
            codec: record.codec.clone(),
            bytes: if &record.id == descriptor {
                include_bytes!(
                    "../../../../blueprint_function_wasm/fixtures/function-library-probe.cellfn"
                )
                .to_vec()
            } else {
                package
                    .reader
                    .read_chunk(&record.id, &context)
                    .unwrap()
                    .to_vec()
            },
        })
        .collect();
    let bytes = encode_package(package.manifest, inputs, &Default::default(), &context).unwrap();
    let reader = ReleaseReader::open(
        SliceSource(&bytes),
        0,
        bytes.len() as u64,
        Default::default(),
        &context,
    )
    .unwrap();
    reader.verify_all(&context).unwrap();
    let error = crate::package::load(reader, "", &capabilities)
        .err()
        .unwrap();
    assert!(
        error.contains("外部调用与发行归档中的实现或合同不一致"),
        "{error}"
    );
}
