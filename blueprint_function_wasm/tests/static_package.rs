mod common;
use cell_blueprint_function_wasm::pack::pack_library;
use cell_blueprint_function_wasm::package::*;
use sha2::{Digest, Sha256};
use std::{
    io::{Cursor, Write},
    sync::Arc,
};

fn packed() -> ValidatedPackage {
    pack_library(
        vec![PackageFile::new(
            "code/math.wasm",
            common::module(Default::default()),
        )],
        PackageFile::new("license.txt", b"Example license\n".to_vec()),
        vec![PackageFile::new(
            "docs/readme.txt",
            b"static help\n".to_vec(),
        )],
    )
    .unwrap()
}
fn files(package: &ValidatedPackage) -> Vec<PackageFile> {
    package
        .files()
        .iter()
        .map(|(path, bytes)| PackageFile::new(path, bytes.clone()))
        .collect()
}
fn reindex(files: &mut Vec<PackageFile>) {
    files.retain(|file| file.path != "index.json");
    files.sort_by(|left, right| left.path.cmp(&right.path));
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
fn package_roundtrip_is_content_addressed_and_has_exact_module_contracts() {
    let package = packed();
    let zip = write_zip(&package).unwrap();
    let reopened = read_zip(&zip).unwrap();
    assert_eq!(package.digest(), reopened.digest());
    assert_eq!(package.library(), reopened.library());
    assert_eq!(package.files(), reopened.files());
    assert_eq!(
        package.modules()["code/math.wasm"].digest(),
        reopened.modules()["code/math.wasm"].digest()
    );
    let mut hash = Sha256::new();
    hash.update(b"cell.function-package.v1\0");
    hash.update(&*package.files()["index.json"]);
    assert_eq!(package.digest(), format!("sha256:{:x}", hash.finalize()));
}

#[test]
fn v1_package_rejects_unsupported_abi_or_node_profile_before_module_matching() {
    let package = packed();
    assert_eq!(package.manifest().modules[0].abi_version, 1);
    for (profile, abi_version) in [
        ("cell.scalar.v1", 2),
        ("cell.node.v2", 1),
        ("cell.node.v2", 2),
    ] {
        let mut forged = files(&package);
        let file = forged
            .iter_mut()
            .find(|f| f.path == "manifest.json")
            .unwrap();
        let mut manifest = package.manifest().clone();
        manifest.modules[0].profile = profile.into();
        manifest.modules[0].abi_version = abi_version;
        file.bytes = serde_json_canonicalizer::to_vec(&manifest).unwrap().into();
        reindex(&mut forged);
        let error = ValidatedPackage::validate(forged).unwrap_err();
        assert_eq!(error.kind, PackageErrorKind::Contract);
        assert_eq!(error.message, "module path/ABI/profile differs");
    }
}

#[test]
fn indexed_byte_closure_and_required_license_are_enforced() {
    let package = packed();
    let mut changed = files(&package);
    changed
        .iter_mut()
        .find(|file| file.path == "license.txt")
        .unwrap()
        .bytes = Arc::from(b"altered".to_vec());
    assert_eq!(
        ValidatedPackage::validate(changed).unwrap_err().kind,
        PackageErrorKind::Integrity
    );
    let mut changed = files(&package);
    changed.push(PackageFile::new("resources/hidden.txt", vec![1]));
    assert!(ValidatedPackage::validate(changed).is_err());
    let mut missing = files(&package);
    missing.retain(|file| file.path != "license.txt");
    reindex(&mut missing);
    assert!(ValidatedPackage::validate(missing).is_err());
    let mut duplicate = files(&package);
    duplicate.push(duplicate[0].clone());
    assert_eq!(
        ValidatedPackage::validate(duplicate).unwrap_err().kind,
        PackageErrorKind::Path
    );
    let mut nodes = files(&package);
    let file = nodes
        .iter_mut()
        .find(|file| file.path == "nodes.json")
        .unwrap();
    let mut library: cell_blueprint_function::LibrarySpec =
        serde_json::from_slice(&file.bytes).unwrap();
    library.functions[0].name = "forged visible title".into();
    file.bytes = serde_json_canonicalizer::to_vec(&library).unwrap().into();
    reindex(&mut nodes);
    assert_eq!(
        ValidatedPackage::validate(nodes).unwrap_err().kind,
        PackageErrorKind::Contract
    );
}

#[test]
fn paths_are_exact_lowercase_relative_ascii_and_archives_are_not_resources() {
    for path in [
        "",
        "/absolute",
        "../escape",
        "a/../b",
        "a//b",
        "./a",
        "A.txt",
        "a\\b",
        "a:b",
        "a/",
        "中文",
        "a\0b",
    ] {
        assert!(validate_path(path).is_err(), "accepted {path:?}");
    }
    let package = packed();
    let mut nested = files(&package);
    nested.push(PackageFile::new(
        "resources/hidden.bin",
        b"PK\x03\x04fake".to_vec(),
    ));
    reindex(&mut nested);
    assert!(ValidatedPackage::validate(nested).is_err());
    let mut too_many: Vec<_> = (0..129)
        .map(|index| PackageFile::new(format!("resources/{index}.txt"), vec![]))
        .collect();
    assert_eq!(
        ValidatedPackage::validate(too_many.drain(..))
            .unwrap_err()
            .kind,
        PackageErrorKind::Budget
    );
}

fn raw_zip(entries: &[(&str, &[u8])], deflated: bool) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (path, bytes) in entries {
        let method = if deflated {
            zip::CompressionMethod::Deflated
        } else {
            zip::CompressionMethod::Stored
        };
        zip.start_file(
            path,
            zip::write::SimpleFileOptions::default().compression_method(method),
        )
        .unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}
#[test]
fn zip_preflight_rejects_counts_links_aliases_and_bombs_before_expansion() {
    let bomb = vec![0u8; 1024 * 1024];
    assert_eq!(
        read_zip(&raw_zip(&[("resources/bomb.bin", &bomb)], true))
            .unwrap_err()
            .kind,
        PackageErrorKind::Budget
    );
    assert!(read_zip(&raw_zip(&[("../outside.txt", b"x")], false)).is_err());
    assert!(read_zip(&raw_zip(&[("CODE/file.wasm", b"x")], false)).is_err());
    let mut zip = write_zip(&packed()).unwrap();
    let end = zip.len() - 22;
    zip[end + 8..end + 12].copy_from_slice(&[255, 255, 255, 255]);
    assert_eq!(read_zip(&zip).unwrap_err().kind, PackageErrorKind::Budget);
    let mut linked = raw_zip(&[("license.txt", b"elsewhere")], false);
    let central = linked
        .windows(4)
        .position(|bytes| bytes == b"PK\x01\x02")
        .unwrap();
    linked[central + 38..central + 42].copy_from_slice(&(0o120777u32 << 16).to_le_bytes());
    assert_eq!(read_zip(&linked).unwrap_err().kind, PackageErrorKind::Path);
    let mut wrong_name = raw_zip(&[("license.txt", b"x")], false);
    wrong_name[30] = b'a';
    assert!(read_zip(&wrong_name).is_err());
}

#[test]
fn packer_never_rewrites_function_kind_or_hides_conflicting_modules() {
    let same = common::module(Default::default());
    assert!(
        pack_library(
            vec![
                PackageFile::new("code/a.wasm", same.clone()),
                PackageFile::new("code/b.wasm", same)
            ],
            PackageFile::new("license.txt", b"license".to_vec()),
            vec![]
        )
        .is_err()
    );
    let mut section = common::section();
    section.library.functions[0].call_kind = cell_blueprint_function::CallableKind::Function;
    section.entries[0].contract_digest =
        cell_blueprint_function::contract_digest(&section.library, "lerp").unwrap();
    let bytes = serde_json_canonicalizer::to_vec(&section).unwrap();
    assert!(
        pack_library(
            vec![PackageFile::new(
                "code/a.wasm",
                common::module(common::Options {
                    section_bytes: Some(bytes),
                    ..Default::default()
                })
            )],
            PackageFile::new("license.txt", b"license".to_vec()),
            vec![]
        )
        .is_err()
    );
}

#[path = "support/buffer_faults.rs"]
mod buffer_faults;
#[test]
fn buffer_package_preserves_profile_and_refuses_manifest_profile_substitution() {
    let module = buffer_faults::module("bytes_ok");
    let buffer = pack_library(
        vec![PackageFile::new("code/buffer.wasm", module.bytes().clone())],
        PackageFile::new("license.txt", b"test fixture license".to_vec()),
        vec![],
    )
    .unwrap();
    assert_eq!(buffer.manifest().modules[0].profile, "cell.buffer.v1");
    let reopened = read_zip(&write_zip(&buffer).unwrap()).unwrap();
    assert_eq!(buffer.digest(), reopened.digest());
    assert_eq!(
        reopened.modules()["code/buffer.wasm"].digest(),
        module.digest()
    );
    for (package, forged_profile) in [(buffer, "cell.scalar.v1"), (packed(), "cell.buffer.v1")] {
        let mut forged = files(&package);
        let manifest = forged
            .iter_mut()
            .find(|f| f.path == "manifest.json")
            .unwrap();
        let mut value: serde_json::Value = serde_json::from_slice(&manifest.bytes).unwrap();
        value["modules"][0]["profile"] = forged_profile.into();
        manifest.bytes = serde_json_canonicalizer::to_vec(&value).unwrap().into();
        reindex(&mut forged);
        let error = ValidatedPackage::validate(forged).unwrap_err();
        assert_eq!(error.kind, PackageErrorKind::Contract);
        assert!(error.message.contains("actual module"));
    }
}
