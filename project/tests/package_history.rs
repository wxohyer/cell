#![cfg(not(target_arch = "wasm32"))]
//! Formal project sessions exercise distinct author and exact saved package images.
#[path = "support/import_graph.rs"]
mod support;

#[path = "current_project_fixture.rs"]
mod current_project_fixture;

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRef, SemanticValue};
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{AssetId, AssetKind, AssetPath, AssetRevisionId, BlobId, ProjectId};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

type SourceObservation = (ProjectId, AssetId, Option<AssetRevisionId>, BlobId);

#[derive(Default)]
struct ExactAdapter {
    observations: Mutex<Vec<SourceObservation>>,
    relations: bool,
}
fn invalid(message: impl ToString) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message.to_string())
}
impl ProjectDomainAdapter for ExactAdapter {
    fn domain(&self) -> SemanticName {
        support::DOMAIN.parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        support::TestAdapter::default().supports(kind)
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        support::TestAdapter::default().create_document(asset)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        support::TestAdapter::default().validate_document(bytes)
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        support::TestAdapter::default().referenced_assets(bytes)
    }
    fn validates_relations(&self) -> bool {
        self.relations
    }
    fn validate_relations(
        &self,
        _: AssetId,
        bytes: &[u8],
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        if !self.relations {
            return Ok(ProjectDomainRelationCheck::Complete);
        }
        let missing = self
            .referenced_assets(bytes)?
            .into_iter()
            .filter(|reference| {
                descriptors
                    .get(reference.asset, reference.pinned_revision)
                    .is_none()
            })
            .collect::<Vec<_>>();
        Ok(if missing.is_empty() {
            ProjectDomainRelationCheck::Complete
        } else {
            ProjectDomainRelationCheck::Require(missing)
        })
    }
    fn prepare_import_document(
        &self,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        support::TestAdapter::default().prepare_import_document(bytes, context)
    }
    fn apply_action(
        &self,
        asset: AssetId,
        _: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        if request.expected_revision != Some(revision) {
            return Err(invalid("stale fixture author"));
        }
        let Some(SemanticValue::Text(value)) =
            request.arguments.get(&"test.document".parse().unwrap())
        else {
            return Err(invalid("missing fixture document"));
        };
        let doc: support::TestDocument = serde_json::from_str(value).map_err(invalid)?;
        if doc.asset != Some(asset) {
            return Err(invalid("wrong fixture owner"));
        }
        self.validate_document(&doc.bytes())?;
        Ok(ProjectDomainApplyResult {
            bytes: doc.bytes(),
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
    fn prepare_package_document_with_sources(
        &self,
        _: AssetId,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
        identities: &ProjectDocumentIdentityMap,
        sources: &ProjectDomainDescriptors,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut document: support::TestDocument = serde_json::from_slice(bytes).map_err(invalid)?;
        let project = sources
            .project()
            .ok_or_else(|| invalid("missing original project proof"))?;
        for reference in self.referenced_assets(bytes)? {
            let hash = if let Some(pin) = reference.pinned_revision {
                let proof = sources
                    .get(reference.asset, Some(pin))
                    .ok_or_else(|| invalid("missing exact source"))?;
                if BlobId::for_bytes(&proof.bytes) != proof.hash {
                    return Err(invalid("bad exact hash"));
                }
                proof.hash
            } else {
                let proof = sources
                    .get_author(reference.asset)
                    .ok_or_else(|| invalid("missing original author"))?;
                if proof.project != project || BlobId::for_bytes(&proof.bytes) != proof.hash {
                    return Err(invalid("bad author proof"));
                }
                proof.hash
            };
            self.observations.lock().unwrap().push((
                project,
                reference.asset,
                reference.pinned_revision,
                hash,
            ));
        }
        document.asset = Some(context.identity.asset);
        for value in document.bindings.values_mut() {
            *value = identities.remap(*value)?;
        }
        for value in &mut document.direct_assets {
            *value = identities
                .remap(ImportAssetIdentity {
                    asset: *value,
                    revision: None,
                })?
                .asset;
        }
        Ok(document.bytes())
    }
}
async fn create(
    path: &std::path::Path,
    seed: u128,
    adapter: Arc<ExactAdapter>,
) -> DesktopProjectSession {
    let mut ids = SequenceIdGenerator::new(seed);
    let project = ids.generate();
    let workspace =
        db::ProjectWorkspace::create(path, db::ProjectManifest::new(project, "Exact images"))
            .unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(
            StorageScheme::Project,
            workspace.layout().resource_storage_root(),
        )
        .build()
        .unwrap();
    drop(
        db::ResourceRepository::create(storage, SequenceIdGenerator::new(seed), "Exact images")
            .await
            .unwrap(),
    );
    crate::current_project_fixture::initialize(path);
    let session = DesktopProjectSession::open(path, ProjectAccessMode::Writable)
        .await
        .unwrap();
    session.register_domain_adapter(adapter).unwrap();
    session
}
fn root(session: &DesktopProjectSession) -> ProjectEntryRef {
    ProjectEntryRef::Project {
        id: session.current_catalog().project_id,
    }
}
async fn author(session: &DesktopProjectSession, asset: AssetId) -> ProjectAuthorDocument {
    ProjectSessionQueryPort::read_author_document(
        session,
        ProjectAuthorDocumentRequest {
            project: session.current_catalog().project_id,
            asset,
            expected_project_revision: session.revision(),
            max_bytes: 1024 * 1024,
        },
        OperationContext::default(),
    )
    .await
    .unwrap()
}
async fn replace(
    session: &DesktopProjectSession,
    ids: &mut SequenceIdGenerator,
    asset: AssetId,
    doc: support::TestDocument,
) {
    let current = author(session, asset).await;
    let result = session
        .execute_command(
            ProjectCommand::ApplySemanticAction {
                asset,
                request: SemanticActionRequest {
                    request_id: ids.generate(),
                    target: SemanticRef::persistent(
                        support::DOMAIN.parse().unwrap(),
                        asset.into_raw(),
                    ),
                    operation: "test.replace".parse().unwrap(),
                    arguments: BTreeMap::from([(
                        "test.document".parse().unwrap(),
                        SemanticValue::Text(String::from_utf8(doc.bytes()).unwrap()),
                    )]),
                    expected_revision: Some(current.document.revision),
                    dry_run: false,
                },
            },
            "修改测试作者正文",
        )
        .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
}
fn save(session: &DesktopProjectSession, asset: AssetId) -> AssetRevisionId {
    let result = session
        .execute_command(
            ProjectCommand::CommitWorkingCopy {
                asset,
                message: "保存测试版本".into(),
            },
            "保存测试版本",
        )
        .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    session.current_catalog().assets[&asset]
        .current_revision
        .unwrap()
}

#[test]
fn author_source_verification_preserves_relation_budget_for_multiple_exact_versions() {
    pollster::block_on(async {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("relation-budget.cell");
        let adapter = Arc::new(ExactAdapter {
            relations: true,
            ..Default::default()
        });
        let source = create(&path, 4_110_000, adapter).await;
        let mut ids = SequenceIdGenerator::new(4_120_000);
        let context = OperationContext::default();
        let run = source
            .begin_import(ImportBudget::default(), source.revision(), context.clone())
            .await
            .unwrap();
        let seal = source.seal_import(&run, context.clone()).await.unwrap();
        let plan = source
            .prepare_import_graph(
                seal,
                ImportCandidateGraph {
                    assets: vec![
                        support::candidate("owner", AssetKind::Model),
                        support::candidate("child", AssetKind::Material),
                    ],
                    ..Default::default()
                },
                root(&source),
                "Saved relation roots".into(),
                source.revision(),
                context.clone(),
            )
            .await
            .unwrap();
        assert_eq!(
            source.apply_prepared(plan).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let catalog = source.current_catalog();
        let owner = catalog
            .asset_by_path(&AssetPath::new("Imported/owner.celltest").unwrap())
            .unwrap()
            .id;
        let child = catalog
            .asset_by_path(&AssetPath::new("Imported/child.celltest").unwrap())
            .unwrap()
            .id;
        let first = catalog.assets[&child].current_revision.unwrap();
        let first_bytes = author(&source, child).await.document.bytes;
        let mut child_doc: support::TestDocument = serde_json::from_slice(&first_bytes).unwrap();
        let padding = "x".repeat(1024);
        child_doc.note = format!("v2-{padding}");
        replace(&source, &mut ids, child, child_doc.clone()).await;
        let second = save(&source, child);
        assert_ne!(first, second);
        child_doc.note = format!("v3-{padding}");
        replace(&source, &mut ids, child, child_doc.clone()).await;
        let third = save(&source, child);
        let saved_bytes = author(&source, child).await.document.bytes;
        assert_ne!(second, third);
        child_doc.note = format!("v4-{padding}");
        replace(&source, &mut ids, child, child_doc).await;
        let mut owner_doc: support::TestDocument =
            serde_json::from_slice(&author(&source, owner).await.document.bytes).unwrap();
        owner_doc.bindings.insert(
            "material".into(),
            ImportAssetIdentity {
                asset: child,
                revision: Some(first),
            },
        );
        owner_doc.bindings.insert(
            "link".into(),
            ImportAssetIdentity {
                asset: child,
                revision: Some(second),
            },
        );
        owner_doc.direct_assets.push(child); // floating current V3 alongside historical V1/V2
        replace(&source, &mut ids, owner, owner_doc).await;
        save(&source, owner);
        let draft = author(&source, child).await;
        assert!(draft.document.dirty);
        assert_eq!(draft.saved_revision, Some(third));
        assert_eq!(draft.document.bytes.len(), saved_bytes.len());
        assert_ne!(draft.document.bytes, saved_bytes);
        let before = (
            source.current_catalog(),
            source.history_state(),
            source.author_cursor().unwrap(),
            std::fs::read(path.join(".cell/HEAD.json")).unwrap(),
        );

        // Reproduce the former verifier's cap through the REAL author reader.
        // This body is one image, but relation validation owns both Saved V3
        // and distinct Author V4; the owner also requires exact V1 and V2.
        let body_len = draft.document.bytes.len() as u64;
        let old_error = source
            .read_author_document(
                ProjectAuthorDocumentRequest {
                    project: before.0.project_id,
                    asset: child,
                    expected_project_revision: source.revision(),
                    max_bytes: body_len,
                },
                context.clone(),
            )
            .await
            .unwrap_err();
        assert_eq!(old_error.code(), ProjectSessionErrorCode::BudgetExceeded);
        assert!(
            old_error.provider_message().contains(&format!(
                "requested {}, budget {}",
                body_len * 2,
                body_len
            )),
            "{old_error}"
        );
        let package = export_resource_package(
            &source,
            &[ProjectEntryRef::Asset { id: owner }],
            context.clone(),
        )
        .await
        .unwrap();
        assert_eq!(package.asset_count, 2);
        assert_eq!(package.source.assets().len(), 2);
        package
            .source
            .verify_fresh(&source, &context)
            .await
            .unwrap();
        assert_eq!(author(&source, child).await, draft);
        assert_eq!(
            (
                source.current_catalog(),
                source.history_state(),
                source.author_cursor().unwrap(),
                std::fs::read(path.join(".cell/HEAD.json")).unwrap()
            ),
            before
        );
        let tiny = package
            .source
            .verify_fresh(&source, &context.clone().with_budget(1))
            .await
            .unwrap_err();
        assert_eq!(
            tiny.code(),
            ProjectSessionErrorCode::BudgetExceeded,
            "caller budget is not relaxed"
        );

        // The larger VALIDATION allowance cannot substitute V2 for exact V1.
        let first_hash = BlobId::for_bytes(&first_bytes);
        let hex = first_hash.hex();
        std::fs::write(
            path.join(format!(".cell/objects/{}/{hex}", &hex[..2])),
            b"damaged historical V1",
        )
        .unwrap();
        assert!(
            package
                .source
                .verify_fresh(&source, &context)
                .await
                .is_err()
        );
        assert_eq!(
            (
                source.current_catalog(),
                source.history_state(),
                source.author_cursor().unwrap(),
                std::fs::read(path.join(".cell/HEAD.json")).unwrap()
            ),
            before
        );
    });
}
#[test]
fn old_pin_and_current_author_have_distinct_exact_images_after_one_import_undo_and_reopen() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let source_path = dir.path().join("source.cell");
        let source = create(&source_path, 4_010_000, Arc::new(ExactAdapter::default())).await;
        let path = dir.path().join("target.cell");
        let adapter = Arc::new(ExactAdapter::default());
        let target = create(&path, 4_020_000, adapter.clone()).await;
        let mut ids = SequenceIdGenerator::new(4_030_000);
        let context = OperationContext::default();
        let run = source
            .begin_import(ImportBudget::default(), source.revision(), context.clone())
            .await
            .unwrap();
        let seal = source.seal_import(&run, context.clone()).await.unwrap();
        let graph = ImportCandidateGraph {
            assets: vec![
                support::candidate("owner", AssetKind::Model),
                support::candidate("child", AssetKind::Material),
            ],
            ..Default::default()
        };
        let plan = source
            .prepare_import_graph(
                seal,
                graph,
                root(&source),
                "初始资源".into(),
                source.revision(),
                context.clone(),
            )
            .await
            .unwrap();
        assert_eq!(
            source.apply_prepared(plan).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let catalog = source.current_catalog();
        let owner = catalog
            .asset_by_path(&AssetPath::new("Imported/owner.celltest").unwrap())
            .unwrap()
            .id;
        let child = catalog
            .asset_by_path(&AssetPath::new("Imported/child.celltest").unwrap())
            .unwrap()
            .id;
        let first = catalog.assets[&child].current_revision.unwrap();
        let first_bytes = author(&source, child).await.document.bytes;
        let mut doc: support::TestDocument = serde_json::from_slice(&first_bytes).unwrap();
        doc.note = "第二保存版本".into();
        replace(&source, &mut ids, child, doc.clone()).await;
        let second = save(&source, child);
        assert_ne!(first, second);
        let second_bytes = author(&source, child).await.document.bytes;
        doc.note = "第三未保存作者正文".into();
        replace(&source, &mut ids, child, doc).await;
        let draft = author(&source, child).await;
        assert!(draft.document.dirty);
        let mut owner_doc: support::TestDocument =
            serde_json::from_slice(&author(&source, owner).await.document.bytes).unwrap();
        owner_doc.bindings.insert(
            "material".into(),
            ImportAssetIdentity {
                asset: child,
                revision: Some(first),
            },
        );
        owner_doc.bindings.insert(
            "link".into(),
            ImportAssetIdentity {
                asset: child,
                revision: None,
            },
        );
        replace(&source, &mut ids, owner, owner_doc).await;
        save(&source, owner);
        let draft = author(&source, child).await;
        let source_before = source.current_catalog();
        let source_history = source.history_state();
        let head_before = std::fs::read(source_path.join(".cell/HEAD.json")).unwrap();
        let package = export_resource_package(
            &source,
            &[ProjectEntryRef::Asset { id: owner }],
            context.clone(),
        )
        .await
        .unwrap();
        assert_eq!(package.asset_count, 2);
        assert_eq!(source.current_catalog(), source_before);
        assert_eq!(source.history_state(), source_history);
        assert_eq!(author(&source, child).await, draft);
        assert_eq!(
            std::fs::read(source_path.join(".cell/HEAD.json")).unwrap(),
            head_before
        );
        // The saved read has the same exact-identity and byte-budget gate as resource reads.
        let saved_request = ProjectSavedAuthorDocumentRequest {
            project: source_before.project_id,
            asset: child,
            revision: first,
            expected_project_revision: source.revision(),
            max_bytes: 1024 * 1024,
        };
        let read = ProjectSessionQueryPort::read_saved_author_document(
            &source,
            saved_request.clone(),
            context.clone(),
        )
        .await
        .unwrap();
        assert_eq!(read.bytes.as_slice(), first_bytes.as_ref());
        let mut wrong_owner = saved_request.clone();
        wrong_owner.revision = source_before.assets[&owner].current_revision.unwrap();
        assert_eq!(
            ProjectSessionQueryPort::read_saved_author_document(
                &source,
                wrong_owner,
                context.clone()
            )
            .await
            .unwrap_err()
            .code(),
            ProjectSessionErrorCode::InvalidTarget
        );
        let mut tiny = saved_request.clone();
        tiny.max_bytes = 1;
        assert!(
            ProjectSessionQueryPort::read_saved_author_document(&source, tiny, context.clone())
                .await
                .is_err()
        );
        let mut stale = saved_request.clone();
        stale.expected_project_revision = ProjectRevision::INITIAL;
        assert_eq!(
            ProjectSessionQueryPort::read_saved_author_document(&source, stale, context.clone())
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::RevisionConflict
        );
        let cancelled = OperationContext::default();
        cancelled.cancellation.cancel();
        assert!(
            ProjectSessionQueryPort::read_saved_author_document(
                &source,
                saved_request,
                cancelled.clone()
            )
            .await
            .is_err()
        );
        assert!(
            export_resource_package(&source, &[ProjectEntryRef::Asset { id: owner }], cancelled)
                .await
                .is_err()
        );
        assert_eq!(source.current_catalog(), source_before);
        assert_eq!(source.history_state(), source_history);
        assert_eq!(author(&source, child).await, draft);
        // A sealed package must contain the actual historical bytes, not just an old ID.
        let bad = rewrite_manifest(&package.bytes, |manifest| {
            let assets = manifest["assets"].as_array_mut().unwrap();
            let child = assets
                .iter_mut()
                .find(|a| a["source"]["asset"] == serde_json::to_value(child).unwrap())
                .unwrap();
            child["saved_images"]
                .as_array_mut()
                .unwrap()
                .retain(|i| i["revision"] != serde_json::to_value(first).unwrap());
        });
        let target_before = target.current_catalog();
        let target_history = target.history_state();
        assert!(
            import_resource_package(
                &target,
                &bad,
                root(&target),
                target.revision(),
                context.clone()
            )
            .await
            .is_err()
        );
        assert_eq!(target.current_catalog(), target_before);
        assert_eq!(target.history_state(), target_history);
        let bad_hash = rewrite_manifest(&package.bytes, |manifest| {
            let assets = manifest["assets"].as_array_mut().unwrap();
            let child = assets
                .iter_mut()
                .find(|a| a["source"]["asset"] == serde_json::to_value(child).unwrap())
                .unwrap();
            child["saved_images"][0]["hash"] =
                serde_json::to_value(BlobId::for_bytes(b"forged")).unwrap();
        });
        assert!(
            import_resource_package(
                &target,
                &bad_hash,
                root(&target),
                target.revision(),
                context.clone()
            )
            .await
            .is_err()
        );
        assert_eq!(target.current_catalog(), target_before);
        assert_eq!(target.history_state(), target_history);
        let before = target.history_state();
        let imported = import_resource_package(
            &target,
            &package.bytes,
            root(&target),
            target.revision(),
            context.clone(),
        )
        .await
        .unwrap();
        assert_eq!(
            imported.status,
            ProjectCommandStatus::Applied,
            "{imported:?}"
        );
        assert_eq!(target.history_state().undo_len, before.undo_len + 1);
        let catalog = target.current_catalog();
        let new_owner = catalog
            .assets
            .values()
            .find(|a| a.display_name == "owner")
            .unwrap()
            .id;
        let new_child = catalog
            .assets
            .values()
            .find(|a| a.display_name == "child")
            .unwrap()
            .id;
        let body: support::TestDocument =
            serde_json::from_slice(&author(&target, new_owner).await.document.bytes).unwrap();
        let pin = body.bindings["material"];
        assert_eq!(pin.asset, new_child);
        assert_eq!(
            body.bindings["link"],
            ImportAssetIdentity {
                asset: new_child,
                revision: None
            }
        );
        assert_ne!(pin.revision, Some(first));
        assert_ne!(pin.revision, catalog.assets[&new_child].current_revision);
        let exact = ProjectSessionQueryPort::read_saved_author_document(
            &target,
            ProjectSavedAuthorDocumentRequest {
                project: catalog.project_id,
                asset: new_child,
                revision: pin.revision.unwrap(),
                expected_project_revision: target.revision(),
                max_bytes: 1024 * 1024,
            },
            context.clone(),
        )
        .await
        .unwrap();
        assert_eq!(
            serde_json::from_slice::<support::TestDocument>(&exact.bytes)
                .unwrap()
                .note,
            "small author descriptor"
        );
        assert_eq!(
            serde_json::from_slice::<support::TestDocument>(
                &author(&target, new_child).await.document.bytes
            )
            .unwrap()
            .note,
            "第三未保存作者正文"
        );
        let images: Vec<_> = catalog
            .revisions
            .values()
            .filter(|r| r.asset_id == new_child)
            .collect();
        assert_eq!(
            images.len(),
            3,
            "active author, exact old pin and saved baseline"
        );
        {
            let observed = adapter.observations.lock().unwrap();
            assert!(observed.iter().any(|row| *row
                == (
                    source_before.project_id,
                    child,
                    Some(first),
                    BlobId::for_bytes(&first_bytes)
                )));
            assert!(observed.iter().any(|row| *row
                == (
                    source_before.project_id,
                    child,
                    None,
                    BlobId::for_bytes(&draft.document.bytes)
                )));
        }
        assert_ne!(
            BlobId::for_bytes(&first_bytes),
            BlobId::for_bytes(&second_bytes)
        );
        assert_eq!(
            target
                .execute_command(ProjectCommand::Undo, "撤销整个包")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert!(target.current_catalog().assets.is_empty());
        assert_eq!(
            target
                .execute_command(ProjectCommand::Redo, "重做整个包")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let catalog = target.current_catalog();
        drop(target);
        let reopened = DesktopProjectSession::open(&path, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        reopened.register_domain_adapter(adapter).unwrap();
        assert_eq!(reopened.current_catalog(), catalog);
        assert_eq!(
            serde_json::from_slice::<support::TestDocument>(
                &author(&reopened, new_child).await.document.bytes
            )
            .unwrap()
            .note,
            "第三未保存作者正文"
        );
    });
}

fn rewrite_manifest(bytes: &[u8], edit: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    use std::io::{Read, Write};
    let mut expanded = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .read_to_end(&mut expanded)
        .unwrap();
    assert_eq!(&expanded[..8], b"CELLPKB1");
    let length = u64::from_le_bytes(expanded[8..16].try_into().unwrap()) as usize;
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&expanded[16..16 + length]).unwrap();
    edit(&mut manifest);
    let encoded = serde_json::to_vec(&manifest).unwrap();
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gzip.write_all(b"CELLPKB1").unwrap();
    gzip.write_all(&(encoded.len() as u64).to_le_bytes())
        .unwrap();
    gzip.write_all(&encoded).unwrap();
    gzip.write_all(&expanded[16 + length..]).unwrap();
    gzip.finish().unwrap()
}
