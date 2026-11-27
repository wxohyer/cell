//! Native/Web share the same static admission and MemoryStorage Project transaction.
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
#[path = "../../../blueprint_function_wasm/tests/support/buffer_faults.rs"]
mod buffer_fixture;
#[path = "../../../blueprint_function_wasm/tests/common/mod.rs"]
pub(crate) mod wasm_fixture;
use blueprint_editor::function_package_adapter::FunctionPackageProjectAdapter;
use blueprint_editor::function_package_document::*;
use cell_blueprint_function_wasm::{
    pack::pack_library,
    package::{PackageFile, write_zip},
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use db::AssetPath;
use std::{collections::BTreeMap, sync::Arc};

pub(crate) fn archive(large: bool) -> Vec<u8> {
    let mut resources = vec![];
    if large {
        // Incompressible deterministic bytes exercise real two-chunk admission,
        // while staying within the existing archive compression-ratio policy.
        let mut seed = 0x1122334455667788u64;
        let bytes: Vec<_> = (0..FUNCTION_PACKAGE_CHUNK_BYTES + 4096)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed as u8
            })
            .collect();
        resources.push(PackageFile::new("resources/sample.bin", bytes));
    }
    write_zip(
        &pack_library(
            vec![PackageFile::new(
                "code/math.wasm",
                wasm_fixture::module(Default::default()),
            )],
            PackageFile::new("license.txt", b"fixture license\n".to_vec()),
            resources,
        )
        .unwrap(),
    )
    .unwrap()
}
fn context<'a>(
    kind: &'a db::AssetKind,
    blobs: &'a [db::BlobReference],
    bindings: &'a BTreeMap<String, ImportAssetIdentity>,
) -> ImportDocumentContext<'a> {
    let mut ids = SequenceIdGenerator::new(814_000);
    ImportDocumentContext {
        destination_project: Some(ids.generate()),
        identity: ImportAssetIdentity {
            asset: ids.generate(),
            revision: Some(ids.generate()),
        },
        kind,
        blobs,
        bindings,
    }
}
fn verify(
    document: &FunctionPackageDocument,
    archive: &[u8],
    reverse: bool,
) -> Result<(), ProjectCommandError> {
    let bytes = encode_function_package_document(document)?;
    let references = document.blob_references();
    let kind = function_package_kind();
    let bindings = BTreeMap::new();
    let context = context(&kind, &references, &bindings);
    let adapter = FunctionPackageProjectAdapter;
    let mut validator = adapter
        .begin_import_blob_validation(&kind, &bytes, &context)?
        .unwrap();
    let mut chunks: Vec<_> = document.chunks.iter().zip(references.iter()).collect();
    if reverse {
        chunks.reverse();
    }
    for (chunk, reference) in chunks {
        let data = &archive[chunk.offset as usize..(chunk.offset + chunk.len) as usize];
        adapter.validate_import_blob(&kind, &bytes, &chunk.role, data)?;
        validator.push(reference, data)?;
    }
    validator.finish()
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn buffer_package_uses_shared_module_profile_validation_and_exact_archive_reopen() {
    let module = buffer_fixture::module("bytes_ok");
    let archive = write_zip(
        &pack_library(
            vec![PackageFile::new(
                "code/buffer.wasm",
                module.bytes().to_vec(),
            )],
            PackageFile::new("license.txt", b"fixture license\n".to_vec()),
            vec![],
        )
        .unwrap(),
    )
    .unwrap();
    let document = FunctionPackageDocument::from_archive(&archive).unwrap();
    assert_eq!(document.modules[0].profile, "cell.buffer.v1");
    verify(&document, &archive, false).unwrap();
    let encoded = encode_function_package_document(&document).unwrap();
    let reopened = decode_function_package_document(&encoded).unwrap();
    assert_eq!(reopened, document);
    reopened.validate_archive(&archive).unwrap();
    for profile in ["cell.scalar.v1", "cell.buffer.v2", "unknown"] {
        let mut forged = document.clone();
        forged.modules[0].profile = profile.into();
        assert!(forged.validate().is_err());
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn two_chunks_validate_in_any_order_and_preserve_package_identity() {
    let bytes = archive(true);
    assert!(bytes.len() > FUNCTION_PACKAGE_CHUNK_BYTES);
    let document = FunctionPackageDocument::from_archive(&bytes).unwrap();
    assert_eq!(document.chunks.len(), 2);
    assert_ne!(document.package_digest, document.archive_sha256);
    verify(&document, &bytes, false).unwrap();
    verify(&document, &bytes, true).unwrap();
    let encoded = encode_function_package_document(&document).unwrap();
    let mut ids = SequenceIdGenerator::new(818_000);
    let copied = FunctionPackageProjectAdapter
        .duplicate_document_with_identities(
            ids.generate(),
            ids.generate(),
            &encoded,
            &Default::default(),
        )
        .unwrap();
    assert_eq!(copied, encoded);
    assert_eq!(
        decode_function_package_document(&copied)
            .unwrap()
            .library
            .namespace,
        document.library.namespace
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn incomplete_changed_or_forged_archive_is_rejected() {
    let bytes = archive(true);
    let document = FunctionPackageDocument::from_archive(&bytes).unwrap();
    let encoded = encode_function_package_document(&document).unwrap();
    let references = document.blob_references();
    let kind = function_package_kind();
    let bindings = BTreeMap::new();
    let ctx = context(&kind, &references, &bindings);
    let adapter = FunctionPackageProjectAdapter;
    let mut validator = adapter
        .begin_import_blob_validation(&kind, &encoded, &ctx)
        .unwrap()
        .unwrap();
    validator
        .push(&references[0], &bytes[..FUNCTION_PACKAGE_CHUNK_BYTES])
        .unwrap();
    assert!(validator.finish().is_err());
    let mut changed = bytes.clone();
    changed[42] ^= 1;
    assert!(verify(&document, &changed, false).is_err());
    let mut forged = document.clone();
    forged.library.name = "Forged library".into();
    assert!(verify(&forged, &bytes, false).is_err());
    let mut forged = document.clone();
    forged.modules[0].sha256 = format!("sha256:{}", "0".repeat(64));
    assert!(verify(&forged, &bytes, false).is_err());
    let mut forged = document.clone();
    forged.archive_sha256 = forged.package_digest.clone();
    assert!(verify(&forged, &bytes, false).is_err());
    let mut missing = references.clone();
    missing.pop();
    assert!(
        adapter
            .prepare_import_document(&encoded, &context(&kind, &missing, &bindings))
            .is_err()
    );
    let mut extra = references.clone();
    extra.push(references[0].clone());
    assert!(
        adapter
            .prepare_import_document(&encoded, &context(&kind, &extra, &bindings))
            .is_err()
    );
    let mut unknown_bindings = BTreeMap::new();
    unknown_bindings.insert("external".into(), ctx.identity);
    assert!(
        adapter
            .prepare_import_document(&encoded, &context(&kind, &references, &unknown_bindings))
            .is_err()
    );
    assert!(
        adapter
            .prepare_import_document(
                &encoded,
                &context(&db::AssetKind::Blueprint, &references, &bindings)
            )
            .is_err()
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn descriptor_is_strict_bounded_and_content_only_commits_are_forbidden() {
    let document = FunctionPackageDocument::from_archive(&archive(false)).unwrap();
    let encoded = encode_function_package_document(&document).unwrap();
    let adapter = FunctionPackageProjectAdapter;
    let mut ids = SequenceIdGenerator::new(819_000);
    assert!(adapter.create_document(ids.generate()).is_err());
    assert!(
        adapter
            .validate_content_only_commit(&function_package_kind(), &encoded)
            .is_err()
    );
    let mut value = serde_json::to_value(&document).unwrap();
    value["unknown"] = true.into();
    assert!(decode_function_package_document(&serde_json::to_vec(&value).unwrap()).is_err());
    let mut value = serde_json::to_value(&document).unwrap();
    value["chunks"][0]["unknown"] = true.into();
    assert!(decode_function_package_document(&serde_json::to_vec(&value).unwrap()).is_err());
    let value = serde_json::to_value(&document).unwrap();
    let sequence: Vec<_> = value.as_object().unwrap().values().collect();
    assert!(decode_function_package_document(&serde_json::to_vec(&sequence).unwrap()).is_err());
    let mut forged = document.clone();
    forged.archive_len = u64::MAX;
    assert!(encode_function_package_document(&forged).is_err());
    let mut forged = document.clone();
    forged.chunks[0].offset = 1;
    assert!(encode_function_package_document(&forged).is_err());
    let mut forged = document.clone();
    forged.modules[0].entries[0].entry_key += 1;
    assert!(verify(&forged, &archive(false), false).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn package_snapshot_validates_descriptor_and_scopes_the_readonly_root() {
    let document = FunctionPackageDocument::from_archive(&archive(false)).unwrap();
    let bytes = encode_function_package_document(&document).unwrap();
    let mut ids = SequenceIdGenerator::new(915_000);
    let project = ids.generate();
    let asset = ids.generate();
    let adapter = FunctionPackageProjectAdapter;
    let snapshot = adapter
        .query_snapshot_with_project(project, asset, &bytes, 27)
        .unwrap();
    assert_eq!(snapshot.revision, 27);
    assert_eq!(snapshot.domain, adapter.domain());
    assert_eq!(snapshot.nodes.len(), 1);
    let root = &snapshot.nodes[0];
    assert_eq!(snapshot.scope, Some(root.reference.clone()));
    assert!(root.state.read_only);
    assert!(root.affordances.is_empty());
    assert!(root.properties.values().all(|property| !property.mutable));
    assert_eq!(
        root.origin.as_ref().unwrap().document,
        Some(asset.into_raw())
    );
    assert_ne!(
        adapter
            .query_snapshot_with_project(ids.generate(), asset, &bytes, 27)
            .unwrap()
            .scope,
        snapshot.scope
    );
    assert_ne!(
        adapter
            .query_snapshot_with_project(project, ids.generate(), &bytes, 27)
            .unwrap()
            .scope,
        snapshot.scope
    );
    assert!(serde_json::to_vec(&snapshot).unwrap().len() < cell_project::DOMAIN_QUERY_MAX_BYTES);
    let mut invalid = document.clone();
    invalid.archive_len += 1;
    assert!(
        adapter
            .query_snapshot_with_project(project, asset, &serde_json::to_vec(&invalid).unwrap(), 27)
            .is_err()
    );
    assert!(
        adapter
            .query_snapshot_with_project(
                project,
                asset,
                &vec![b' '; FUNCTION_PACKAGE_DOCUMENT_BYTES + 1],
                27
            )
            .is_err()
    );
}
