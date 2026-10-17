use cell_blueprint_function::{sync_number::*, *};
use cell_blueprint_function_wasm::{pack::pack_library, package::PackageFile};
use cell_blueprint_function_wasm::{
    section::SYNC_NUMBER_PROFILE,
    sync_policy::{CertifiedSyncModule, SyncBudget},
    *,
};
use std::{borrow::Cow, sync::Arc};
use wasm_encoder::{CustomSection, Module, RawSection};
use wasmparser::{Parser, Payload};
fn section() -> ModuleSection {
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    library.functions[0].inputs.truncate(1);
    let digest = contract_digest(&library, "lerp").unwrap();
    ModuleSection {
        schema_version: 1,
        abi_version: 1,
        profile: SYNC_NUMBER_PROFILE.into(),
        library,
        entries: vec![ModuleEntry {
            function_id: "lerp".into(),
            contract_version: "1.0.0".into(),
            contract_digest: digest,
            entry_key: 0,
        }],
    }
}
fn module() -> ValidatedModule {
    sync_guest::generate(
        &section(),
        &SyncNumberProgram::new(vec![
            SyncNumberOp::Input,
            SyncNumberOp::Constant(2.0),
            SyncNumberOp::Multiply,
            SyncNumberOp::Constant(1.0),
            SyncNumberOp::Add,
        ])
        .unwrap(),
    )
    .unwrap()
}
fn package(license: &str) -> package::ValidatedPackage {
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
fn exact_package_member_produces_policy_bound_unforgeable_certificate() {
    let package = package("license");
    let certificate =
        CertifiedSyncModule::validate(&package, "lerp", SyncBudget::default()).unwrap();
    assert_eq!(certificate.original_bytes(), module().bytes().as_ref());
    assert_eq!(certificate.original_package_digest(), package.digest());
    assert_ne!(certificate.original_bytes(), certificate.derived_bytes());
    sync_policy::audit_instrumentation(certificate.derived_bytes()).unwrap();
    assert!(
        certificate.initialization_units()
            >= certificate.original_bytes().len() as u32 + certificate.derived_bytes().len() as u32
    );
    assert!(CertifiedSyncModule::validate(&package, "unknown", SyncBudget::default()).is_err());
    assert!(
        CertifiedSyncModule::validate(
            &package,
            "lerp",
            SyncBudget {
                initialization_units: 1,
                execution_units: 100
            }
        )
        .is_err()
    );
    let other = CertifiedSyncModule::validate(
        &self::package("different original license"),
        "lerp",
        SyncBudget::default(),
    )
    .unwrap();
    assert_ne!(certificate.binding_digest(), other.binding_digest());
    let changed = CertifiedSyncModule::validate(
        &package,
        "lerp",
        SyncBudget {
            initialization_units: 500_000,
            execution_units: 999,
        },
    )
    .unwrap();
    assert_ne!(certificate.binding_digest(), changed.binding_digest());
}
#[test]
fn old_task_profiles_do_not_accept_the_direct_function_abi() {
    let mut section = section();
    section.profile = section::PROFILE.into();
    assert!(section.validate().is_err());
    section.profile = SYNC_NUMBER_PROFILE.into();
    section.library.functions[0].call_kind = CallableKind::Task;
    section.entries[0].contract_digest = contract_digest(&section.library, "lerp").unwrap();
    assert!(section.validate().is_err());
}
#[test]
fn metadata_tamper_hidden_state_and_double_metadata_are_rejected() {
    let source = module();
    for extra in [0, 1] {
        let mut changed = Module::new();
        for payload in Parser::new(0).parse_all(source.bytes()) {
            let payload = payload.unwrap();
            if let Some((id, range)) = payload.as_section() {
                if extra == 0 && id == 7 {
                    // insert a defined global before exports
                    let mut globals = wasm_encoder::GlobalSection::new();
                    globals.global(
                        wasm_encoder::GlobalType {
                            val_type: wasm_encoder::ValType::I32,
                            mutable: true,
                            shared: false,
                        },
                        &wasm_encoder::ConstExpr::i32_const(0),
                    );
                    changed.section(&globals);
                }
                changed.section(&RawSection {
                    id,
                    data: &source.bytes()[range.start as usize..range.end as usize],
                });
            }
        }
        if extra == 1 {
            changed.section(&CustomSection {
                name: Cow::Borrowed(section::SECTION_NAME),
                data: Cow::Owned(section().canonical_bytes().unwrap()),
            });
        }
        assert!(ValidatedModule::validate(Arc::from(changed.finish())).is_err());
    }
}
#[test]
fn charge_prefix_tampering_is_core_valid_but_fails_independent_coverage_audit() {
    let certificate =
        CertifiedSyncModule::validate(&package("license"), "lerp", SyncBudget::default()).unwrap();
    let mut bytes = certificate.derived_bytes().to_vec();
    let body = Parser::new(0)
        .parse_all(&bytes)
        .find_map(|p| match p.unwrap() {
            Payload::CodeSectionEntry(b) => Some(b.range()),
            _ => None,
        })
        .unwrap();
    let at = (body.start as usize..body.end as usize - 1)
        .find(|at| bytes[*at] == 0x10 && bytes[*at + 1] == 0)
        .unwrap();
    // call 0 is 2 bytes; two nops preserve the complete Core module structure.
    bytes[at] = 0x01;
    bytes[at + 1] = 0x01;
    wasmparser::Validator::new().validate_all(&bytes).unwrap();
    assert!(sync_policy::audit_instrumentation(&bytes).is_err());
}
