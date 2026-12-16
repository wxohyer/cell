//! R4B public Provider folders contract; same cases on NativeFs and real browser IDB.
#![cfg(feature = "memory-first-authoring")]
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_storage::OperationContext;
use std::sync::Arc;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
const PROFILE: &str = "qa.r4b2.folder.moves.pair.v1";

struct Backend {
    #[cfg(not(target_arch = "wasm32"))]
    directory: std::path::PathBuf,
}
impl Backend {
    fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let id: ProjectCommandId = SystemIdGenerator.generate();
            let directory = std::path::Path::new("/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r4-normal-project/p3-r4b2-empty-folder-moves/tests").join(id.to_string());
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
async fn moves_case() {
    let backend = Backend::new();
    let provider = backend.provider().await;
    let s = backend.create(&provider, false).await;
    let initial = folders(&s, ProjectFoldersSource::Author).await.folders;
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
    let revision = s.current_project_revision().unwrap();
    let cancelled = s
        .prepare_session_edit(
            SystemIdGenerator.generate(),
            rename("Parent", "Renamed"),
            "cancel rename".into(),
            revision,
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
            rename("Parent", "Renamed"),
            "subtree rename".into(),
            revision,
            cursor,
        )
        .await
        .unwrap();
    let query = plan.result_query(1 << 20).unwrap();
    let renamed = s.apply_prepared_session_edit(plan).await.unwrap();
    assert_eq!(renamed.command_id, cid);
    assert_eq!(renamed.to.seq, cursor.seq + 1);
    assert_eq!(
        renamed.changes,
        vec![ProjectChange::EntryRenamed {
            target: folder("Parent"),
            before: "Parent".into(),
            after: "Renamed".into()
        }]
    );
    assert_paths(
        &s,
        &initial,
        &[
            "Renamed",
            "Renamed/Child",
            "Renamed/Child/Empty",
            "Destination",
        ],
    )
    .await;
    let root = ProjectEntryRef::Project {
        id: s.manifest().project_id,
    };
    let moved = edit(&s, relocate(&["Renamed"], folder("Destination"))).await;
    assert_eq!(
        moved.changes,
        vec![ProjectChange::EntryMoved {
            target: folder("Renamed"),
            before_parent: Some(root.clone()),
            after_parent: Some(folder("Destination"))
        }]
    );
    assert_paths(
        &s,
        &initial,
        &[
            "Destination/Renamed",
            "Destination/Renamed/Child",
            "Destination/Renamed/Child/Empty",
            "Destination",
        ],
    )
    .await;
    let undo = edit(&s, ProjectCommand::Undo).await;
    assert_eq!(
        undo.changes,
        vec![ProjectChange::EntryMoved {
            target: folder("Destination/Renamed"),
            before_parent: Some(folder("Destination")),
            after_parent: Some(root)
        }]
    );
    edit(&s, ProjectCommand::Redo).await;
    let fact = s
        .query_command_result(&query, &OperationContext::default())
        .unwrap();
    // Capture the original immutable fact before Save retires detailed delivery.
    let original_fact = match &fact {
        ProjectCommandResultState::Settled {
            fact,
            details: ProjectCommandResultDetails::Available { .. },
        } => fact.clone(),
        other => panic!("expected original available result before Save: {other:?}"),
    };
    let retired = ProjectCommandResultState::Settled {
        fact: original_fact,
        details: ProjectCommandResultDetails::Expired,
    };
    save(&s, false).await;
    assert_eq!(
        s.query_command_result(&query, &OperationContext::default())
            .unwrap(),
        retired,
        "Save retires details while preserving the original complete fact",
    );
    let expected = same_folders_sources(&s).await;
    assert!(
        expected
            .iter()
            .all(|v| v.source_token == expected[0].source_token)
    );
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
    compare_sources(&s, &expected).await;
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    assert_eq!(s.history_state().unwrap(), history);
    assert_eq!(
        s.query_command_result(&query, &OperationContext::default())
            .unwrap(),
        retired
    );
    edit(&s, ProjectCommand::Undo).await; // UndoSave changes selection only.
    assert_paths(
        &s,
        &initial,
        &[
            "Destination/Renamed",
            "Destination/Renamed/Child",
            "Destination/Renamed/Child/Empty",
            "Destination",
        ],
    )
    .await;
    edit(&s, ProjectCommand::Undo).await;
    edit(&s, rename("Renamed", "Branch")).await;
    assert_eq!(s.history_state().unwrap().redo_len, 0);
    assert_paths(
        &s,
        &initial,
        &[
            "Branch",
            "Branch/Child",
            "Branch/Child/Empty",
            "Destination",
        ],
    )
    .await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn public_folder_subtree_moves_original_diff_history_save_cold() {
    pollster::block_on(moves_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn public_folder_subtree_moves_original_diff_history_save_cold() {
    moves_case().await;
}
async fn rejects_case() {
    let backend = Backend::new();
    let provider = backend.provider().await;
    let s = backend.create(&provider, true).await;
    for (parent, name) in [
        (None, "Parent"),
        (Some("Parent"), "Child"),
        (Some("Parent/Child"), "Empty"),
        (None, "Destination"),
        (Some("Destination"), "Parent"),
        (None, "Other"),
    ] {
        create_folder(&s, parent, name).await;
    }
    // Legal source/destination roots whose moved empty descendant exceeds 1024 bytes.
    let source_a = "S".repeat(255);
    let source_b = "m".repeat(10);
    let source_leaf = "X".repeat(255);
    create_folder(&s, None, &source_a).await;
    create_folder(&s, Some(&source_a), &source_b).await;
    let source_parent = format!("{source_a}/{source_b}");
    create_folder(&s, Some(&source_parent), &source_leaf).await;
    let deep_source = format!("{source_parent}/{source_leaf}");
    assert_eq!(deep_source.len(), 522);
    let child = "C".repeat(255);
    create_folder(&s, Some(&deep_source), &child).await;
    let child_path = format!("{deep_source}/{child}");
    create_folder(&s, Some(&child_path), "Empty").await;
    let destination_a = "D".repeat(255);
    let destination_b = "E".repeat(255);
    create_folder(&s, None, &destination_a).await;
    create_folder(&s, Some(&destination_a), &destination_b).await;
    let deep_destination = format!("{destination_a}/{destination_b}");
    assert_eq!(deep_destination.len(), 511);
    assert!(format!("{deep_destination}/{source_leaf}/{child}/Empty").len() > 1024);
    let asset = *s.current_catalog().unwrap().assets.keys().next().unwrap();
    let before_body = body(&s, asset).await;
    let root = ProjectEntryRef::Project {
        id: s.manifest().project_id,
    };
    let rejects = vec![
        relocate(&[&deep_source], folder(&deep_destination)),
        rename("Missing", "No"),
        rename("Graphs", "Other"),
        relocate(&[], folder("Destination")),
        ProjectCommand::MoveEntries {
            targets: vec![folder("Other")],
            destination: ProjectEntryRef::Project {
                id: SystemIdGenerator.generate(),
            },
        },
        rename("Parent", "../escape"),
        rename("Parent", "Other"),
        relocate(&["Parent"], folder("Parent/Child/Empty")),
        relocate(&["Parent"], folder("Parent")),
        relocate(&["Parent", "Parent/Child"], root.clone()),
        relocate(&["Parent", "Parent"], root.clone()),
        relocate(&["Parent"], folder("Destination")),
        relocate(&["Other"], folder("Missing")),
        relocate(&["Other", "Missing"], folder("Destination")),
        ProjectCommand::RestoreEntries {
            targets: vec![folder("Other")],
        },
        ProjectCommand::RenameEntry {
            target: ProjectEntryRef::Asset { id: asset },
            name: "../Changed.bp".into(),
        },
        ProjectCommand::MoveEntries {
            targets: vec![folder("Other"), ProjectEntryRef::Asset { id: asset }],
            destination: folder("Destination"),
        },
        relocate(&["Graphs", "Parent"], folder("Destination")),
    ];
    for command in rejects {
        let sources = same_folders_sources(&s).await;
        let catalog = s.current_catalog().unwrap();
        let cursor = s.edit_cursor().unwrap();
        let history = s.history_state().unwrap();
        assert!(
            s.prepare_session_edit(
                SystemIdGenerator.generate(),
                command.clone(),
                "atomic rejection".into(),
                s.current_project_revision().unwrap(),
                cursor
            )
            .await
            .is_err(),
            "{command:?}"
        );
        compare_sources(&s, &sources).await;
        assert_eq!(s.current_catalog().unwrap(), catalog);
        assert_eq!(s.edit_cursor().unwrap(), cursor);
        assert_eq!(s.history_state().unwrap(), history);
        assert_eq!(body(&s, asset).await, before_body);
    }
    let original = s.current_catalog().unwrap();
    let original_folders = same_folders_sources(&s).await;
    let renamed = edit(
        &s,
        ProjectCommand::RenameEntry {
            target: ProjectEntryRef::Asset { id: asset },
            name: "Changed.bp".into(),
        },
    )
    .await;
    assert_eq!(
        renamed.changes,
        vec![ProjectChange::EntryRenamed {
            target: ProjectEntryRef::Asset { id: asset },
            before: original.assets[&asset].display_name.clone(),
            after: "Changed.bp".into(),
        }]
    );
    assert_eq!(
        s.current_catalog().unwrap().assets[&asset].path.as_str(),
        "Graphs/Changed.bp"
    );
    compare_sources(&s, &original_folders).await;
    edit(&s, ProjectCommand::Undo).await;
    assert_eq!(s.current_catalog().unwrap().assets, original.assets);

    // The two assets follow the renamed root in the same transaction as an empty sibling.
    let renamed = edit(&s, rename("Graphs", "RenamedGraphs")).await;
    assert_eq!(
        renamed.changes,
        vec![ProjectChange::EntryRenamed {
            target: folder("Graphs"),
            before: "Graphs".into(),
            after: "RenamedGraphs".into(),
        }]
    );
    let moved = edit(
        &s,
        relocate(&["RenamedGraphs", "Other"], folder("Destination")),
    )
    .await;
    assert_eq!(moved.history.undo_len, renamed.history.undo_len + 1);
    assert_eq!(
        moved.changes,
        ["RenamedGraphs", "Other"].map(|name| ProjectChange::EntryMoved {
            target: folder(name),
            before_parent: Some(root.clone()),
            after_parent: Some(folder("Destination")),
        })
    );
    let moved_catalog = s.current_catalog().unwrap();
    for (id, record) in &original.assets {
        let leaf = record.path.as_str().strip_prefix("Graphs/").unwrap();
        assert_eq!(
            moved_catalog.assets[id].path.as_str(),
            format!("Destination/RenamedGraphs/{leaf}")
        );
    }
    assert_eq!(moved_catalog.revisions, original.revisions);
    let undo = edit(&s, ProjectCommand::Undo).await;
    assert_eq!(
        undo.changes,
        ["RenamedGraphs", "Other"].map(|name| ProjectChange::EntryMoved {
            target: folder(&format!("Destination/{name}")),
            before_parent: Some(folder("Destination")),
            after_parent: Some(root.clone()),
        })
    );
    edit(&s, ProjectCommand::Undo).await;
    compare_sources(&s, &original_folders).await;
    assert_eq!(s.current_catalog().unwrap().assets, original.assets);
    assert_eq!(body(&s, asset).await, before_body);
    // MoveEntries is the existing atomic batch; each subtree retains its full suffix.
    let result = edit(
        &s,
        relocate(&["Other", "Parent/Child"], folder("Destination")),
    )
    .await;
    assert_eq!(
        result.changes,
        vec![
            ProjectChange::EntryMoved {
                target: folder("Other"),
                before_parent: Some(root),
                after_parent: Some(folder("Destination"))
            },
            ProjectChange::EntryMoved {
                target: folder("Parent/Child"),
                before_parent: Some(folder("Parent")),
                after_parent: Some(folder("Destination"))
            },
        ]
    );
    let paths = folders(&s, ProjectFoldersSource::Author).await.folders;
    for path in [
        "Destination/Other",
        "Destination/Child",
        "Destination/Child/Empty",
    ] {
        assert!(paths.contains(&db::AssetPath::new(path).unwrap()));
    }
    for path in ["Other", "Parent/Child", "Parent/Child/Empty"] {
        assert!(!paths.contains(&db::AssetPath::new(path).unwrap()));
    }
    edit(&s, ProjectCommand::Undo).await;
    assert_eq!(body(&s, asset).await, before_body);
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn public_folder_batch_and_atomic_invalid_mixed_asset_rejections() {
    pollster::block_on(rejects_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn public_folder_batch_and_atomic_invalid_mixed_asset_rejections() {
    rejects_case().await;
}
async fn defaults_noops_case() {
    let backend = Backend::new();
    let provider = backend.provider().await;
    let s = backend.create(&provider, false).await;
    let defaults = folders(&s, ProjectFoldersSource::Author).await.folders;
    assert_eq!(defaults.len(), 13);
    create_folder(&s, None, "Destination").await;
    let original = folders(&s, ProjectFoldersSource::Author).await.folders;
    // Mixed batches omit an unchanged root event while validating all targets.
    create_folder(&s, Some("Destination"), "AlreadyThere").await;
    create_folder(&s, None, "Moving").await;
    let mixed = edit(
        &s,
        relocate(
            &["Destination/AlreadyThere", "Moving"],
            folder("Destination"),
        ),
    )
    .await;
    assert_eq!(
        mixed.changes,
        vec![ProjectChange::EntryMoved {
            target: folder("Moving"),
            before_parent: Some(ProjectEntryRef::Project {
                id: s.manifest().project_id
            }),
            after_parent: Some(folder("Destination")),
        }]
    );
    edit(&s, ProjectCommand::Undo).await;
    edit(&s, ProjectCommand::Undo).await;
    edit(&s, ProjectCommand::Undo).await;
    assert_eq!(
        folders(&s, ProjectFoldersSource::Author).await.folders,
        original
    );
    for path in &defaults {
        let path = path.as_str();
        let before = same_folders_sources(&s).await;
        let cursor = s.edit_cursor().unwrap();
        let history = s.history_state().unwrap();
        let leaf = path.rsplit('/').next().unwrap();
        let parent =
            path.rsplit_once('/')
                .map(|(p, _)| folder(p))
                .unwrap_or(ProjectEntryRef::Project {
                    id: s.manifest().project_id,
                });
        for command in [rename(path, leaf), relocate(&[path], parent)] {
            let cid = SystemIdGenerator.generate();
            let plan = s
                .prepare_session_edit(
                    cid,
                    command,
                    "verified no-op".into(),
                    s.current_project_revision().unwrap(),
                    cursor,
                )
                .await
                .unwrap();
            let query = plan.result_query(1 << 20).unwrap();
            let result = s.apply_prepared_session_edit(plan).await.unwrap();
            assert_eq!(result.command_id, cid);
            assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
            assert!(result.changes.is_empty());
            assert_eq!(result.from, cursor);
            assert_eq!(result.to, cursor);
            compare_sources(&s, &before).await;
            assert_eq!(s.history_state().unwrap(), history);
            assert!(matches!(
                s.query_command_result(&query, &OperationContext::default())
                    .unwrap(),
                ProjectCommandResultState::Settled { .. }
            ));
        }
        edit(&s, rename(path, "RenamedDefault")).await;
        let renamed = path
            .rsplit_once('/')
            .map(|(p, _)| format!("{p}/RenamedDefault"))
            .unwrap_or("RenamedDefault".into());
        let mut expected: Vec<_> = original
            .iter()
            .map(|p| {
                let p = p.as_str();
                db::AssetPath::new(if p == path {
                    renamed.clone()
                } else if let Some(suffix) = p.strip_prefix(&format!("{path}/")) {
                    format!("{renamed}/{suffix}")
                } else {
                    p.into()
                })
                .unwrap()
            })
            .collect();
        expected.sort();
        assert_eq!(
            folders(&s, ProjectFoldersSource::Author).await.folders,
            expected
        );
        assert_projection(&s, &expected, path);
        edit(&s, ProjectCommand::Undo).await;
        assert_eq!(
            folders(&s, ProjectFoldersSource::Author).await.folders,
            original
        );
        edit(&s, relocate(&[path], folder("Destination"))).await;
        let moved = format!("Destination/{leaf}");
        let mut expected: Vec<_> = original
            .iter()
            .map(|p| {
                let p = p.as_str();
                db::AssetPath::new(if p == path {
                    moved.clone()
                } else if let Some(suffix) = p.strip_prefix(&format!("{path}/")) {
                    format!("{moved}/{suffix}")
                } else {
                    p.into()
                })
                .unwrap()
            })
            .collect();
        expected.sort();
        assert_eq!(
            folders(&s, ProjectFoldersSource::Author).await.folders,
            expected
        );
        assert_projection(&s, &expected, path);
        save(&s, false).await;
        // Verify projection after Save does not resurrect old standard paths.
        for source in [
            ProjectFoldersSource::Author,
            ProjectFoldersSource::SelectedSaved,
            ProjectFoldersSource::Published,
        ] {
            assert_eq!(folders(&s, source).await.folders, expected);
        }
        edit(&s, ProjectCommand::Undo).await; // checkpoint
        edit(&s, ProjectCommand::Undo).await; // move
        assert_eq!(
            folders(&s, ProjectFoldersSource::Author).await.folders,
            original
        );
    }
    let expected = same_folders_sources(&s).await;
    let project = s.manifest().project_id;
    s.flush_session_recovery().await.unwrap();
    drop(s);
    drop(provider);
    let provider = backend.provider().await;
    let s = provider
        .open_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    compare_sources(&s, &expected).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn public_seed_only_defaults_all_paths_and_verified_noops() {
    pollster::block_on(defaults_noops_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn public_seed_only_defaults_all_paths_and_verified_noops() {
    defaults_noops_case().await;
}

fn assert_projection(s: &ProjectSessionHandle, expected: &[db::AssetPath], old: &str) {
    let snapshot = s.current_explorer_snapshot().unwrap();
    let mut actual: Vec<_> = snapshot
        .entries
        .iter()
        .filter(|e| e.kind == ProjectEntryKind::Folder)
        .map(|e| e.relative_path.clone().unwrap())
        .collect();
    actual.sort();
    assert_eq!(actual, expected);
    assert!(s.current_browser_snapshot(Some(&folder(old))).is_err());
    let root = s.current_browser_snapshot(None).unwrap();
    assert!(!root.entries.iter().any(|e| e.key == folder(old)));
}
