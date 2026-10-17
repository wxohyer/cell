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

#[cfg(feature = "memory-first-authoring")]
pub(crate) mod session_tests {
    use super::*;
    use cell_permission::{Effect, PolicyRule, PrincipalContext, ScopePath, SubjectSelector};
    use cell_storage::{MemoryStorage, OperationContext};
    type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;
    pub(crate) struct Fixture {
        pub(crate) session: Session,
        pub(crate) principal: PrincipalContext,
        pub(crate) ids: SequenceIdGenerator,
    }
    impl Fixture {
        pub(crate) async fn new(seed: u128) -> Self {
            let mut ids = SequenceIdGenerator::new(seed);
            let project = ids.generate();
            let principal = PrincipalContext::new(ids.generate());
            let mut catalog = db::ResourceCatalog::new(project, "Function package regression");
            let scope = "project"
                .parse::<ScopePath>()
                .unwrap()
                .child(project.to_string())
                .unwrap();
            for capability in [
                "asset.view",
                "project.resource.import",
                "project.resource.create",
                "project.resource.delete",
                "project.resource.restore",
                "project.domain.edit",
                "project.domain.commit",
            ] {
                catalog
                    .policies
                    .insert(PolicyRule::new(
                        ids.generate(),
                        SubjectSelector::Principal(principal.principal()),
                        capability.parse().unwrap(),
                        scope.clone(),
                        Effect::Allow,
                    ))
                    .unwrap();
            }
            let mut session = Session::create(
                MemoryStorage::default(),
                ProjectResourceState::new(catalog, Default::default()).unwrap(),
                ProjectAccessMode::Writable,
                ids.clone(),
                Default::default(),
            )
            .await
            .unwrap();
            session
                .register_domain_adapter(Arc::new(FunctionPackageProjectAdapter))
                .unwrap();
            Self {
                session,
                principal,
                ids: SequenceIdGenerator::new(seed + 10_000),
            }
        }
        pub(crate) fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
            ProjectCommandRequest {
                command_id: self.ids.generate(),
                expected_revision: self.session.revision(),
                principal: self.principal.clone(),
                label: "函数包验收".into(),
                merge_key: None,
                dry_run: false,
                command,
            }
        }
        async fn stage(
            &mut self,
            bytes: &[u8],
            mutate: bool,
        ) -> (ImportRun, SealedImport, ImportCandidateGraph) {
            let document = FunctionPackageDocument::from_archive(bytes).unwrap();
            let context = OperationContext::default();
            let run = self
                .session
                .begin_import(
                    &self.principal,
                    self.session.revision(),
                    ImportBudget::default(),
                    &context,
                )
                .await
                .unwrap();
            let mut blobs = vec![];
            for chunk in &document.chunks {
                let mut bytes =
                    bytes[chunk.offset as usize..(chunk.offset + chunk.len) as usize].to_vec();
                if mutate && chunk.offset > 0 {
                    bytes[0] ^= 1;
                }
                let blob = self
                    .session
                    .stage_import_blob(&run, &self.principal, &bytes, &context)
                    .await
                    .unwrap();
                blobs.push(ImportCandidateBlob {
                    role: chunk.role.clone(),
                    blob,
                });
            }
            let seal = self
                .session
                .seal_import(&run, &self.principal, &context)
                .await
                .unwrap();
            let graph = ImportCandidateGraph {
                assets: vec![ImportCandidateAsset {
                    key: CandidateAssetKey::new("library").unwrap(),
                    kind: function_package_kind(),
                    path: AssetPath::new("Math.cellfunclib").unwrap(),
                    display_name: "Math".into(),
                    tags: Default::default(),
                    document: encode_function_package_document(&document).unwrap(),
                    blobs,
                    bindings: BTreeMap::new(),
                }],
                ..Default::default()
            };
            (run, seal, graph)
        }
        pub(crate) async fn prepare(
            &mut self,
            bytes: &[u8],
        ) -> PreparedProjectCommand<SequenceIdGenerator> {
            self.prepare_named(bytes, "Math.cellfunclib").await
        }
        pub(crate) async fn prepare_named(
            &mut self,
            bytes: &[u8],
            path: &str,
        ) -> PreparedProjectCommand<SequenceIdGenerator> {
            let (_, seal, mut graph) = self.stage(bytes, false).await;
            graph.assets[0].path = AssetPath::new(path).unwrap();
            let request = self.request(ProjectCommand::ImportResourceGraph {
                destination: ProjectEntryRef::Project {
                    id: self.session.state().catalog.project_id,
                },
            });
            self.session
                .prepare_import_graph(&request, seal, graph, &Default::default())
                .await
                .unwrap()
        }
    }
    async fn acceptance() {
        let bytes = archive(true);
        let descriptor = FunctionPackageDocument::from_archive(&bytes).unwrap();
        let mut fixture = Fixture::new(820_000).await;
        let cursor = fixture.session.edit_cursor();
        let revision = fixture.session.revision();
        let plan = fixture.prepare(&bytes).await;
        let imported = plan.imported_assets();
        let identity = *imported.values().next().unwrap();
        assert!(fixture.session.state().catalog.assets.is_empty());
        assert_eq!(fixture.session.edit_cursor(), cursor);
        let result = fixture
            .session
            .accept_prepared_in_session(plan, cursor)
            .await;
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            result.diagnostics
        );
        assert_eq!(fixture.session.history_state().undo_len, 1);
        assert_eq!(fixture.session.revision(), revision);
        let actual = &fixture.session.state().working_copies[&identity.asset].bytes;
        assert_eq!(
            decode_function_package_document(actual).unwrap(),
            descriptor
        );
        let request = fixture.request(ProjectCommand::Undo);
        let cursor = fixture.session.edit_cursor();
        let result = fixture
            .session
            .accept_in_session(&ProjectSessionEditRequest {
                command: request,
                expected: cursor,
            })
            .await;
        assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
        assert!(fixture.session.state().catalog.assets.is_empty());
        let request = fixture.request(ProjectCommand::Redo);
        let cursor = fixture.session.edit_cursor();
        let result = fixture
            .session
            .accept_in_session(&ProjectSessionEditRequest {
                command: request,
                expected: cursor,
            })
            .await;
        assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
        let request = fixture.request(ProjectCommand::SaveAll);
        let cursor = fixture.session.edit_cursor();
        let saved = fixture.session.save_all_in_session(&request, cursor).await;
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            saved.command.diagnostics
        );
        let mut reopened = Session::open(
            fixture.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(850_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(FunctionPackageProjectAdapter))
            .unwrap();
        assert_eq!(
            reopened.state().catalog.assets[&identity.asset].kind,
            function_package_kind()
        );
        assert_eq!(
            reopened.state().catalog.revisions[&identity.revision.unwrap()]
                .blobs
                .len(),
            descriptor.chunks.len() + 1
        );
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn import_accept_undo_redo_save_reopen() {
        pollster::block_on(acceptance());
    }
    #[cfg(target_arch = "wasm32")]
    #[wasm_bindgen_test::wasm_bindgen_test]
    async fn import_accept_undo_redo_save_reopen() {
        acceptance().await;
    }

    async fn reject() {
        let bytes = archive(true);
        let mut fixture = Fixture::new(860_000).await;
        let before = fixture.session.state().clone();
        let cursor = fixture.session.edit_cursor();
        let (run, seal, graph) = fixture.stage(&bytes, true).await;
        let request = fixture.request(ProjectCommand::ImportResourceGraph {
            destination: ProjectEntryRef::Project {
                id: fixture.session.state().catalog.project_id,
            },
        });
        assert!(
            fixture
                .session
                .prepare_import_graph(&request, seal, graph, &Default::default())
                .await
                .is_err()
        );
        fixture
            .session
            .cancel_import(&run, &fixture.principal, &Default::default())
            .await
            .unwrap();
        assert_eq!(fixture.session.state(), &before);
        assert_eq!(fixture.session.edit_cursor(), cursor);
        assert_eq!(fixture.session.history_state().undo_len, 0);
        let (_, seal, graph) = fixture.stage(&bytes, false).await;
        let mut other = Fixture::new(880_000).await;
        let request = other.request(ProjectCommand::ImportResourceGraph {
            destination: ProjectEntryRef::Project {
                id: other.session.state().catalog.project_id,
            },
        });
        assert!(
            other
                .session
                .prepare_import_graph(&request, seal, graph, &Default::default())
                .await
                .is_err()
        );
        assert!(other.session.state().catalog.assets.is_empty());
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn partial_bad_chunk_and_cross_scope_seal_accept_nothing() {
        pollster::block_on(reject());
    }
    #[cfg(target_arch = "wasm32")]
    #[wasm_bindgen_test::wasm_bindgen_test]
    async fn partial_bad_chunk_and_cross_scope_seal_accept_nothing() {
        reject().await;
    }
    async fn resource_package_saved_images() {
        let bytes = archive(true);
        for corrupt_history in [false, true] {
            let mut fixture = Fixture::new(if corrupt_history { 910_000 } else { 900_000 }).await;
            let (_, seal, mut graph) = fixture.stage(&bytes, false).await;
            let node = &graph.assets[0];
            let key = node.key.clone();
            let source = ImportAssetIdentity {
                asset: fixture.ids.generate(),
                revision: Some(fixture.ids.generate()),
            };
            let current = ImportPackageSavedImage {
                revision: source.revision.unwrap(),
                hash: db::BlobId::for_bytes(&node.document),
                document: node.document.clone(),
                blobs: node.blobs.clone(),
            };
            let mut historical = current.clone();
            historical.revision = fixture.ids.generate();
            if corrupt_history {
                let mut document = decode_function_package_document(&historical.document).unwrap();
                document.archive_sha256 = format!("sha256:{}", "0".repeat(64));
                historical.document = encode_function_package_document(&document).unwrap();
                historical.hash = db::BlobId::for_bytes(&historical.document);
            }
            graph.package_project = Some(fixture.ids.generate());
            graph.package_sources.insert(key.clone(), source);
            graph
                .package_saved_images
                .insert(key, vec![current, historical]);
            let cursor = fixture.session.edit_cursor();
            let request = fixture.request(ProjectCommand::ImportResourceGraph {
                destination: ProjectEntryRef::Project {
                    id: fixture.session.state().catalog.project_id,
                },
            });
            let result = fixture
                .session
                .prepare_import_graph(&request, seal, graph, &Default::default())
                .await;
            if corrupt_history {
                assert!(result.is_err());
                assert!(fixture.session.state().catalog.assets.is_empty());
                assert_eq!(fixture.session.edit_cursor(), cursor);
            } else {
                let plan = result.unwrap();
                let identities = plan.imported_assets();
                let imported = identities.values().next().unwrap();
                assert_ne!(imported.asset, source.asset);
                assert_ne!(imported.revision, source.revision);
                let result = fixture
                    .session
                    .accept_prepared_in_session(plan, cursor)
                    .await;
                assert_eq!(
                    result.status,
                    ProjectSessionEditStatus::AcceptedInSession,
                    "{:?}",
                    result.diagnostics
                );
                assert_eq!(
                    fixture.session.state().catalog.revisions.len(),
                    2,
                    "saved-current is reused, historical remains a distinct revision"
                );
                let expected = FunctionPackageDocument::from_archive(&bytes).unwrap();
                assert_eq!(
                    decode_function_package_document(
                        &fixture.session.state().working_copies[&imported.asset].bytes
                    )
                    .unwrap(),
                    expected
                );
            }
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn resource_package_revalidates_saved_current_and_history() {
        pollster::block_on(resource_package_saved_images());
    }
    #[cfg(target_arch = "wasm32")]
    #[wasm_bindgen_test::wasm_bindgen_test]
    async fn resource_package_revalidates_saved_current_and_history() {
        resource_package_saved_images().await;
    }
    async fn query_imported_package() {
        use cell_semantics::{SemanticActionRequest, SemanticPath, SemanticRef, SemanticValue};
        let bytes = archive(true);
        let descriptor = FunctionPackageDocument::from_archive(&bytes).unwrap();
        let mut f = Fixture::new(920_000).await;
        let prepared = f.prepare(&bytes).await;
        let identity = *prepared.imported_assets().values().next().unwrap();
        let cursor = f.session.edit_cursor();
        let accepted = f.session.accept_prepared_in_session(prepared, cursor).await;
        assert_eq!(accepted.status, ProjectSessionEditStatus::AcceptedInSession);
        let project = f.session.state().catalog.project_id;
        let query = ProjectDomainQuery::new(identity.asset);
        let baseline = f.session.state().clone();
        let history = f.session.history_state();
        let cursor = f.session.edit_cursor();
        let view = f.session.query_domain(&f.principal, &query).await.unwrap();
        assert_eq!(f.session.state(), &baseline);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(view.project, project);
        assert_eq!(view.asset, identity.asset);
        assert_eq!(view.project_revision, f.session.revision());
        assert_eq!(view.snapshot.revision, view.document_revision);
        assert!(view.schema.operations.is_empty());
        assert!(!view.dirty);
        let root = &view.snapshot.nodes[0];
        let expected_root = SemanticRef::document_path(
            "blueprint.function_package".parse().unwrap(),
            identity.asset.into_raw(),
            SemanticPath::new(format!("projects/{project}/package")).unwrap(),
        );
        assert_eq!(root.reference, expected_root);
        // Project echoes the requested query scope; an unscoped document query
        // still returns the fully qualified package root above.
        assert_eq!(view.snapshot.scope, None);
        assert_eq!(
            root.properties[&"function_package.project".parse().unwrap()].value,
            SemanticValue::Reference(Box::new(SemanticRef::persistent(
                "project.project".parse().unwrap(),
                project.into_raw()
            )))
        );
        assert_eq!(
            root.properties[&"function_package.asset".parse().unwrap()].value,
            SemanticValue::Reference(Box::new(SemanticRef::persistent(
                "project.asset".parse().unwrap(),
                identity.asset.into_raw()
            )))
        );
        assert_eq!(
            root.properties[&"function_package.package_digest".parse().unwrap()].value,
            SemanticValue::Text(descriptor.package_digest.clone())
        );
        assert_eq!(
            root.properties[&"function_package.archive_sha256".parse().unwrap()].value,
            SemanticValue::Text(descriptor.archive_sha256.clone())
        );
        assert_eq!(
            root.properties[&"function_package.archive_bytes".parse().unwrap()].value,
            SemanticValue::Integer(bytes.len() as i64)
        );
        assert_eq!(
            root.properties[&"function_package.chunk_count".parse().unwrap()].value,
            SemanticValue::Integer(2)
        );
        assert!(root.state.read_only);
        assert!(root.affordances.is_empty());
        assert!(root.properties.values().all(|p| !p.mutable));
        let mut scoped = query.clone();
        scoped.query.scope = Some(expected_root.clone());
        let scoped_view = f.session.query_domain(&f.principal, &scoped).await.unwrap();
        assert_eq!(scoped_view.snapshot.scope, Some(expected_root.clone()));
        assert_eq!(scoped_view.snapshot.nodes, view.snapshot.nodes);
        assert_eq!(scoped_view.snapshot.revision, view.snapshot.revision);
        let foreign: db::ProjectId = f.ids.generate();
        scoped.query.scope = Some(SemanticRef::document_path(
            "blueprint.function_package".parse().unwrap(),
            identity.asset.into_raw(),
            SemanticPath::new(format!("projects/{foreign}/package")).unwrap(),
        ));
        assert_eq!(
            f.session
                .query_domain(&f.principal, &scoped)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::InvalidTarget
        );
        let unauthorized = PrincipalContext::new(f.ids.generate());
        assert!(f.session.query_domain(&unauthorized, &query).await.is_err());
        // Exercise the previously failing materialized author-document route.
        let materialized = f
            .session
            .read_domain_document(&f.principal, identity.asset)
            .await
            .unwrap();
        assert_eq!(
            decode_function_package_document(&materialized.bytes).unwrap(),
            descriptor
        );
        assert_eq!(
            f.session
                .query_domain(&f.principal, &query)
                .await
                .unwrap()
                .snapshot,
            view.snapshot
        );
        let request = f.request(ProjectCommand::ApplySemanticAction {
            asset: identity.asset,
            request: SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: expected_root,
                operation: "function_package.edit".parse().unwrap(),
                arguments: Default::default(),
                expected_revision: Some(view.document_revision),
                dry_run: false,
            },
        });
        let cursor = f.session.edit_cursor();
        let baseline = f.session.state().clone();
        let history = f.session.history_state();
        let rejected = f
            .session
            .accept_in_session(&ProjectSessionEditRequest {
                command: request,
                expected: cursor,
            })
            .await;
        assert_ne!(rejected.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(f.session.state(), &baseline);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.session.history_state(), history);
        let save = f.request(ProjectCommand::SaveAll);
        assert_eq!(
            f.session
                .save_all_in_session(&save, f.session.edit_cursor())
                .await
                .command
                .status,
            ProjectCommandStatus::Applied
        );
        let saved = f.session.query_domain(&f.principal, &query).await.unwrap();
        let current = f.session.state().catalog.assets[&identity.asset].current_revision;
        assert_eq!(current, identity.revision);
        let mut reopened = Session::open(
            f.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(940_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(FunctionPackageProjectAdapter))
            .unwrap();
        let before = reopened.state().clone();
        let recovered = reopened.query_domain(&f.principal, &query).await.unwrap();
        assert_eq!(reopened.state(), &before);
        assert_eq!(
            recovered, saved,
            "cold query retains the owning identities, document revision and exact digests"
        );
        assert_eq!(
            reopened.state().catalog.assets[&identity.asset].current_revision,
            current
        );
        let materialized = reopened
            .read_domain_document(&f.principal, identity.asset)
            .await
            .unwrap();
        assert_eq!(
            decode_function_package_document(&materialized.bytes).unwrap(),
            descriptor
        );
        assert_eq!(
            reopened.query_domain(&f.principal, &query).await.unwrap(),
            saved
        );
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn imported_package_domain_query_survives_materialization_save_and_cold_reopen() {
        pollster::block_on(query_imported_package());
    }
    #[cfg(target_arch = "wasm32")]
    #[wasm_bindgen_test::wasm_bindgen_test]
    async fn imported_package_domain_query_survives_materialization_save_and_cold_reopen() {
        query_imported_package().await;
    }
}
