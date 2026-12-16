//! R4B public Provider folders contract; same cases on NativeFs and real browser IDB.
#![cfg(feature = "memory-first-authoring")]
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_storage::OperationContext;
use std::sync::Arc;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
const PROFILE: &str = "qa.r4b3.folder.trash.pair.v1";

struct Backend {
    #[cfg(not(target_arch = "wasm32"))]
    directory: std::path::PathBuf,
}
impl Backend {
    fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let id: ProjectCommandId = SystemIdGenerator.generate();
            let directory = std::path::Path::new("/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r4-normal-project/p3-r4b3-folder-delete-restore/tests").join(id.to_string());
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
            name: "R4B folders".into(),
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
        .unwrap();
    assert_eq!(result.command_id, id);
    assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(result.from, from);
    assert_eq!(result.to.seq, from.seq + 1);
    result
}
async fn save(s: &ProjectSessionHandle, settings_only: bool) -> ProjectSessionSaveResult {
    let id = SystemIdGenerator.generate();
    let revision = s.current_project_revision().unwrap();
    let cursor = s.edit_cursor().unwrap();
    let result = if settings_only {
        s.save_settings_session_edits(id, "settings only".into(), revision, cursor)
            .await
    } else {
        s.save_all_session_edits(id, "all".into(), revision, cursor)
            .await
    }
    .unwrap();
    assert_eq!(result.command.command_id, id);
    assert_eq!(result.command.status, ProjectCommandStatus::Applied);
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
async fn folders(
    s: &ProjectSessionHandle,
    source: ProjectFoldersSource,
) -> ProjectFoldersSourceView {
    s.query_project_folders_source(ProjectFoldersSourceQuery {
        project: s.manifest().project_id,
        expected_revision: s.current_project_revision().unwrap(),
        expected_cursor: s.edit_cursor().unwrap(),
        source,
    })
    .await
    .unwrap()
}
fn create_command(s: &ProjectSessionHandle, parent: Option<&str>, name: &str) -> ProjectCommand {
    ProjectCommand::CreateFolder {
        parent: parent
            .map(|path| ProjectEntryRef::Folder {
                path: db::AssetPath::new(path).unwrap(),
            })
            .unwrap_or(ProjectEntryRef::Project {
                id: s.manifest().project_id,
            }),
        name: name.into(),
    }
}
async fn create_folder(
    s: &ProjectSessionHandle,
    parent: Option<&str>,
    name: &str,
) -> (ProjectSessionEditResult, ProjectCommandResultQuery) {
    let before = folders(s, ProjectFoldersSource::Author).await;
    let cursor = s.edit_cursor().unwrap();
    let cid = SystemIdGenerator.generate();
    let plan = s
        .prepare_session_edit(
            cid,
            create_command(s, parent, name),
            "R4B folder".into(),
            s.current_project_revision().unwrap(),
            cursor,
        )
        .await
        .unwrap();
    let query = plan.result_query(1 << 20).unwrap();
    let result = s.apply_prepared_session_edit(plan).await.unwrap();
    assert_eq!(result.command_id, cid);
    assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(result.from, cursor);
    assert_eq!(result.to.seq, cursor.seq + 1);
    let path = db::AssetPath::new(
        parent
            .map(|p| format!("{p}/{name}"))
            .unwrap_or_else(|| name.into()),
    )
    .unwrap();
    assert_eq!(result.changes.len(), 1);
    match &result.changes[0] {
        ProjectChange::EntryCreated { entry } => {
            assert_eq!(entry.key, ProjectEntryRef::Folder { path: path.clone() });
            assert_eq!(entry.kind, ProjectEntryKind::Folder);
            assert_eq!(entry.display_name, name);
            assert_eq!(entry.relative_path, Some(path.clone()));
            assert_eq!(entry.state, ProjectEntryState::Clean);
            assert_eq!(
                entry.parent,
                Some(
                    parent
                        .map(|p| ProjectEntryRef::Folder {
                            path: db::AssetPath::new(p).unwrap()
                        })
                        .unwrap_or(ProjectEntryRef::Project {
                            id: s.manifest().project_id
                        })
                )
            );
        }
        other => panic!("wrong original folder Diff: {other:?}"),
    }
    let after = folders(s, ProjectFoldersSource::Author).await;
    let mut expected = before.folders;
    expected.push(path);
    expected.sort();
    assert_eq!(after.folders, expected);
    assert_ne!(after.source_token, before.source_token);
    assert_ne!(after.folders_token, before.folders_token);
    assert_eq!(after.archive_token, before.archive_token);
    assert!(after.author_dirty_vs_selected);
    (result, query)
}
async fn same_folders_sources(s: &ProjectSessionHandle) -> Vec<ProjectFoldersSourceView> {
    let mut sources = Vec::new();
    for which in [
        ProjectFoldersSource::Author,
        ProjectFoldersSource::SelectedSaved,
        ProjectFoldersSource::Published,
    ] {
        sources.push(folders(s, which).await);
    }
    sources
}
async fn compare_sources(s: &ProjectSessionHandle, expected: &[ProjectFoldersSourceView]) {
    let actual = same_folders_sources(s).await;
    for (a, e) in actual.iter().zip(expected) {
        assert_eq!(a.coverage, ProjectFoldersCoverage::FoldersOnly);
        assert_eq!(a.folders, e.folders);
        assert_eq!(a.deleted_subtrees, e.deleted_subtrees);
        assert_eq!(a.source_token, e.source_token);
        assert_eq!(a.folders_token, e.folders_token);
        assert_eq!(a.archive_token, e.archive_token);
        assert_eq!(a.author_dirty_vs_selected, e.author_dirty_vs_selected);
    }
}
fn folder(path: &str) -> ProjectEntryRef {
    ProjectEntryRef::Folder {
        path: db::AssetPath::new(path).unwrap(),
    }
}
fn rename(path: &str, name: &str) -> ProjectCommand {
    ProjectCommand::RenameEntry {
        target: folder(path),
        name: name.into(),
    }
}
fn relocate(paths: &[&str], destination: ProjectEntryRef) -> ProjectCommand {
    ProjectCommand::MoveEntries {
        targets: paths.iter().map(|p| folder(p)).collect(),
        destination,
    }
}
async fn assert_paths(s: &ProjectSessionHandle, initial: &[db::AssetPath], extras: &[&str]) {
    let mut expected = initial.to_vec();
    expected.extend(extras.iter().map(|p| db::AssetPath::new(*p).unwrap()));
    expected.sort();
    assert_eq!(
        folders(s, ProjectFoldersSource::Author).await.folders,
        expected
    );
}
fn delete(paths: &[&str]) -> ProjectCommand {
    ProjectCommand::DeleteEntries {
        targets: paths.iter().map(|p| folder(p)).collect(),
    }
}
fn restore(paths: &[&str]) -> ProjectCommand {
    ProjectCommand::RestoreEntries {
        targets: paths.iter().map(|p| folder(p)).collect(),
    }
}
fn tomb(root: &str, paths: &[&str]) -> ProjectFolderTombstone {
    ProjectFolderTombstone {
        root: db::AssetPath::new(root).unwrap(),
        folders: paths
            .iter()
            .map(|p| db::AssetPath::new(*p).unwrap())
            .collect(),
    }
}
fn created(s: &ProjectSessionHandle, path: &str) -> ProjectChange {
    ProjectChange::EntryCreated {
        entry: Box::new(ProjectEntrySnapshot {
            key: folder(path),
            parent: Some(path.rsplit_once('/').map(|(p, _)| folder(p)).unwrap_or(
                ProjectEntryRef::Project {
                    id: s.manifest().project_id,
                },
            )),
            display_name: path.rsplit('/').next().unwrap().into(),
            relative_path: Some(db::AssetPath::new(path).unwrap()),
            kind: ProjectEntryKind::Folder,
            state: ProjectEntryState::Clean,
        }),
    }
}
async fn reject(s: &ProjectSessionHandle, command: ProjectCommand) {
    let before = same_folders_sources(s).await;
    let cursor = s.edit_cursor().unwrap();
    let history = s.history_state().unwrap();
    let catalog = s.current_catalog().unwrap();
    assert!(
        s.prepare_session_edit(
            SystemIdGenerator.generate(),
            command.clone(),
            "atomic trash rejection".into(),
            s.current_project_revision().unwrap(),
            cursor
        )
        .await
        .is_err(),
        "{command:?}"
    );
    compare_sources(s, &before).await;
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    assert_eq!(s.history_state().unwrap(), history);
    assert_eq!(s.current_catalog().unwrap(), catalog);
}
async fn lifecycle_case() {
    let backend = Backend::new();
    let provider = backend.provider().await;
    let s = backend.create(&provider, false).await;
    let initial = folders(&s, ProjectFoldersSource::Author).await;
    for (parent, name) in [
        (None, "Parent"),
        (Some("Parent"), "Child"),
        (Some("Parent/Child"), "Empty"),
        (None, "Destination"),
    ] {
        create_folder(&s, parent, name).await;
    }
    let before = same_folders_sources(&s).await;
    let cursor = s.edit_cursor().unwrap();
    let history = s.history_state().unwrap();
    let cancelled = s
        .prepare_session_edit(
            SystemIdGenerator.generate(),
            delete(&["Parent"]),
            "cancel delete".into(),
            s.current_project_revision().unwrap(),
            cursor,
        )
        .await
        .unwrap();
    drop(cancelled);
    compare_sources(&s, &before).await;
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    assert_eq!(s.history_state().unwrap(), history);
    let cid = SystemIdGenerator.generate();
    let plan = s
        .prepare_session_edit(
            cid,
            delete(&["Parent"]),
            "delete subtree".into(),
            s.current_project_revision().unwrap(),
            cursor,
        )
        .await
        .unwrap();
    let query = plan.result_query(1 << 20).unwrap();
    let result = s.apply_prepared_session_edit(plan).await.unwrap();
    assert_eq!(result.command_id, cid);
    assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(result.to.seq, cursor.seq + 1);
    assert_eq!(
        result.changes,
        vec![ProjectChange::EntryRemoved {
            target: folder("Parent")
        }]
    );
    assert_paths(&s, &initial.folders, &["Destination"]).await;
    assert_eq!(
        folders(&s, ProjectFoldersSource::Author)
            .await
            .deleted_subtrees,
        vec![tomb(
            "Parent",
            &["Parent", "Parent/Child", "Parent/Child/Empty"]
        )]
    );
    let deleted_state = same_folders_sources(&s).await;
    let deleted_cursor = s.edit_cursor().unwrap();
    let deleted_history = s.history_state().unwrap();
    let cancelled = s
        .prepare_session_edit(
            SystemIdGenerator.generate(),
            restore(&["Parent"]),
            "cancel restore".into(),
            s.current_project_revision().unwrap(),
            deleted_cursor,
        )
        .await
        .unwrap();
    drop(cancelled);
    compare_sources(&s, &deleted_state).await;
    assert_eq!(s.edit_cursor().unwrap(), deleted_cursor);
    assert_eq!(s.history_state().unwrap(), deleted_history);
    let undone = edit(&s, ProjectCommand::Undo).await;
    let expected_created = vec![
        created(&s, "Parent"),
        created(&s, "Parent/Child"),
        created(&s, "Parent/Child/Empty"),
    ];
    assert_eq!(undone.changes, expected_created);
    assert!(
        folders(&s, ProjectFoldersSource::Author)
            .await
            .deleted_subtrees
            .is_empty()
    );
    edit(&s, ProjectCommand::Redo).await;
    let restored = edit(&s, restore(&["Parent"])).await;
    assert_eq!(restored.changes, expected_created);
    edit(&s, ProjectCommand::Undo).await;
    edit(&s, ProjectCommand::Redo).await;
    edit(&s, rename("Parent", "Renamed")).await;
    edit(&s, relocate(&["Renamed"], folder("Destination"))).await;
    assert_paths(
        &s,
        &initial.folders,
        &[
            "Destination",
            "Destination/Renamed",
            "Destination/Renamed/Child",
            "Destination/Renamed/Child/Empty",
        ],
    )
    .await;
    // Standard roots are ordinary logical folders; deletion does not bootstrap them again.
    let removed = edit(&s, delete(&["UI"])).await;
    assert_eq!(
        removed.changes,
        vec![ProjectChange::EntryRemoved {
            target: folder("UI")
        }]
    );
    assert!(
        !s.current_explorer_snapshot()
            .unwrap()
            .entries
            .iter()
            .any(|e| e.key == folder("UI"))
    );
    assert!(s.current_browser_snapshot(Some(&folder("UI"))).is_err());
    edit(&s, restore(&["UI"])).await;
    let fact = s
        .query_command_result(&query, &OperationContext::default())
        .unwrap();
    assert!(matches!(fact, ProjectCommandResultState::Settled { .. }));
    let sources = same_folders_sources(&s).await;
    let project = s.manifest().project_id;
    let cursor = s.edit_cursor().unwrap();
    let history = s.history_state().unwrap();
    s.flush_session_recovery().await.unwrap();
    drop(s);
    drop(provider);
    let provider = backend.provider().await;
    let s = provider
        .open_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    compare_sources(&s, &sources).await;
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    assert_eq!(s.history_state().unwrap(), history);
    assert_eq!(
        s.query_command_result(&query, &OperationContext::default())
            .unwrap(),
        fact
    );
}
async fn conflicts_case() {
    let backend = Backend::new();
    let provider = backend.provider().await;
    let s = backend.create(&provider, true).await;
    for (parent, name) in [
        (None, "Parent"),
        (Some("Parent"), "Child"),
        (Some("Parent/Child"), "Empty"),
        (None, "Other"),
        (None, "Destination"),
    ] {
        create_folder(&s, parent, name).await;
    }
    let catalog = s.current_catalog().unwrap();
    let asset = *catalog.assets.keys().next().unwrap();
    let original_body = body(&s, asset).await;
    for command in [
        delete(&[]),
        delete(&["Parent", "Parent"]),
        delete(&["Parent", "Parent/Child"]),
        delete(&["Other", "Missing"]),
        delete(&["Graphs", "Missing"]),
        restore(&["Missing"]),
        ProjectCommand::DeleteEntries {
            targets: vec![folder("Graphs"), ProjectEntryRef::Asset { id: asset }],
        },
        ProjectCommand::DeleteEntries {
            targets: vec![ProjectEntryRef::Project {
                id: s.manifest().project_id,
            }],
        },
    ] {
        reject(&s, command).await;
        assert_eq!(body(&s, asset).await, original_body);
    }
    // Disjoint roots can be deleted together. A folder and its own asset overlap.
    let before = same_folders_sources(&s).await;
    let targets = vec![folder("Other"), ProjectEntryRef::Asset { id: asset }];
    let mixed = edit(
        &s,
        ProjectCommand::DeleteEntries {
            targets: targets.clone(),
        },
    )
    .await;
    assert_eq!(
        mixed.changes,
        targets
            .into_iter()
            .map(|target| ProjectChange::EntryRemoved { target })
            .collect::<Vec<_>>()
    );
    let remaining = s.current_catalog().unwrap();
    assert_eq!(remaining.assets.len(), 1);
    assert!(remaining.retired_assets.contains_key(&asset));
    assert_eq!(
        folders(&s, ProjectFoldersSource::Author)
            .await
            .deleted_subtrees,
        vec![tomb("Other", &["Other"])]
    );
    edit(&s, ProjectCommand::Undo).await;
    compare_sources(&s, &before).await;
    assert_eq!(s.current_catalog().unwrap().assets, catalog.assets);

    let deleted = edit(&s, delete(&["Graphs"])).await;
    assert_eq!(
        deleted.changes,
        vec![ProjectChange::EntryRemoved {
            target: folder("Graphs")
        }]
    );
    assert!(s.current_catalog().unwrap().assets.is_empty());
    let archive = s
        .query_project_resource_archive_source(ProjectResourceArchiveSourceQuery {
            project: s.manifest().project_id,
            expected_revision: s.current_project_revision().unwrap(),
            expected_cursor: s.edit_cursor().unwrap(),
            source: ProjectResourceArchiveSource::Author,
        })
        .await
        .unwrap();
    assert_eq!(archive.entries.len(), 1);
    let subtree = &archive.entries[0];
    assert_eq!(subtree.target, folder("Graphs"));
    assert_eq!(subtree.folders, vec![db::AssetPath::new("Graphs").unwrap()]);
    assert_eq!(subtree.assets.len(), 2);
    for entry in &subtree.assets {
        assert_eq!(entry.path, catalog.assets[&entry.asset].path);
        assert_eq!(
            entry.display_name,
            catalog.assets[&entry.asset].display_name
        );
    }
    reject(
        &s,
        ProjectCommand::RestoreEntries {
            targets: vec![ProjectEntryRef::Asset { id: asset }],
        },
    )
    .await;
    let undo = edit(&s, ProjectCommand::Undo).await;
    compare_sources(&s, &before).await;
    assert_eq!(s.current_catalog().unwrap().assets, catalog.assets);
    assert_eq!(
        edit(&s, ProjectCommand::Redo).await.changes,
        deleted.changes
    );
    assert_eq!(edit(&s, restore(&["Graphs"])).await.changes, undo.changes);
    compare_sources(&s, &before).await;
    assert_eq!(s.current_catalog().unwrap().assets, catalog.assets);
    assert_eq!(body(&s, asset).await, original_body);

    edit(&s, delete(&["Parent/Child"])).await;
    edit(&s, delete(&["Parent"])).await;
    assert_eq!(
        folders(&s, ProjectFoldersSource::Author)
            .await
            .deleted_subtrees,
        vec![
            tomb("Parent", &["Parent"]),
            tomb("Parent/Child", &["Parent/Child", "Parent/Child/Empty"])
        ]
    );
    reject(&s, restore(&["Parent/Child"])).await;
    reject(&s, restore(&["Parent", "Parent/Child"])).await;
    reject(&s, restore(&["Parent", "Missing"])).await;
    edit(&s, restore(&["Parent"])).await;
    edit(&s, restore(&["Parent/Child"])).await;
    edit(&s, delete(&["Other"])).await;
    create_folder(&s, None, "Other").await;
    reject(&s, restore(&["Other"])).await;
    reject(&s, delete(&["Other"])).await;
    edit(&s, relocate(&["Other"], folder("Destination"))).await;
    edit(&s, restore(&["Other"])).await;
    // Renaming an active ancestor must retain the old tombstone path identity.
    edit(&s, delete(&["Parent/Child"])).await;
    edit(&s, rename("Parent", "MovedParent")).await;
    assert_eq!(
        folders(&s, ProjectFoldersSource::Author)
            .await
            .deleted_subtrees,
        vec![tomb(
            "Parent/Child",
            &["Parent/Child", "Parent/Child/Empty"]
        )]
    );
    reject(&s, restore(&["Parent/Child"])).await;
    create_folder(&s, None, "Parent").await;
    edit(&s, restore(&["Parent/Child"])).await;
    assert_eq!(body(&s, asset).await, original_body);
}
async fn save_case() {
    for policy in [
        ProjectSessionSaveHistory::Checkpoint,
        ProjectSessionSaveHistory::Preserve,
    ] {
        let backend = Backend::new();
        let provider = backend.provider().await;
        let s = backend.create(&provider, false).await;
        create_folder(&s, None, "Parent").await;
        create_folder(&s, Some("Parent"), "Empty").await;
        save(&s, false).await;
        let original = folders(&s, ProjectFoldersSource::Published).await;
        let cid = SystemIdGenerator.generate();
        let plan = s
            .prepare_session_edit(
                cid,
                delete(&["Parent"]),
                "delete for save".into(),
                s.current_project_revision().unwrap(),
                s.edit_cursor().unwrap(),
            )
            .await
            .unwrap();
        let query = plan.result_query(1 << 20).unwrap();
        s.apply_prepared_session_edit(plan).await.unwrap();
        create_folder(&s, None, "Parent").await;
        create_folder(&s, Some("Parent"), "Empty").await;
        let author = folders(&s, ProjectFoldersSource::Author).await;
        assert_eq!(author.folders, original.folders);
        assert_ne!(author.source_token, original.source_token);
        assert!(author.author_dirty_vs_selected);
        assert_eq!(
            author.deleted_subtrees,
            vec![tomb("Parent", &["Parent", "Parent/Empty"])]
        );
        let before = s
            .query_command_result(&query, &OperationContext::default())
            .unwrap();
        let immutable = match before {
            ProjectCommandResultState::Settled {
                fact,
                details: ProjectCommandResultDetails::Available { .. },
            } => fact,
            other => panic!("original fact {other:?}"),
        };
        let retired = ProjectCommandResultState::Settled {
            fact: immutable,
            details: ProjectCommandResultDetails::Expired,
        };
        let history = s.history_state().unwrap();
        let plan = s
            .prepare_session_save_scoped_with_history(
                SystemIdGenerator.generate(),
                ProjectSessionSaveScope::Project,
                policy,
                "trash bundle save".into(),
                s.current_project_revision().unwrap(),
                s.edit_cursor().unwrap(),
            )
            .await
            .unwrap();
        let result = s.apply_prepared_session_save(plan).await.unwrap();
        assert_eq!(result.command.status, ProjectCommandStatus::Applied);
        assert_eq!(
            s.query_command_result(&query, &OperationContext::default())
                .unwrap(),
            retired
        );
        for source in [
            ProjectFoldersSource::Author,
            ProjectFoldersSource::SelectedSaved,
            ProjectFoldersSource::Published,
        ] {
            let v = folders(&s, source).await;
            assert_eq!(v.source_token, author.source_token);
            assert_eq!(v.deleted_subtrees, author.deleted_subtrees);
            assert!(!v.author_dirty_vs_selected);
        }
        if policy == ProjectSessionSaveHistory::Preserve {
            assert_eq!(s.history_state().unwrap(), history);
        } else {
            edit(&s, ProjectCommand::Undo).await;
            assert_eq!(
                folders(&s, ProjectFoldersSource::Author).await.source_token,
                author.source_token
            );
            assert_eq!(
                folders(&s, ProjectFoldersSource::SelectedSaved)
                    .await
                    .source_token,
                original.source_token
            );
            assert_eq!(
                folders(&s, ProjectFoldersSource::Published)
                    .await
                    .source_token,
                author.source_token
            );
        }
        let sources = same_folders_sources(&s).await;
        let project = s.manifest().project_id;
        let history = s.history_state().unwrap();
        let cursor = s.edit_cursor().unwrap();
        s.flush_session_recovery().await.unwrap();
        drop(s);
        drop(provider);
        let provider = backend.provider().await;
        let s = provider
            .open_project(backend.locator(project), ProjectAccessMode::Writable)
            .await
            .unwrap();
        compare_sources(&s, &sources).await;
        assert_eq!(s.history_state().unwrap(), history);
        assert_eq!(s.edit_cursor().unwrap(), cursor);
        assert_eq!(
            s.query_command_result(&query, &OperationContext::default())
                .unwrap(),
            retired
        );
        reject(&s, restore(&["Parent"])).await;
    }
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn public_folder_trash_lifecycle_diff_history_cold() {
    pollster::block_on(lifecycle_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn public_folder_trash_lifecycle_diff_history_cold() {
    lifecycle_case().await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn public_folder_trash_atomic_conflicts_and_original_paths() {
    pollster::block_on(conflicts_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn public_folder_trash_atomic_conflicts_and_original_paths() {
    conflicts_case().await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn public_folder_trash_same_active_dirty_save_selection_cold() {
    pollster::block_on(save_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn public_folder_trash_same_active_dirty_save_selection_cold() {
    save_case().await;
}
