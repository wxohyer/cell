use blueprint_definition::{LibraryImport, LibraryImportId, function_library::*};
#[test]
fn resolved_wasm_profile_checks_actual_callable_without_reclassifying_unrelated_native_functions() {
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    let mut native = library.functions[0].clone();
    native.id = "native_only".into();
    library.functions[0].call_kind = CallableKind::Task;
    library.functions.push(native);
    library.validate(Default::default()).unwrap();
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: library.identity(),
            function_id: library.functions[0].id.clone(),
            contract_version: library.functions[0].version.clone(),
            contract_digest: format!("sha256:{}", "a".repeat(64)),
        },
        implementation: ImplementationRef::Wasm {
            package_digest: format!("sha256:{}", "b".repeat(64)),
            module_digest: format!("sha256:{}", "c".repeat(64)),
            entry_key: 0,
            abi_version: 1,
            profile: SCALAR_WASM_PROFILE.into(),
        },
    };
    reference
        .validate_against_library(
            &library,
            &reference.identity.contract_digest,
            Default::default(),
        )
        .unwrap();
    validate_wasm_callable_in_library(&library, &library.functions[0], SCALAR_WASM_PROFILE)
        .unwrap();
    assert!(
        validate_wasm_library_profile(&library, SCALAR_WASM_PROFILE).is_err(),
        "a complete WASM module cannot publish the unrelated Native Function"
    );
    LibraryImport {
        reference_owner: None,
        id: LibraryImportId::from_raw(library.namespace),
        library,
        callables: vec![reference],
        package_source: None,
    }
    .validate(Default::default())
    .unwrap();
}
