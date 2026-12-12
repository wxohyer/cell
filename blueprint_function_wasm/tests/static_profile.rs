mod common;
use cell_blueprint_function_wasm::{ModuleErrorKind, ValidatedModule};
use common::*;
use std::sync::Arc;

#[test]
fn one_sealed_module_admits_the_exact_same_raw_bytes_for_both_backends() {
    let bytes: Arc<[u8]> = module(Options::default()).into();
    let valid = ValidatedModule::validate(bytes.clone()).unwrap();
    assert!(Arc::ptr_eq(&bytes, valid.bytes()));
    assert_eq!(valid.section(), &section());
    assert_eq!(valid.entry("lerp").unwrap().entry_key, 0);
    assert!(valid.entry("other").is_none());
    let mut modified = bytes.to_vec();
    modified.extend_from_slice(&[0, 2, 1, b'x']);
    let also_valid = ValidatedModule::validate(modified.into()).unwrap();
    assert_ne!(
        valid.digest(),
        also_valid.digest(),
        "raw custom bytes participate in module identity"
    );
}

#[test]
fn v1_callable_modules_reject_other_abis_and_unified_node_profiles() {
    use cell_blueprint_function::node_v2::UNIFIED_NODE_V2_PROFILE;
    use cell_blueprint_function_wasm::unified_v2::ValidatedNodeV2Module;

    let valid = ValidatedModule::validate(module(Options::default()).into()).unwrap();
    assert_eq!(valid.section().abi_version, 1);
    assert_eq!(
        ValidatedNodeV2Module::validate(valid.bytes().clone())
            .unwrap_err()
            .kind,
        ModuleErrorKind::Section
    );
    for (profile, abi_version) in [
        ("cell.scalar.v1", 0),
        ("cell.scalar.v1", 2),
        (UNIFIED_NODE_V2_PROFILE, 1),
        (UNIFIED_NODE_V2_PROFILE, 2),
    ] {
        let mut metadata = section();
        metadata.profile = profile.into();
        metadata.abi_version = abi_version;
        let bytes = module(Options {
            section_bytes: Some(serde_json_canonicalizer::to_vec(&metadata).unwrap()),
            ..Default::default()
        });
        assert_eq!(
            ValidatedModule::validate(bytes.into()).unwrap_err().kind,
            ModuleErrorKind::Section,
            "{profile} ABI {abi_version}"
        );
    }
}

#[test]
fn profile_rejects_every_forbidden_boundary_before_any_instance_exists() {
    for vector in profile_rejection_vectors() {
        assert_static_rejection(&vector);
    }
}

#[test]
fn section_checks_actual_contract_canonical_bytes_uniqueness_and_task_policy() {
    let mut forged = section();
    forged.entries[0].contract_digest = format!("sha256:{}", "0".repeat(64));
    assert_eq!(
        forged.validate().unwrap_err().kind,
        ModuleErrorKind::Contract
    );
    let mut duplicate = section();
    duplicate.entries.push(duplicate.entries[0].clone());
    assert!(duplicate.validate().is_err());
    let mut pure_function = section();
    pure_function.library.functions[0].call_kind = cell_blueprint_function::CallableKind::Function;
    pure_function.entries[0].contract_digest =
        cell_blueprint_function::contract_digest(&pure_function.library, "lerp").unwrap();
    assert!(pure_function.validate().is_err());
    let noncanonical = serde_json::to_vec_pretty(&section()).unwrap();
    for options in [
        Options {
            section_bytes: Some(noncanonical),
            ..Default::default()
        },
        Options {
            duplicate_section: true,
            ..Default::default()
        },
        Options {
            custom_name: "cell.blueprint.functions.raw.v1".into(),
            ..Default::default()
        },
        Options {
            custom_name: "cell.unknown".into(),
            ..Default::default()
        },
    ] {
        assert!(ValidatedModule::validate(module(options).into()).is_err());
    }
    let mut value = serde_json::to_value(section()).unwrap();
    value["unknown"] = 1.into();
    assert!(
        cell_blueprint_function_wasm::ModuleSection::decode(
            &serde_json_canonicalizer::to_vec(&value).unwrap()
        )
        .is_err()
    );
    let duplicated_key = String::from_utf8(section().canonical_bytes().unwrap())
        .unwrap()
        .replacen(
            "\"schema_version\":1",
            "\"schema_version\":1,\"schema_version\":1",
            1,
        );
    assert!(
        cell_blueprint_function_wasm::ModuleSection::decode(duplicated_key.as_bytes()).is_err()
    );
}

#[test]
fn attacker_counts_are_rejected_before_collection_allocation() {
    for vector in attacker_count_rejection_vectors() {
        assert_static_rejection(&vector);
    }
}

#[test]
fn sealed_section_rejection_vectors_are_shared_with_runtime_probes() {
    for vector in section_rejection_vectors() {
        assert_static_rejection(&vector);
    }
}

#[test]
fn profile_faults_are_valid_core_modules_before_cell_admission_rules() {
    // A control check only: the production constructor still rejects these.
    // This prevents an ABI/import/start fixture from passing merely because a
    // function index or core-WASM signature was accidentally malformed.
    for vector in profile_rejection_vectors().into_iter().filter(|vector| {
        [
            "imports",
            "start",
            "wrong-signature",
            "extra-export",
            "memory-no-maximum",
            "table-over-limit",
            "simd",
            "externref-function",
        ]
        .contains(&vector.name)
    }) {
        wasmparser::Validator::new()
            .validate_all(&vector.bytes)
            .unwrap_or_else(|error| panic!("{} must remain valid core WASM: {error}", vector.name));
        assert_static_rejection(&vector);
    }
}
