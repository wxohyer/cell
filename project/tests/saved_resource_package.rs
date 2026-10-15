#![cfg(not(target_arch = "wasm32"))]
//! Saved-only publishing shares the portable codec without reading dirty author bodies.
#[path = "current_project_fixture.rs"]
mod current_project_fixture;
#[path = "support/import_graph.rs"]
mod support;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRef, SemanticValue};
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{AssetId, AssetKind, AssetPath, AssetRevisionId, BlobId};
use std::{collections::BTreeMap, sync::Arc};
struct Editable {
    companions: bool,
}
impl ProjectDomainAdapter for Editable {
    fn domain(&self) -> SemanticName {
        support::DOMAIN.parse().unwrap()
    }
    fn supports(&self, k: &AssetKind) -> bool {
        support::TestAdapter::default().supports(k)
    }
    fn packages_with_referenced_assets(&self, k: &AssetKind) -> bool {
        self.companions && *k == AssetKind::Model
    }
    fn create_document(&self, a: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        support::TestAdapter::default().create_document(a)
    }
    fn validate_document(&self, b: &[u8]) -> Result<(), ProjectCommandError> {
        support::TestAdapter::default().validate_document(b)
    }
    fn referenced_assets(
        &self,
        b: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        support::TestAdapter::default().referenced_assets(b)
    }
    fn prepare_import_document(
        &self,
        b: &[u8],
        c: &ImportDocumentContext<'_>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        support::TestAdapter::default().prepare_import_document(b, c)
    }
    fn prepare_package_document_with_identities(
        &self,
        a: AssetId,
        b: &[u8],
        c: &ImportDocumentContext<'_>,
        m: &ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        support::TestAdapter::default().prepare_package_document_with_identities(a, b, c, m)
    }
    fn validate_import_blob(
        &self,
        k: &AssetKind,
        b: &[u8],
        r: &str,
        v: &[u8],
    ) -> Result<(), ProjectCommandError> {
        support::TestAdapter::default().validate_import_blob(k, b, r, v)
    }
    fn apply_action(
        &self,
        a: AssetId,
        _: &[u8],
        rev: u64,
        r: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        assert_eq!(r.expected_revision, Some(rev));
        let Some(SemanticValue::Text(value)) = r.arguments.get(&"test.document".parse().unwrap())
        else {
            panic!("missing fixture body")
        };
        let doc: support::TestDocument = serde_json::from_str(value).unwrap();
        assert_eq!(doc.asset, Some(a));
        self.validate_document(&doc.bytes())?;
        Ok(ProjectDomainApplyResult {
            bytes: doc.bytes(),
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
}
async fn create(path: &std::path::Path, seed: u128, companions: bool) -> DesktopProjectSession {
    let mut ids = SequenceIdGenerator::new(seed);
    let project = ids.generate();
    let workspace =
        db::ProjectWorkspace::create(path, db::ProjectManifest::new(project, "Saved export"))
            .unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(
            StorageScheme::Project,
            workspace.layout().resource_storage_root(),
        )
        .build()
        .unwrap();
    drop(
        db::ResourceRepository::create(storage, SequenceIdGenerator::new(seed), "Saved export")
            .await
            .unwrap(),
    );
    current_project_fixture::initialize(path);
    let session = DesktopProjectSession::open(path, ProjectAccessMode::Writable)
        .await
        .unwrap();
    session
        .register_domain_adapter(Arc::new(Editable { companions }))
        .unwrap();
    session
}
fn root(s: &DesktopProjectSession) -> ProjectEntryRef {
    ProjectEntryRef::Project {
        id: s.current_catalog().project_id,
    }
}
async fn body(s: &DesktopProjectSession, a: AssetId) -> ProjectAuthorDocument {
    ProjectSessionQueryPort::read_author_document(
        s,
        ProjectAuthorDocumentRequest {
            project: s.current_catalog().project_id,
            asset: a,
            expected_project_revision: s.revision(),
            max_bytes: 1024 * 1024,
        },
        OperationContext::default(),
    )
    .await
    .unwrap()
}
async fn replace(s: &DesktopProjectSession, a: AssetId, doc: support::TestDocument) {
    let old = body(s, a).await;
    let result = s
        .execute_command(
            ProjectCommand::ApplySemanticAction {
                asset: a,
                request: SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: SemanticRef::persistent(support::DOMAIN.parse().unwrap(), a.into_raw()),
                    operation: "test.replace".parse().unwrap(),
                    arguments: BTreeMap::from([(
                        "test.document".parse().unwrap(),
                        SemanticValue::Text(String::from_utf8(doc.bytes()).unwrap()),
                    )]),
                    expected_revision: Some(old.document.revision),
                    dry_run: false,
                },
            },
            "Change fixture",
        )
        .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied);
}
fn save(s: &DesktopProjectSession, a: AssetId) -> AssetRevisionId {
    assert_eq!(
        s.execute_command(
            ProjectCommand::CommitWorkingCopy {
                asset: a,
                message: "Save fixture".into()
            },
            "Save fixture"
        )
        .unwrap()
        .status,
        ProjectCommandStatus::Applied
    );
    s.current_catalog().assets[&a].current_revision.unwrap()
}
async fn initial(s: &DesktopProjectSession, graph: ImportCandidateGraph) {
    let ctx = OperationContext::default();
    let run = s
        .begin_import(ImportBudget::default(), s.revision(), ctx.clone())
        .await
        .unwrap();
    let seal = s.seal_import(&run, ctx.clone()).await.unwrap();
    let plan = s
        .prepare_import_graph(seal, graph, root(s), "Fixture".into(), s.revision(), ctx)
        .await
        .unwrap();
    assert_eq!(
        s.apply_prepared(plan).await.unwrap().status,
        ProjectCommandStatus::Applied
    );
}
fn asset(s: &DesktopProjectSession, name: &str) -> AssetId {
    s.current_catalog()
        .asset_by_path(&AssetPath::new(format!("Imported/{name}.celltest")).unwrap())
        .unwrap()
        .id
}
#[test]
fn saved_export_keeps_old_pin_current_and_dirty_author_distinct_and_roundtrips() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let source_path = dir.path().join("source.cell");
        let s = create(&source_path, 7_500_000, false).await;
        initial(
            &s,
            ImportCandidateGraph {
                assets: vec![
                    support::candidate("owner", AssetKind::Model),
                    support::candidate("child", AssetKind::Material),
                ],
                ..Default::default()
            },
        )
        .await;
        let owner = asset(&s, "owner");
        let child = asset(&s, "child");
        let old = s.current_catalog().assets[&child].current_revision.unwrap();
        let old_bytes = body(&s, child).await.document.bytes;
        let mut doc: support::TestDocument = serde_json::from_slice(&old_bytes).unwrap();
        doc.note = "second saved image".into();
        replace(&s, child, doc.clone()).await;
        let current = save(&s, child);
        let current_bytes = body(&s, child).await.document.bytes;
        let mut parent: support::TestDocument =
            serde_json::from_slice(&body(&s, owner).await.document.bytes).unwrap();
        parent.bindings.insert(
            "material".into(),
            ImportAssetIdentity {
                asset: child,
                revision: Some(old),
            },
        );
        parent.bindings.insert(
            "link".into(),
            ImportAssetIdentity {
                asset: child,
                revision: None,
            },
        );
        replace(&s, owner, parent).await;
        save(&s, owner);
        doc.note = "PRIVATE DIRTY AUTHOR MUST NOT SHIP".into();
        replace(&s, child, doc).await;
        let before = body(&s, child).await;
        assert!(before.document.dirty);
        let catalog = s.current_catalog();
        let history = s.history_state();
        let head = std::fs::read(source_path.join(".cell/HEAD.json")).unwrap();
        let exported = export_saved_resource_package(
            &s,
            &[ProjectEntryRef::Asset { id: owner }],
            s.revision(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert_eq!(exported.project, catalog.project_id);
        assert_eq!(exported.revision, s.revision());
        assert_eq!(exported.package.asset_count, 2);
        assert_eq!(exported.versions.len(), 3);
        let versions: Vec<_> = exported
            .versions
            .iter()
            .filter(|v| v.asset == child)
            .collect();
        assert_eq!(versions.len(), 2);
        for (pin, bytes) in [(old, old_bytes), (current, current_bytes)] {
            let v = versions.iter().find(|v| v.revision == pin).unwrap();
            assert_eq!(v.document, BlobId::for_bytes(&bytes));
            assert_eq!(v.document_bytes, bytes.len() as u64);
            assert_eq!(v.blobs.len(), 1);
            assert_eq!(v.blobs[0].blob, v.document);
        }
        validate_resource_package(&exported.package.bytes).unwrap();
        assert_eq!(s.current_catalog(), catalog);
        assert_eq!(s.history_state(), history);
        assert_eq!(body(&s, child).await.document.bytes, before.document.bytes);
        assert_eq!(
            std::fs::read(source_path.join(".cell/HEAD.json")).unwrap(),
            head
        );
        let target_path = dir.path().join("target.cell");
        let target = create(&target_path, 7_600_000, false).await;
        import_resource_package(
            &target,
            &exported.package.bytes,
            root(&target),
            target.revision(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        let new_child = target
            .current_catalog()
            .assets
            .values()
            .find(|a| a.display_name == "child")
            .unwrap()
            .id;
        let imported = body(&target, new_child).await;
        let value: support::TestDocument =
            serde_json::from_slice(&imported.document.bytes).unwrap();
        assert_eq!(value.note, "second saved image");
        drop(target);
        let reopened = DesktopProjectSession::open(&target_path, ProjectAccessMode::Writable)
            .await
            .unwrap();
        reopened
            .register_domain_adapter(Arc::new(Editable { companions: false }))
            .unwrap();
        let reopened_body = body(&reopened, new_child).await;
        let value: support::TestDocument =
            serde_json::from_slice(&reopened_body.document.bytes).unwrap();
        assert_eq!(value.note, "second saved image");
    });
}
#[test]
fn saved_export_follows_saved_refs_not_new_dirty_refs_and_preserves_default_author_export() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let s = create(&dir.path().join("source.cell"), 7_800_000, false).await;
        initial(
            &s,
            ImportCandidateGraph {
                assets: vec![
                    support::candidate("owner", AssetKind::Model),
                    support::candidate("saved", AssetKind::Material),
                    support::candidate("dirty", AssetKind::Material),
                ],
                ..Default::default()
            },
        )
        .await;
        let owner = asset(&s, "owner");
        let saved = asset(&s, "saved");
        let dirty = asset(&s, "dirty");
        let mut doc: support::TestDocument =
            serde_json::from_slice(&body(&s, owner).await.document.bytes).unwrap();
        doc.direct_assets = vec![saved];
        replace(&s, owner, doc.clone()).await;
        save(&s, owner);
        doc.note = "dirty root".into();
        doc.direct_assets = vec![dirty];
        replace(&s, owner, doc).await;
        let saved_export = export_saved_resource_package(
            &s,
            &[ProjectEntryRef::Asset { id: owner }],
            s.revision(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert!(saved_export.versions.iter().any(|v| v.asset == saved));
        assert!(!saved_export.versions.iter().any(|v| v.asset == dirty));
        let author_export = export_resource_package(
            &s,
            &[ProjectEntryRef::Asset { id: owner }],
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert_ne!(saved_export.package.bytes, author_export.bytes);
        assert!(body(&s, owner).await.document.dirty);
    });
}
#[test]
fn saved_export_rejects_stale_revision_and_cancel_without_touching_author_state() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let s = create(&dir.path().join("source.cell"), 7_900_000, false).await;
        let old = s.revision();
        initial(
            &s,
            ImportCandidateGraph {
                assets: vec![support::candidate("item", AssetKind::Material)],
                ..Default::default()
            },
        )
        .await;
        let before = s.current_catalog();
        let history = s.history_state();
        let error =
            export_saved_resource_package(&s, &[root(&s)], old, OperationContext::default())
                .await
                .unwrap_err();
        assert_eq!(error.code(), ProjectSessionErrorCode::RevisionConflict);
        let ctx = OperationContext::default();
        ctx.cancellation.cancel();
        assert!(
            export_saved_resource_package(&s, &[root(&s)], s.revision(), ctx)
                .await
                .is_err()
        );
        assert_eq!(s.current_catalog(), before);
        assert_eq!(s.history_state(), history);
    });
}
#[test]
fn saved_export_includes_companion_fixed_point_and_exact_shared_auxiliary_roles() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let s = create(&dir.path().join("source.cell"), 8_000_000, true).await;
        let ctx = OperationContext::default();
        let run = s
            .begin_import(ImportBudget::default(), s.revision(), ctx.clone())
            .await
            .unwrap();
        let blob = s
            .stage_import_blob(&run, &[support::BLOCK_BYTE; 8192], ctx.clone())
            .await
            .unwrap();
        let seal = s.seal_import(&run, ctx.clone()).await.unwrap();
        let plan = s
            .prepare_import_graph(
                seal,
                support::graph(blob),
                root(&s),
                "Graph".into(),
                s.revision(),
                ctx.clone(),
            )
            .await
            .unwrap();
        s.apply_prepared(plan).await.unwrap();
        let model = asset(&s, "model");
        let result = export_saved_resource_package(
            &s,
            &[ProjectEntryRef::Asset { id: model }],
            s.revision(),
            ctx,
        )
        .await
        .unwrap();
        assert_eq!(result.package.asset_count, 4);
        assert!(
            result
                .versions
                .iter()
                .any(|v| v.asset == asset(&s, "source"))
        );
        let roles: Vec<_> = result
            .versions
            .iter()
            .flat_map(|v| v.blobs.iter())
            .filter(|b| b.role != "content")
            .collect();
        assert_eq!(roles.len(), 2);
        assert_eq!(roles[0].blob, roles[1].blob);
        assert_eq!(roles[0].len, 8192);
        validate_resource_package(&result.package.bytes).unwrap();
    });
}

#[cfg(feature = "memory-first-authoring")]
#[test]
fn saved_export_refuses_a_new_accepted_asset_without_published_bytes() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let s = create(&dir.path().join("source.cell"), 8_100_000, false).await;
        let published = s.revision();
        let cursor = s.edit_cursor().unwrap();
        let mut ids = SequenceIdGenerator::new(8_200_000);
        let accepted = s
            .accept_session_edit(
                ids.generate(),
                ProjectCommand::CreateAsset {
                    parent: root(&s),
                    name: "unsaved.celltest".into(),
                    kind: AssetKind::Material,
                },
                "New unsaved asset".into(),
                published,
                cursor,
            )
            .await
            .unwrap();
        assert_eq!(accepted.status, ProjectSessionEditStatus::AcceptedInSession);
        let catalog = s.current_catalog();
        let history = s.history_state();
        let after = s.edit_cursor().unwrap();
        assert!(
            export_saved_resource_package(&s, &[root(&s)], published, OperationContext::default())
                .await
                .is_err()
        );
        assert_eq!(s.current_catalog(), catalog);
        assert_eq!(s.history_state(), history);
        assert_eq!(s.edit_cursor().unwrap(), after);
    });
}

#[test]
fn saved_export_rejects_corrupt_or_missing_saved_content_without_project_writes() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.cell");
        let s = create(&path, 8_500_000, false).await;
        initial(
            &s,
            ImportCandidateGraph {
                assets: vec![support::candidate("item", AssetKind::Material)],
                ..Default::default()
            },
        )
        .await;
        let id = asset(&s, "item");
        let catalog = s.current_catalog();
        let revision = catalog.assets[&id].current_revision.unwrap();
        let blob = catalog.revisions[&revision]
            .blobs
            .iter()
            .find(|b| b.role == "content")
            .unwrap()
            .blob;
        let hash = blob.hex();
        let object = db::ProjectLayout::new(&path)
            .unwrap()
            .resource_storage_root()
            .join("objects")
            .join(&hash[..2])
            .join(&hash);
        let original = std::fs::read(&object).unwrap();
        let head = std::fs::read(path.join(".cell/HEAD.json")).unwrap();
        let history = s.history_state();
        std::fs::write(&object, b"corrupt saved object").unwrap();
        assert!(
            export_saved_resource_package(
                &s,
                &[root(&s)],
                s.revision(),
                OperationContext::default()
            )
            .await
            .is_err()
        );
        std::fs::write(&object, &original).unwrap();
        std::fs::remove_file(&object).unwrap();
        assert!(
            export_saved_resource_package(
                &s,
                &[root(&s)],
                s.revision(),
                OperationContext::default()
            )
            .await
            .is_err()
        );
        std::fs::write(&object, original).unwrap();
        assert_eq!(s.current_catalog(), catalog);
        assert_eq!(s.history_state(), history);
        assert_eq!(std::fs::read(path.join(".cell/HEAD.json")).unwrap(), head);
    });
}
