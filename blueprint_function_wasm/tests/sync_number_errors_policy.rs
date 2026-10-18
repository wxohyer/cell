//! Original package/strict new profile and independent derived coverage tests.
//! Actual signal execution and pool retirement belong to Native/Web centre gates.
use cell_blueprint_function::{sync_number_errors::SyncNumberFallibleProgram, *};
use cell_blueprint_function_wasm::{
    ModuleSection,
    pack::pack_library,
    package::{PackageFile, ValidatedPackage},
    section::{SECTION_NAME, SYNC_NUMBER_ERRORS_PROFILE, SYNC_NUMBER_PROFILE},
    sync_policy::{CertifiedSyncModule, SyncBudget},
    *,
};
use std::{borrow::Cow, sync::Arc};
use wasm_encoder::*;
use wasmparser::{Operator, Parser, Payload};
fn section() -> ModuleSection {
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    library.functions[0].inputs.truncate(1);
    library.functions[0].errors = vec![
        CallableErrorSpec {
            code: "org.example.math.z_negative".into(),
            name: "negative".into(),
            description: "Frozen negative rejection".into(),
            retryable: false,
        },
        CallableErrorSpec {
            code: "org.example.math.a_other".into(),
            name: "other".into(),
            description: "Frozen other rejection".into(),
            retryable: false,
        },
    ];
    ModuleSection {
        schema_version: 1,
        abi_version: 1,
        profile: SYNC_NUMBER_ERRORS_PROFILE.into(),
        entries: vec![ModuleEntry {
            function_id: "lerp".into(),
            contract_version: "1.0.0".into(),
            contract_digest: contract_digest(&library, "lerp").unwrap(),
            entry_key: 0,
        }],
        library,
    }
}
fn module() -> ValidatedModule {
    let program = SyncNumberFallibleProgram::new(
        blueprint_sync_number!(|value| value * 2.0 + 1.0).unwrap(),
        "org.example.math.z_negative",
    )
    .unwrap();
    sync_guest::generate_fallible(&section(), &program).unwrap()
}
fn package(license: &str) -> ValidatedPackage {
    pack_library(
        vec![PackageFile::new(
            "code/number.wasm",
            module().bytes().clone(),
        )],
        PackageFile::new("license.txt", license.as_bytes().to_vec()),
        vec![],
    )
    .unwrap()
}
#[test]
fn business_certificate_binds_original_sorted_catalogue_and_independent_policy() {
    let original = package("license");
    let cert = CertifiedSyncModule::validate(&original, "lerp", SyncBudget::default()).unwrap();
    assert!(cert.supports_business_errors());
    assert_eq!(cert.business_errors()[0].code, "org.example.math.a_other");
    assert_eq!(
        cert.business_errors()[1].code,
        "org.example.math.z_negative"
    );
    assert_eq!(cert.original_package_digest(), original.digest());
    assert_eq!(cert.original_bytes(), module().bytes().as_ref());
    sync_policy::audit_business_instrumentation(cert.derived_bytes()).unwrap();
    assert!(
        sync_policy::audit_instrumentation(cert.derived_bytes()).is_err(),
        "old Number policy cannot admit business imports"
    );
    let other = CertifiedSyncModule::validate(
        &package("different indexed source license"),
        "lerp",
        SyncBudget::default(),
    )
    .unwrap();
    assert_ne!(cert.binding_digest(), other.binding_digest());
    assert_eq!(
        cert.derived_bytes(),
        other.derived_bytes(),
        "original package identity still changes qualification key"
    );
}
#[test]
fn original_business_import_namespace_cannot_expand_or_enter_old_profile() {
    let source = module();
    for old_profile in [false, true] {
        let mut changed = Module::new();
        for payload in Parser::new(0).parse_all(source.bytes()) {
            let payload = payload.unwrap();
            if let Payload::ImportSection(_) = payload {
                if !old_profile {
                    let mut imports = ImportSection::new();
                    imports.import("foreign_business", "fail", EntityType::Function(0));
                    changed.section(&imports);
                    continue;
                }
            }
            if let Payload::CustomSection(custom) = &payload {
                if custom.name() == SECTION_NAME && old_profile {
                    let mut section = section();
                    section.profile = SYNC_NUMBER_PROFILE.into();
                    section.library.functions[0].errors.clear();
                    section.entries[0].contract_digest =
                        contract_digest(&section.library, "lerp").unwrap();
                    changed.section(&CustomSection {
                        name: Cow::Borrowed(SECTION_NAME),
                        data: Cow::Owned(section.canonical_bytes().unwrap()),
                    });
                    continue;
                }
            }
            if let Some((id, range)) = payload.as_section() {
                changed.section(&RawSection {
                    id,
                    data: &source.bytes()[range.start as usize..range.end as usize],
                });
            }
        }
        let bytes = changed.finish();
        wasmparser::Validator::new().validate_all(&bytes).unwrap();
        assert!(ValidatedModule::validate(Arc::from(bytes)).is_err());
    }
}
#[test]
fn business_call_charge_tamper_is_core_valid_but_not_qualified() {
    let cert =
        CertifiedSyncModule::validate(&package("license"), "lerp", SyncBudget::default()).unwrap();
    let mut bytes = cert.derived_bytes().to_vec();
    let mut charge_before_signal = None;
    for payload in Parser::new(0).parse_all(&bytes) {
        if let Payload::CodeSectionEntry(body) = payload.unwrap() {
            let mut reader = body.get_operators_reader().unwrap();
            let mut previous = None;
            while !reader.eof() {
                let offset = reader.original_position() as usize;
                let op = reader.read().unwrap();
                if matches!(op, Operator::Call { function_index: 1 }) {
                    charge_before_signal = previous;
                    break;
                }
                previous = if matches!(op, Operator::Call { function_index: 0 }) {
                    Some(offset)
                } else {
                    None
                };
            }
        }
    }
    let offset =
        charge_before_signal.expect("actual derived fail call must have the sole charge prefix");
    assert_eq!(&bytes[offset..offset + 2], &[0x10, 0]);
    bytes[offset] = 1;
    bytes[offset + 1] = 1;
    wasmparser::Validator::new().validate_all(&bytes).unwrap();
    assert!(sync_policy::audit_business_instrumentation(&bytes).is_err());
}
