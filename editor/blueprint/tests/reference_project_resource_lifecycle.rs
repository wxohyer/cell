//! C2–C5 integrated public resource lifecycle; same cases on NativeFs and real browser IDB.
#![cfg(feature = "memory-first-authoring")]
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use std::{collections::BTreeMap, sync::Arc};
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
const PROFILE: &str = "qa.r4c2c5.integrated.pair.v1";

struct Backend {
    #[cfg(not(target_arch = "wasm32"))]
    directory: std::path::PathBuf,
}
impl Backend {
    fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let id: ProjectCommandId = SystemIdGenerator.generate();
            let directory = std::path::Path::new("/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r4-normal-project/p3-r4c-asset-lifecycle/r4c2-c5-integrated/tests-source/runtime").join(id.to_string());
            std::fs::create_dir_all(&directory).unwrap();
            Self { directory }
        }
        #[cfg(target_arch = "wasm32")]
        Self {}
    }
    async fn provider(&self) -> ProjectStoreProviderHandle {
        #[cfg(not(target_arch = "wasm32"))]
        let provider: ProjectStoreProviderHandle = Arc::new(
            DesktopProjectStoreProvider::with_user_state_root(self.directory.join("user-state")),
        );
        #[cfg(target_arch = "wasm32")]
        let provider: ProjectStoreProviderHandle =
            std::rc::Rc::new(WebProjectStoreProvider::open().await.unwrap());
        provider
            .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
            .unwrap();
        provider
            .register_creation_template(Arc::new(
                BlueprintCreationTemplate::new(
                    PROFILE,
                    ["Graphs/A.bp", "Graphs/B.bp"]
                        .into_iter()
                        .map(|p| ProjectTemplateAsset {
                            kind: db::AssetKind::Blueprint,
                            path: db::AssetPath::new(p).unwrap(),
                            display_name: p.into(),
                        })
                        .collect(),
                )
                .unwrap(),
            ))
            .unwrap();
        provider
    }
    fn locator(&self, project: db::ProjectId) -> ProjectLocator {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = project;
            ProjectLocator::DesktopPath(self.directory.join("created.cell"))
        }
        #[cfg(target_arch = "wasm32")]
        {
            ProjectLocator::BrowserProject(project)
        }
    }
    async fn create(
        &self,
        provider: &ProjectStoreProviderHandle,
        pair: bool,
    ) -> ProjectSessionHandle {
        let request = ProjectCreateRequest {
            name: "R4C1 asset paths".into(),
            #[cfg(not(target_arch = "wasm32"))]
            locator: Some(ProjectLocator::DesktopPath(
                self.directory.join("created.cell"),
            )),
            #[cfg(target_arch = "wasm32")]
            locator: None,
        };
        let request = if pair {
            ProjectLifecycleRequest::create_with_profile(request, PROFILE.into())
        } else {
            ProjectLifecycleRequest::create(request)
        };
        match ProjectLifecycleCommands::trusted_local(provider.as_ref())
            .execute(request)
            .await
            .outcome
        {
            ProjectLifecycleOutcome::Created(session) => session,
            _ => panic!("formal Provider create failed; no fixture fallback"),
        }
    }
}
async fn edit(s: &ProjectSessionHandle, command: ProjectCommand) -> ProjectSessionEditResult {
    let original_command = format!("{command:?}");
    let id = SystemIdGenerator.generate();
    let from = s.edit_cursor().unwrap();
    let result = s
        .accept_session_edit(
            id,
            command,
            "R4A exact edit".into(),
            s.current_project_revision().unwrap(),
            from,
        )
        .await
        .unwrap_or_else(|error| {
            panic!("original command {original_command}; Port error: {error:?}")
        });
    assert_eq!(result.command_id, id);
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "original command {original_command}; complete result: {result:?}"
    );
    assert_eq!(result.from, from);
    assert_eq!(result.to.seq, from.seq + 1);
    result
}
async fn body(s: &ProjectSessionHandle, asset: db::AssetId) -> ProjectAuthorDocument {
    s.read_author_document(
        ProjectAuthorDocumentRequest {
            project: s.manifest().project_id,
            asset,
            expected_project_revision: s.current_project_revision().unwrap(),
            max_bytes: 32 << 20,
        },
        OperationContext::default(),
    )
    .await
    .unwrap()
}
async fn paths(
    s: &ProjectSessionHandle,
    source: ProjectAssetPathsSource,
) -> ProjectAssetPathsSourceView {
    let view = s
        .query_project_asset_paths_source(ProjectAssetPathsSourceQuery {
            project: s.manifest().project_id,
            expected_revision: s.current_project_revision().unwrap(),
            expected_cursor: s.edit_cursor().unwrap(),
            source,
        })
        .await
        .unwrap();
    assert_eq!(view.coverage, ProjectAssetPathsCoverage::AssetPathsOnly);
    assert_eq!(view.source, source);
    assert_eq!(view.project, s.manifest().project_id);
    assert_eq!(view.revision, s.current_project_revision().unwrap());
    assert_eq!(view.cursor, s.edit_cursor().unwrap());
    assert_eq!(view.read_only, source != ProjectAssetPathsSource::Author);
    view
}
async fn archive(
    s: &ProjectSessionHandle,
    source: ProjectResourceArchiveSource,
) -> ProjectResourceArchiveSourceView {
    let view = s
        .query_project_resource_archive_source(ProjectResourceArchiveSourceQuery {
            project: s.manifest().project_id,
            expected_revision: s.current_project_revision().unwrap(),
            expected_cursor: s.edit_cursor().unwrap(),
            source,
        })
        .await
        .unwrap();
    assert_eq!(view.coverage, ProjectResourceArchiveCoverage::MetadataOnly);
    assert_eq!(view.source, source);
    assert_eq!(view.project, s.manifest().project_id);
    assert_eq!(view.revision, s.current_project_revision().unwrap());
    assert_eq!(view.cursor, s.edit_cursor().unwrap());
    assert_eq!(
        view.read_only,
        source != ProjectResourceArchiveSource::Author
    );
    view
}
fn asset(id: db::AssetId) -> ProjectEntryRef {
    ProjectEntryRef::Asset { id }
}
fn folder(path: &str) -> ProjectEntryRef {
    ProjectEntryRef::Folder {
        path: db::AssetPath::new(path).unwrap(),
    }
}
fn root(s: &ProjectSessionHandle) -> ProjectEntryRef {
    ProjectEntryRef::Project {
        id: s.manifest().project_id,
    }
}
async fn create(s: &ProjectSessionHandle, parent: ProjectEntryRef, name: &str) -> db::AssetId {
    let before = s.current_catalog().unwrap();
    edit(
        s,
        ProjectCommand::CreateAsset {
            parent,
            name: name.into(),
            kind: db::AssetKind::Blueprint,
        },
    )
    .await;
    let after = s.current_catalog().unwrap();
    let ids: Vec<_> = after
        .assets
        .keys()
        .filter(|id| !before.assets.contains_key(id))
        .copied()
        .collect();
    assert_eq!(ids.len(), 1);
    let id = ids[0];
    assert_eq!(after.assets[&id].current_revision, None);
    let document = body(s, id).await;
    assert_eq!(document.asset, id);
    assert_eq!(document.saved_revision, None);
    assert_eq!(document.document.revision, 0);
    assert!(document.document.dirty);
    id
}
async fn move_existing_node(s: &ProjectSessionHandle, id: db::AssetId) {
    let original = body(s, id).await;
    let doc = decode_program(
        original
            .document
            .bytes
            .materialize(32 << 20)
            .unwrap()
            .as_ref(),
    )
    .unwrap();
    let definition = doc.attachment.inline_definition().unwrap();
    let graph = GraphTarget::Definition {
        definition: definition.id,
        graph: doc.main_graph,
    };
    let node = definition
        .graph(doc.main_graph)
        .unwrap()
        .nodes
        .first()
        .expect("the approved canonical Blueprint factory must provide its existing scalar node")
        .id;
    edit(
        s,
        ProjectCommand::ApplySemanticAction {
            asset: id,
            request: SemanticActionRequest {
                request_id: SystemIdGenerator.generate(),
                target: graph_semantic_ref(id.into_raw(), graph),
                operation: "blueprint.nodes_move".parse().unwrap(),
                arguments: BTreeMap::from([
                    (
                        "blueprint.nodes".parse().unwrap(),
                        SemanticValue::List(vec![SemanticValue::Reference(Box::new(
                            node_semantic_ref(id.into_raw(), graph, node),
                        ))]),
                    ),
                    (
                        "blueprint.positions".parse().unwrap(),
                        SemanticValue::List(vec![SemanticValue::List(vec![
                            SemanticValue::Number(96.0),
                            SemanticValue::Number(48.0),
                        ])]),
                    ),
                ]),
                expected_revision: Some(original.document.revision),
                dry_run: false,
            },
        },
    )
    .await;
    let changed = body(s, id).await;
    assert!(
        changed.document.dirty,
        "source move must really dirty the body"
    );
    assert_eq!(
        changed.document.revision,
        original.document.revision + 1,
        "source move must be a real revision change"
    );
    assert_ne!(
        changed.document.bytes.materialize(32 << 20).unwrap(),
        original.document.bytes.materialize(32 << 20).unwrap(),
        "copy must receive an actually changed source"
    );
}
async fn publish(
    s: &ProjectSessionHandle,
    scope: ProjectSessionSaveScope,
    policy: ProjectSessionSaveHistory,
) -> ProjectSessionSaveResult {
    let project_scope = matches!(scope, ProjectSessionSaveScope::Project);
    let original_save = format!("scope={scope:?}, policy={policy:?}");
    let plan = s
        .prepare_session_save_scoped_with_history(
            SystemIdGenerator.generate(),
            scope,
            policy,
            "integrated save".into(),
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .await
        .unwrap_or_else(|error| panic!("prepare {original_save}; Port error: {error:?}"));
    let result = s
        .apply_prepared_session_save(plan)
        .await
        .unwrap_or_else(|error| panic!("apply {original_save}; Port error: {error:?}"));
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{original_save}; complete result: {result:?}"
    );
    if project_scope {
        assert_eq!(publication_flags(s), (true, false, false));
    }
    result
}
fn publication_flags(s: &ProjectSessionHandle) -> (bool, bool, bool) {
    let lifecycle = s
        .query_session_lifecycle(
            s.manifest().project_id,
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .unwrap();
    (
        lifecycle.fully_published,
        lifecycle.unpublished,
        s.has_unsaved_author_changes().unwrap(),
    )
}
async fn noop(s: &ProjectSessionHandle, command: ProjectCommand) {
    let catalog = s.current_catalog().unwrap();
    let cursor = s.edit_cursor().unwrap();
    let history = s.history_state().unwrap();
    let result = s
        .accept_session_edit(
            SystemIdGenerator.generate(),
            command,
            "verified integrated noop".into(),
            s.current_project_revision().unwrap(),
            cursor,
        )
        .await
        .unwrap();
    assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(result.from, cursor);
    assert_eq!(result.to, cursor);
    assert!(result.changes.is_empty());
    assert!(result.diagnostics.is_empty());
    assert_eq!(s.current_catalog().unwrap(), catalog);
    assert_eq!(s.history_state().unwrap(), history);
}
async fn rejection(s: &ProjectSessionHandle, command: ProjectCommand, code: ProjectErrorCode) {
    let original_command = format!("{command:?}; expected Core code {code:?}");
    let before = s.current_catalog().unwrap();
    let cursor = s.edit_cursor().unwrap();
    let history = s.history_state().unwrap();
    let result = s
        .accept_session_edit(
            SystemIdGenerator.generate(),
            command,
            "exact integrated rejection".into(),
            s.current_project_revision().unwrap(),
            cursor,
        )
        .await
        .unwrap_or_else(|error| panic!("{original_command}; Port error: {error:?}"));
    assert_eq!(
        result.status,
        if code == ProjectErrorCode::Unsupported {
            ProjectSessionEditStatus::Unsupported
        } else {
            ProjectSessionEditStatus::Rejected
        },
        "{original_command}; complete result: {result:?}"
    );
    assert_eq!(result.from, cursor);
    assert_eq!(result.to, cursor);
    assert!(result.changes.is_empty());
    assert!(
        result.diagnostics.iter().any(|d| d.code == code),
        "{original_command}; complete result: {result:?}"
    );
    assert_eq!(s.current_catalog().unwrap(), before);
    assert_eq!(s.history_state().unwrap(), history);
    assert_eq!(s.edit_cursor().unwrap(), cursor);
}
async fn requires_project_save(s: &ProjectSessionHandle, scope: ProjectSessionSaveScope) {
    let catalog = s.current_catalog().unwrap();
    let history = s.history_state().unwrap();
    let cursor = s.edit_cursor().unwrap();
    let error = s
        .prepare_session_save_scoped_with_history(
            SystemIdGenerator.generate(),
            scope,
            ProjectSessionSaveHistory::Checkpoint,
            "requires whole resource selection".into(),
            s.current_project_revision().unwrap(),
            cursor,
        )
        .await
        .err()
        .expect("scope cannot invent a physical owner");
    assert_eq!(error.code(), ProjectSessionErrorCode::Unsupported);
    assert!(error.to_string().contains("requires_SaveAll"), "{error:?}");
    assert_eq!(s.current_catalog().unwrap(), catalog);
    assert_eq!(s.history_state().unwrap(), history);
    assert_eq!(s.edit_cursor().unwrap(), cursor);
}
async fn published(s: &ProjectSessionHandle) -> ProjectSavedPublicationSnapshot {
    let result = s
        .saved_publication_snapshot(
            s.manifest().project_id,
            s.current_project_revision().unwrap(),
        )
        .await
        .unwrap();
    let mut query = ProjectAssetQuery::new(s.manifest().project_id);
    query.expected_revision = Some(s.current_project_revision().unwrap());
    query.limit = 2;
    let page = s.query_saved_assets(query).await.unwrap();
    assert!(page.next_cursor.is_none());
    assert_eq!(page.assets.len(), result.catalog.assets.len());
    for entry in page.assets {
        assert_eq!(
            entry.saved_revision,
            result.catalog.assets[&entry.asset].current_revision
        );
        assert_eq!(
            entry.relative_path,
            result.catalog.assets[&entry.asset].path
        );
    }
    result
}
async fn cold(
    backend: &Backend,
    provider: ProjectStoreProviderHandle,
    s: ProjectSessionHandle,
) -> (ProjectStoreProviderHandle, ProjectSessionHandle) {
    let catalog = s.current_catalog().unwrap();
    let history = s.history_state().unwrap();
    let cursor = s.edit_cursor().unwrap();
    let project = s.manifest().project_id;
    let mut sources = Vec::new();
    for which in [
        ProjectAssetPathsSource::Author,
        ProjectAssetPathsSource::SelectedSaved,
        ProjectAssetPathsSource::Published,
    ] {
        sources.push(paths(&s, which).await);
    }
    let mut archives = Vec::new();
    for which in [
        ProjectResourceArchiveSource::Author,
        ProjectResourceArchiveSource::SelectedSaved,
        ProjectResourceArchiveSource::Published,
    ] {
        archives.push(archive(&s, which).await);
    }
    let physical = published(&s).await;
    s.flush_session_recovery().await.unwrap();
    let publication = publication_flags(&s);
    drop(s);
    drop(provider);
    let provider = backend.provider().await;
    let s = provider
        .open_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    assert_eq!(s.current_catalog().unwrap(), catalog);
    assert_eq!(s.history_state().unwrap(), history);
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    for expected in sources {
        assert_eq!(paths(&s, expected.source).await, expected);
    }
    for expected in archives {
        assert_eq!(archive(&s, expected.source).await, expected);
    }
    assert_eq!(published(&s).await.catalog, physical.catalog);
    assert_eq!(publication_flags(&s), publication);
    (provider, s)
}
async fn birth_joint_folder_archive_first_save_case() {
    let backend = Backend::new();
    let provider = backend.provider().await;
    let s = backend.create(&provider, false).await;
    assert!(s.current_catalog().unwrap().assets.is_empty());
    rejection(
        &s,
        ProjectCommand::CreateAsset {
            parent: root(&s),
            name: "Unsupported.scene".into(),
            kind: db::AssetKind::Scene,
        },
        ProjectErrorCode::Unsupported,
    )
    .await;
    for name in ["Container", "Destination", "Other"] {
        edit(
            &s,
            ProjectCommand::CreateFolder {
                parent: root(&s),
                name: name.into(),
            },
        )
        .await;
    }
    let before = s.current_catalog().unwrap();
    let cursor = s.edit_cursor().unwrap();
    let history = s.history_state().unwrap();
    let plan = s
        .prepare_session_edit(
            SystemIdGenerator.generate(),
            ProjectCommand::CreateAsset {
                parent: folder("Container"),
                name: "Cancelled.bp".into(),
                kind: db::AssetKind::Blueprint,
            },
            "cancel real birth".into(),
            s.current_project_revision().unwrap(),
            cursor,
        )
        .await
        .unwrap();
    drop(plan);
    assert_eq!(s.current_catalog().unwrap(), before);
    assert_eq!(s.history_state().unwrap(), history);
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    let a = create(&s, folder("Container"), "A.bp").await;
    let initial = body(&s, a).await;
    assert!(
        paths(&s, ProjectAssetPathsSource::SelectedSaved)
            .await
            .records
            .is_empty()
    );
    assert!(published(&s).await.catalog.assets.is_empty());
    requires_project_save(&s, ProjectSessionSaveScope::Document(a)).await;
    edit(
        &s,
        ProjectCommand::RenameEntry {
            target: folder("Container"),
            name: "Joint".into(),
        },
    )
    .await;
    assert_eq!(
        s.current_catalog().unwrap().assets[&a].path.as_str(),
        "Joint/A.bp"
    );
    edit(
        &s,
        ProjectCommand::MoveEntries {
            targets: vec![folder("Joint")],
            destination: folder("Destination"),
        },
    )
    .await;
    assert_eq!(
        s.current_catalog().unwrap().assets[&a].path.as_str(),
        "Destination/Joint/A.bp"
    );
    noop(
        &s,
        ProjectCommand::RenameEntry {
            target: folder("Destination/Joint"),
            name: "Joint".into(),
        },
    )
    .await;
    edit(
        &s,
        ProjectCommand::MoveEntries {
            targets: vec![folder("Destination/Joint"), folder("Other")],
            destination: folder("Destination"),
        },
    )
    .await;
    noop(
        &s,
        ProjectCommand::MoveEntries {
            targets: vec![folder("Destination/Joint"), folder("Destination/Other")],
            destination: folder("Destination"),
        },
    )
    .await;
    rejection(
        &s,
        ProjectCommand::MoveEntries {
            targets: vec![folder("Destination/Joint"), asset(a)],
            destination: root(&s),
        },
        ProjectErrorCode::Unsupported,
    )
    .await;
    edit(
        &s,
        ProjectCommand::DeleteEntries {
            targets: vec![folder("Destination/Joint")],
        },
    )
    .await;
    assert!(!s.current_catalog().unwrap().assets.contains_key(&a));
    let tomb = archive(&s, ProjectResourceArchiveSource::Author).await;
    assert_eq!(tomb.entries.len(), 1);
    assert_eq!(tomb.entries[0].target, folder("Destination/Joint"));
    assert_eq!(tomb.entries[0].assets[0].asset, a);
    assert!(
        archive(&s, ProjectResourceArchiveSource::Published)
            .await
            .entries
            .is_empty()
    );
    edit(
        &s,
        ProjectCommand::RestoreEntries {
            targets: vec![folder("Destination/Joint")],
        },
    )
    .await;
    assert_eq!(body(&s, a).await.document, initial.document);
    assert!(
        archive(&s, ProjectResourceArchiveSource::Author)
            .await
            .entries
            .is_empty()
    );
    publish(
        &s,
        ProjectSessionSaveScope::Project,
        ProjectSessionSaveHistory::Checkpoint,
    )
    .await;
    let saved = s.current_catalog().unwrap();
    let revision = saved.assets[&a].current_revision.unwrap();
    assert_eq!(saved.revisions[&revision].parent, None);
    assert_eq!(
        published(&s).await.catalog.assets[&a].current_revision,
        Some(revision)
    );
    edit(&s, ProjectCommand::Undo).await;
    assert_eq!(
        s.current_catalog().unwrap().assets[&a].current_revision,
        None
    );
    assert_eq!(s.current_catalog().unwrap().revisions, saved.revisions);
    assert!(
        paths(&s, ProjectAssetPathsSource::SelectedSaved)
            .await
            .records
            .is_empty()
    );
    assert!(published(&s).await.catalog.assets.contains_key(&a));
    // Logical Absent with the exact physical body already present: reuse its
    // real immutable pin; body hash alone is not a new-version justification.
    publish(
        &s,
        ProjectSessionSaveScope::Project,
        ProjectSessionSaveHistory::Checkpoint,
    )
    .await;
    assert_eq!(
        s.current_catalog().unwrap().assets[&a].current_revision,
        Some(revision)
    );
    assert_eq!(s.current_catalog().unwrap().revisions, saved.revisions);
    let noop_history = s.history_state().unwrap();
    let noop_revision = s.current_project_revision().unwrap();
    let noop_cursor = s.edit_cursor().unwrap();
    let no_change = s
        .save_all_session_edits(
            SystemIdGenerator.generate(),
            "already logically and physically selected".into(),
            noop_revision,
            noop_cursor,
        )
        .await
        .unwrap();
    assert_eq!(no_change.command.status, ProjectCommandStatus::Validated);
    assert_eq!(s.history_state().unwrap(), noop_history);
    assert_eq!(s.current_project_revision().unwrap(), noop_revision);
    assert_eq!(s.edit_cursor().unwrap(), noop_cursor);
    edit(&s, ProjectCommand::Undo).await; // logical selection becomes absent again.
    for _ in 0..6 {
        edit(&s, ProjectCommand::Undo).await;
    } // restore, delete, mixed move, move, rename, birth.
    let orphan = s.current_catalog().unwrap();
    assert!(!orphan.assets.contains_key(&a));
    assert!(orphan.retired_assets.contains_key(&a));
    assert_eq!(orphan.revisions, saved.revisions);
    assert!(
        archive(&s, ProjectResourceArchiveSource::Author)
            .await
            .entries
            .is_empty()
    );
    rejection(
        &s,
        ProjectCommand::RestoreEntries {
            targets: vec![asset(a)],
        },
        ProjectErrorCode::TargetNotFound,
    )
    .await;
    edit(&s, ProjectCommand::Redo).await;
    assert!(s.current_catalog().unwrap().assets.contains_key(&a));
    assert_eq!(
        body(&s, a)
            .await
            .document
            .bytes
            .materialize(32 << 20)
            .unwrap(),
        initial.document.bytes.materialize(32 << 20).unwrap()
    );
    edit(&s, ProjectCommand::Undo).await;
    let b = create(&s, folder("Container"), "A.bp").await;
    assert_ne!(a, b);
    assert_eq!(s.history_state().unwrap().redo_len, 0);
    assert!(s.current_catalog().unwrap().retired_assets.contains_key(&a));
    let (provider, s) = cold(&backend, provider, s).await;
    assert!(published(&s).await.catalog.assets.contains_key(&a));
    assert!(!published(&s).await.catalog.assets.contains_key(&b));
    // 未保存的唯一活动资产进入墓碑；空活动集发布不能把墓碑的 dirty 当成作者改动。
    let original_b = body(&s, b).await;
    assert!(original_b.document.dirty);
    assert_eq!(original_b.saved_revision, None);
    edit(
        &s,
        ProjectCommand::DeleteEntries {
            targets: vec![asset(b)],
        },
    )
    .await;
    assert!(s.current_catalog().unwrap().assets.is_empty());
    let tomb = archive(&s, ProjectResourceArchiveSource::Author).await;
    assert_eq!(tomb.entries.len(), 1);
    assert_eq!(tomb.entries[0].target, asset(b));
    assert_eq!(tomb.entries[0].assets.len(), 1);
    assert_eq!(tomb.entries[0].assets[0].asset, b);
    publish(
        &s,
        ProjectSessionSaveScope::Project,
        ProjectSessionSaveHistory::Checkpoint,
    )
    .await;
    assert_eq!(publication_flags(&s), (true, false, false));
    let (_provider, s) = cold(&backend, provider, s).await;
    assert_eq!(
        archive(&s, ProjectResourceArchiveSource::Author)
            .await
            .entries,
        tomb.entries
    );
    edit(
        &s,
        ProjectCommand::RestoreEntries {
            targets: vec![asset(b)],
        },
    )
    .await;
    assert!(s.current_catalog().unwrap().assets.contains_key(&b));
    let restored_b = body(&s, b).await;
    assert_eq!(restored_b.document, original_b.document);
    assert_eq!(
        restored_b.document.bytes.materialize(32 << 20).unwrap(),
        original_b.document.bytes.materialize(32 << 20).unwrap()
    );
    assert!(restored_b.document.dirty);
    assert_eq!(restored_b.saved_revision, None);
    assert_eq!(publication_flags(&s), (false, true, true));
}
async fn copy_capacity_case() {
    let backend = Backend::new();
    let provider = backend.provider().await;
    let s = backend.create(&provider, true).await;
    let original = s.current_catalog().unwrap();
    let source = *original.assets.keys().next().unwrap();
    let document = body(&s, source).await;
    // Grow in bounded two-owner transactions so the per-command work budget
    // does not mask the separate limit on active owners.
    for count in (2..16).step_by(2) {
        let before = s.current_catalog().unwrap();
        assert_eq!(before.assets.len(), count);
        let depth = s.history_state().unwrap().undo_len;
        let copied = edit(
            &s,
            ProjectCommand::DuplicateAssets {
                assets: original.assets.keys().copied().collect(),
                destination: root(&s),
            },
        )
        .await;
        assert_eq!(copied.history.undo_len, depth + 1);
        let current = s.current_catalog().unwrap();
        assert_eq!(current.assets.len(), count + 2);
        for (id, record) in &before.assets {
            assert_eq!(&current.assets[id], record);
        }
    }
    let full = s.current_catalog().unwrap();
    assert_eq!(full.assets.len(), 16);
    rejection(
        &s,
        ProjectCommand::DuplicateAssets {
            assets: vec![source],
            destination: root(&s),
        },
        ProjectErrorCode::BudgetExceeded,
    )
    .await;
    assert_eq!(body(&s, source).await, document);
    edit(&s, ProjectCommand::Undo).await;
    assert_eq!(s.current_catalog().unwrap().assets.len(), 14);
    edit(&s, ProjectCommand::Redo).await;
    assert_eq!(s.current_catalog().unwrap().assets, full.assets);
}
async fn copy_main_selection_and_physical_republish_case() {
    for saved_source in [false, true] {
        let backend = Backend::new();
        let provider = backend.provider().await;
        let s = backend.create(&provider, false).await;
        let a = create(&s, root(&s), "A.bp").await;
        move_existing_node(&s, a).await;
        if saved_source {
            publish(
                &s,
                ProjectSessionSaveScope::Project,
                ProjectSessionSaveHistory::Checkpoint,
            )
            .await;
        }
        let before = s.current_catalog().unwrap();
        let source = body(&s, a).await;
        edit(
            &s,
            ProjectCommand::DuplicateAssets {
                assets: vec![a],
                destination: root(&s),
            },
        )
        .await;
        let copied = s.current_catalog().unwrap();
        let b = *copied
            .assets
            .keys()
            .find(|id| !before.assets.contains_key(id))
            .unwrap();
        assert_ne!(a, b);
        assert_eq!(copied.assets[&b].current_revision, None);
        assert!(body(&s, b).await.document.dirty);
        assert_eq!(body(&s, b).await.saved_revision, None);
        let left = decode_program(
            source
                .document
                .bytes
                .materialize(32 << 20)
                .unwrap()
                .as_ref(),
        )
        .unwrap();
        let right_body = body(&s, b).await;
        let right = decode_program(
            right_body
                .document
                .bytes
                .materialize(32 << 20)
                .unwrap()
                .as_ref(),
        )
        .unwrap();
        assert_ne!(
            left.attachment.inline_definition().unwrap().id,
            right.attachment.inline_definition().unwrap().id
        );
        assert_ne!(left.main_graph, right.main_graph);
        let left_ids: std::collections::BTreeSet<_> = left
            .attachment
            .inline_definition()
            .unwrap()
            .graph(left.main_graph)
            .unwrap()
            .nodes
            .iter()
            .map(|n| n.id)
            .collect();
        let right_ids: std::collections::BTreeSet<_> = right
            .attachment
            .inline_definition()
            .unwrap()
            .graph(right.main_graph)
            .unwrap()
            .nodes
            .iter()
            .map(|n| n.id)
            .collect();
        assert!(!left_ids.is_empty());
        assert_eq!(left_ids.len(), right_ids.len());
        assert!(left_ids.is_disjoint(&right_ids));
        if saved_source {
            assert!(
                copied.revisions.values().any(|r| r.asset_id == b),
                "formal copier preserves remapped immutable versions"
            );
        }
        requires_project_save(&s, ProjectSessionSaveScope::Document(b)).await;
        edit(
            &s,
            ProjectCommand::SetEntrypoint {
                role: "main".into(),
                asset: Some(b),
            },
        )
        .await;
        requires_project_save(&s, ProjectSessionSaveScope::Settings).await;
        edit(
            &s,
            ProjectCommand::DeleteEntries {
                targets: vec![asset(b)],
            },
        )
        .await;
        assert!(!s.current_catalog().unwrap().assets.contains_key(&b));
        edit(
            &s,
            ProjectCommand::RestoreEntries {
                targets: vec![asset(b)],
            },
        )
        .await;
        assert_eq!(
            s.current_catalog().unwrap().assets[&b].current_revision,
            None
        );
        assert!(body(&s, b).await.document.dirty);
        publish(
            &s,
            ProjectSessionSaveScope::Project,
            ProjectSessionSaveHistory::Checkpoint,
        )
        .await;
        let saved = s.current_catalog().unwrap();
        let first_b = saved.assets[&b].current_revision.unwrap();
        assert_eq!(saved.revisions[&first_b].parent, None);
        let blob_request = |owner, revision| ProjectResourceBlobRequest {
            project: s.manifest().project_id,
            asset: owner,
            revision,
            role: "content".into(),
            max_bytes: 32 << 20,
            expected_project_revision: Some(s.current_project_revision().unwrap()),
        };
        let original_blob = s
            .read_resource_blob(blob_request(b, first_b), OperationContext::default())
            .await
            .unwrap();

        // Old logical pair -> new author pair: Save's union must carry four Option edges.
        edit(
            &s,
            ProjectCommand::DeleteEntries {
                targets: vec![asset(a), asset(b)],
            },
        )
        .await;
        let c = create(&s, root(&s), "C.bp").await;
        let d = create(&s, root(&s), "D.bp").await;
        publish(
            &s,
            ProjectSessionSaveScope::Project,
            ProjectSessionSaveHistory::Checkpoint,
        )
        .await;
        let new = s.current_catalog().unwrap();
        assert_eq!(new.assets.len(), 2);
        assert!(published(&s).await.catalog.assets.contains_key(&c));
        assert!(published(&s).await.catalog.assets.contains_key(&d));
        // Exact immutable resource reads use known active-or-retired identity;
        // SavedPublication inventory and CurrentAuthor body discovery stay separate.
        assert!(new.retired_assets.contains_key(&b));
        let current_author = s
            .read_author_document(
                ProjectAuthorDocumentRequest {
                    project: s.manifest().project_id,
                    asset: b,
                    expected_project_revision: s.current_project_revision().unwrap(),
                    max_bytes: 32 << 20,
                },
                OperationContext::default(),
            )
            .await
            .unwrap_err();
        assert_eq!(current_author.code(), ProjectSessionErrorCode::NotFound);

        assert!(!published(&s).await.catalog.assets.contains_key(&b));
        let historical = s
            .read_resource_blob(blob_request(b, first_b), OperationContext::default())
            .await
            .unwrap();
        assert_eq!(historical.asset, b);
        assert_eq!(historical.revision, first_b);
        assert_eq!(historical.role, "content");
        assert_eq!(historical.blob, original_blob.blob);
        assert_eq!(historical.bytes, original_blob.bytes);
        let typed = s
            .read_saved_author_document(
                ProjectSavedAuthorDocumentRequest {
                    project: s.manifest().project_id,
                    asset: b,
                    revision: first_b,
                    expected_project_revision: s.current_project_revision().unwrap(),
                    max_bytes: 32 << 20,
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
        assert_eq!(typed.asset, b);
        assert_eq!(typed.revision, first_b);
        assert_eq!(typed.kind, db::AssetKind::Blueprint);
        assert_eq!(typed.hash, historical.blob);
        assert_eq!(typed.bytes, original_blob.bytes);

        let wrong_owner = s
            .read_resource_blob(blob_request(a, first_b), OperationContext::default())
            .await
            .unwrap_err();
        assert_eq!(wrong_owner.code(), ProjectSessionErrorCode::InvalidTarget);

        // Undo publication then author births/death: Author and Selected match old pair,
        // while Published remains the replacement pair. Save must physically republish.
        for _ in 0..4 {
            edit(&s, ProjectCommand::Undo).await;
        }
        let logical = s.current_catalog().unwrap();
        assert!(logical.assets.contains_key(&a) && logical.assets.contains_key(&b));
        assert!(published(&s).await.catalog.assets.contains_key(&c));
        requires_project_save(&s, ProjectSessionSaveScope::Document(a)).await;
        let revisions = logical.revisions.clone();
        let pins = logical
            .assets
            .iter()
            .map(|(id, a)| (*id, a.current_revision))
            .collect::<BTreeMap<_, _>>();
        let before_history = s.history_state().unwrap();
        let before_pr = s.current_project_revision().unwrap();
        publish(
            &s,
            ProjectSessionSaveScope::Project,
            ProjectSessionSaveHistory::Checkpoint,
        )
        .await;
        assert_ne!(s.current_project_revision().unwrap(), before_pr);
        assert_eq!(
            s.history_state().unwrap(),
            before_history,
            "physical-only republish does not create empty checkpoint"
        );
        assert_eq!(s.current_catalog().unwrap().revisions, revisions);
        for (id, pin) in pins {
            assert_eq!(
                s.current_catalog().unwrap().assets[&id].current_revision,
                pin
            );
            assert_eq!(
                published(&s).await.catalog.assets[&id].current_revision,
                pin
            );
        }
        let (_provider, _s) = cold(&backend, provider, s).await;
    }
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn integrated_birth_joint_folder_archive_first_save_and_permanent_identity() {
    pollster::block_on(birth_joint_folder_archive_first_save_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn integrated_birth_joint_folder_archive_first_save_and_permanent_identity() {
    birth_joint_folder_archive_first_save_case().await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn integrated_copy_active_owner_limit_and_atomic_undo() {
    pollster::block_on(copy_capacity_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn integrated_copy_active_owner_limit_and_atomic_undo() {
    copy_capacity_case().await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn integrated_copy_main_sparse_replacement_and_physical_republish() {
    pollster::block_on(copy_main_selection_and_physical_republish_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn integrated_copy_main_sparse_replacement_and_physical_republish() {
    copy_main_selection_and_physical_republish_case().await;
}
