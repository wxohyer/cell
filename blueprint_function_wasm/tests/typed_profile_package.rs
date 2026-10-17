//! Static profile and complete type-contract admission. Every negative starts
//! from a valid module/package; this does not execute the synthetic guest body.
#[path = "support/buffer_faults.rs"]
mod buffer_faults;
mod common;

use blueprint_definition::{
    EnumVariantDeclaration, NumericContract, PinType, StructFieldDeclaration, TypeDeclaration,
    TypeDeclarationKind,
};
use cell_blueprint_function::{
    CallablePortSpec, ScalarConstraints, ScalarType, contract_digest, derive_type_field_id,
    derive_type_id, derive_type_variant_id, library_type_contract_digest,
};
use cell_blueprint_function_wasm::{
    ModuleErrorKind, ModuleSection, ValidatedModule,
    pack::pack_library,
    package::{PackageErrorKind, PackageFile, PackageIndex, PackageIndexFile, ValidatedPackage},
};
use sha2::{Digest, Sha256};
use std::{borrow::Cow, sync::Arc};
use wasm_encoder::{CustomSection, Module, RawSection};
use wasmparser::{Parser, Payload};

fn typed_section(function: &str) -> ModuleSection {
    let mut section = common::section();
    section.profile = "cell.typed.v1".into();
    let namespace = section.library.namespace;
    let row = derive_type_id(namespace, "row").unwrap();
    let rows = derive_type_id(namespace, "rows").unwrap();
    let state = derive_type_id(namespace, "state").unwrap();
    section.library.types = vec![
        TypeDeclaration {
            id: row,
            name: "Row".into(),
            body: TypeDeclarationKind::Struct {
                fields: vec![
                    StructFieldDeclaration {
                        id: derive_type_field_id(namespace, "row", "count").unwrap(),
                        name: "count".into(),
                        data_type: PinType::Integer,
                        numeric: Some(NumericContract {
                            value_type: ScalarType::Integer,
                            constraints: ScalarConstraints::Integer {
                                min: Some(1),
                                max: Some(255),
                            },
                        }),
                    },
                    StructFieldDeclaration {
                        id: derive_type_field_id(namespace, "row", "gain").unwrap(),
                        name: "gain".into(),
                        data_type: PinType::Number,
                        numeric: Some(NumericContract {
                            value_type: ScalarType::Number32,
                            constraints: ScalarConstraints::Number {
                                min: Some(0.0),
                                max: Some(2.0),
                            },
                        }),
                    },
                ],
            },
        },
        TypeDeclaration {
            id: rows,
            name: "Rows".into(),
            body: TypeDeclarationKind::Array {
                element: PinType::NamedType(row),
                max_items: 4,
                element_numeric: None,
            },
        },
        TypeDeclaration {
            id: state,
            name: "State".into(),
            body: TypeDeclarationKind::Enum {
                variants: vec![
                    EnumVariantDeclaration {
                        id: derive_type_variant_id(namespace, "state", "ready").unwrap(),
                        name: "Ready".into(),
                    },
                    EnumVariantDeclaration {
                        id: derive_type_variant_id(namespace, "state", "done").unwrap(),
                        name: "Done".into(),
                    },
                ],
            },
        },
    ];
    let spec = &mut section.library.functions[0];
    spec.id = function.into();
    spec.inputs = vec![CallablePortSpec {
        key: "input".into(),
        name: "Input".into(),
        value_type: ScalarType::Named(rows),
        default: None,
        constraints: ScalarConstraints::None,
    }];
    spec.parameters.clear();
    spec.outputs = vec![CallablePortSpec {
        key: "result".into(),
        name: "Result".into(),
        value_type: ScalarType::Named(rows),
        default: None,
        constraints: ScalarConstraints::None,
    }];
    section.entries[0].function_id = function.into();
    refresh_digest(&mut section);
    section.validate().unwrap();
    section
}

fn refresh_digest(section: &mut ModuleSection) {
    section.library.validate(Default::default()).unwrap();
    for entry in &mut section.entries {
        entry.contract_digest = contract_digest(&section.library, &entry.function_id).unwrap();
    }
}

// Keep the valid Core WASM/import/export/memory baseline byte-for-byte, changing
// only the caller-supplied final JCS metadata. Invalid metadata cannot use the
// canonical_bytes convenience API because that API already runs the same guard.
fn with_section(valid: &ValidatedModule, section: &ModuleSection) -> Arc<[u8]> {
    let mut module = Module::new();
    for payload in Parser::new(0).parse_all(valid.bytes()) {
        let payload = payload.unwrap();
        if matches!(&payload, Payload::CustomSection(custom) if custom.name() == "cell.blueprint.functions.v1")
        {
            continue;
        }
        if let Some((id, range)) = payload.as_section() {
            let start = usize::try_from(range.start).unwrap();
            let end = usize::try_from(range.end).unwrap();
            module.section(&RawSection {
                id,
                data: &valid.bytes()[start..end],
            });
        }
    }
    let bytes = serde_json_canonicalizer::to_vec(section).unwrap();
    module.section(&CustomSection {
        name: Cow::Borrowed("cell.blueprint.functions.v1"),
        data: Cow::Borrowed(&bytes),
    });
    module.finish().into()
}

fn module(section: &ModuleSection) -> ValidatedModule {
    ValidatedModule::validate(
        common::module(common::Options {
            section_bytes: Some(section.canonical_bytes().unwrap()),
            ..Default::default()
        })
        .into(),
    )
    .unwrap()
}

fn mutate_types(section: &mut ModuleSection, change: &str) {
    match change {
        "array-cap" => {
            let TypeDeclarationKind::Array { max_items, .. } = &mut section.library.types[1].body
            else {
                unreachable!()
            };
            *max_items += 1;
        }
        "numeric" => {
            let TypeDeclarationKind::Struct { fields } = &mut section.library.types[0].body else {
                unreachable!()
            };
            fields[1].numeric.as_mut().unwrap().value_type = ScalarType::Number;
        }
        "member" => {
            let TypeDeclarationKind::Struct { fields } = &mut section.library.types[0].body else {
                unreachable!()
            };
            fields[1].name = "amplitude".into();
        }
        _ => unreachable!(),
    }
}

fn reorder_types(section: &mut ModuleSection) {
    for declaration in &mut section.library.types {
        match &mut declaration.body {
            TypeDeclarationKind::Struct { fields } => fields.reverse(),
            TypeDeclarationKind::Enum { variants } => variants.reverse(),
            _ => {}
        }
    }
    section.library.types.reverse();
}

fn pack(
    sections: &[ModuleSection],
) -> Result<ValidatedPackage, cell_blueprint_function_wasm::package::PackageError> {
    pack_library(
        sections
            .iter()
            .enumerate()
            .map(|(i, section)| {
                PackageFile::new(format!("code/m{i}.wasm"), module(section).bytes().clone())
            })
            .collect(),
        PackageFile::new("license.txt", b"typed static fixture\n".to_vec()),
        vec![],
    )
}

fn reindex(files: &mut Vec<PackageFile>) {
    files.retain(|file| file.path != "index.json");
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let index = PackageIndex {
        schema_version: 1,
        files: files
            .iter()
            .map(|file| PackageIndexFile {
                path: file.path.clone(),
                length: file.bytes.len() as u64,
                sha256: format!("sha256:{:x}", Sha256::digest(&file.bytes)),
            })
            .collect(),
    };
    files.push(PackageFile::new(
        "index.json",
        serde_json_canonicalizer::to_vec(&index).unwrap(),
    ));
}

#[test]
fn scalar_and_buffer_profiles_reject_types_named_and_color_after_valid_module_baselines() {
    let scalar = ValidatedModule::validate(common::module(Default::default()).into()).unwrap();
    let buffer = buffer_faults::module("valid");
    for valid in [&scalar, buffer.as_ref()] {
        assert!(valid.section().library.types.is_empty());
        for change in ["types", "named", "color"] {
            let mut candidate = valid.section().clone();
            let typed = typed_section("lerp");
            let expected = if change == "color" {
                candidate.library.functions[0].inputs[0].value_type = ScalarType::Color;
                candidate.library.functions[0].inputs[0].default = None;
                candidate.library.functions[0].inputs[0].constraints = ScalarConstraints::None;
                "named fields require a typed profile"
            } else {
                candidate.library.types = typed.library.types.clone();
                if change == "named" {
                    candidate.library.functions[0].inputs[0] =
                        typed.library.functions[0].inputs[0].clone();
                }
                "scalar/buffer WASM profiles cannot publish named type tables"
            };
            refresh_digest(&mut candidate);
            let error = ValidatedModule::validate(with_section(valid, &candidate)).unwrap_err();
            assert_eq!(
                error.kind,
                ModuleErrorKind::Contract,
                "{} {change}: {error}",
                valid.section().profile
            );
            assert!(
                error.message.contains(expected),
                "{} {change}: {error}",
                valid.section().profile
            );
        }
    }
}

#[test]
fn typed_profile_rejects_bytes_after_a_valid_numeric_nominal_module_baseline() {
    let mut candidate = typed_section("typed");
    let valid = module(&candidate);
    candidate.library.functions[0].inputs[0].value_type = ScalarType::Bytes;
    candidate.library.functions[0].inputs[0].constraints =
        ScalarConstraints::Bytes { max_bytes: 1024 };
    refresh_digest(&mut candidate);
    let error = ValidatedModule::validate(with_section(&valid, &candidate)).unwrap_err();
    assert_eq!(error.kind, ModuleErrorKind::Contract);
    assert!(
        error
            .message
            .contains("Bytes is unsupported by cell.typed.v1"),
        "{error}"
    );
}

#[test]
fn typed_multimodule_pack_refuses_same_ids_with_different_capacity_numeric_or_member_contract() {
    for change in ["array-cap", "numeric", "member"] {
        let first = typed_section("first");
        let mut second = typed_section("second");
        mutate_types(&mut second, change);
        refresh_digest(&mut second);
        // The second module is itself valid, including its honest changed full
        // type digest. Its different contract must fail package aggregation.
        module(&second);
        assert_eq!(first.library.identity(), second.library.identity());
        assert_eq!(
            first.library.types.iter().map(|d| d.id).collect::<Vec<_>>(),
            second
                .library
                .types
                .iter()
                .map(|d| d.id)
                .collect::<Vec<_>>()
        );
        assert_ne!(
            library_type_contract_digest(&first.library).unwrap(),
            library_type_contract_digest(&second.library).unwrap()
        );
        let error = pack(&[first, second]).unwrap_err();
        assert_eq!(error.kind, PackageErrorKind::Contract);
        assert!(
            error.message.contains("module library headers differ"),
            "{change}: {error}"
        );
    }
}

#[test]
fn typed_nodes_contract_change_refuses_even_after_all_index_hashes_are_rebuilt() {
    let package = pack(&[typed_section("typed")]).unwrap();
    for change in ["array-cap", "numeric", "member"] {
        let mut files = package
            .files()
            .iter()
            .map(|(path, bytes)| PackageFile::new(path, bytes.clone()))
            .collect::<Vec<_>>();
        let nodes = files
            .iter_mut()
            .find(|file| file.path == "nodes.json")
            .unwrap();
        let mut section = typed_section("typed");
        section.library = serde_json::from_slice(&nodes.bytes).unwrap();
        mutate_types(&mut section, change);
        section.library.validate(Default::default()).unwrap();
        nodes.bytes = serde_json_canonicalizer::to_vec(&section.library)
            .unwrap()
            .into();
        reindex(&mut files);
        let error = ValidatedPackage::validate(files).unwrap_err();
        assert_eq!(error.kind, PackageErrorKind::Contract, "{change}: {error}");
        assert!(
            error
                .message
                .contains("module library metadata differs from nodes.json"),
            "{change}: {error}"
        );
    }
}

#[test]
fn type_field_and_variant_reordering_is_equivalent_for_multimodule_and_nodes_metadata() {
    let first = typed_section("first");
    let mut reordered = first.clone();
    reorder_types(&mut reordered);
    refresh_digest(&mut reordered);
    assert_eq!(
        library_type_contract_digest(&first.library).unwrap(),
        library_type_contract_digest(&reordered.library).unwrap()
    );
    assert_eq!(
        first.entries[0].contract_digest,
        reordered.entries[0].contract_digest
    );
    let mut second = typed_section("second");
    reorder_types(&mut second);
    refresh_digest(&mut second);
    let package = pack(&[first, second]).unwrap();
    assert_eq!(package.modules().len(), 2);
    let mut files = package
        .files()
        .iter()
        .map(|(path, bytes)| PackageFile::new(path, bytes.clone()))
        .collect::<Vec<_>>();
    let nodes = files
        .iter_mut()
        .find(|file| file.path == "nodes.json")
        .unwrap();
    reordered.library = serde_json::from_slice(&nodes.bytes).unwrap();
    reorder_types(&mut reordered);
    reordered.library.validate(Default::default()).unwrap();
    nodes.bytes = serde_json_canonicalizer::to_vec(&reordered.library)
        .unwrap()
        .into();
    reindex(&mut files);
    let reopened = ValidatedPackage::validate(files).unwrap();
    assert_eq!(reopened.modules().len(), 2);
    assert_eq!(
        library_type_contract_digest(package.library()).unwrap(),
        library_type_contract_digest(reopened.library()).unwrap()
    );
}
