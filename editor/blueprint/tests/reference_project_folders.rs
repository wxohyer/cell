//! R4B public Provider folders contract; same cases on NativeFs and real browser IDB.
#![cfg(feature = "memory-first-authoring")]
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use std::{collections::BTreeMap, sync::Arc};
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
const PROFILE: &str = "qa.r4b.folders.pair.v1";

struct Backend {
    #[cfg(not(target_arch = "wasm32"))]
    directory: std::path::PathBuf,
}
impl Backend {
    fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let id: ProjectCommandId = SystemIdGenerator.generate();
            let directory = std::path::Path::new("/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r4-normal-project/p3-r4b-folders/tests").join(id.to_string());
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
async fn move_bp(s: &ProjectSessionHandle, a: db::AssetId) {
    let before = body(s, a).await;
    let doc = decode_program(
        before
            .document
            .bytes
            .materialize(32 << 20)
            .unwrap()
            .as_ref(),
    )
    .unwrap();
    let graph = GraphTarget::Definition {
        definition: doc.attachment.inline_definition().unwrap().id,
        graph: doc.main_graph,
    };
    let node = doc
        .attachment
        .inline_definition()
        .unwrap()
        .graph(doc.main_graph)
        .unwrap()
        .nodes[0]
        .id;
    let query = s.query_domain(ProjectDomainQuery::new(a)).await.unwrap();
    edit(
        s,
        ProjectCommand::ApplySemanticAction {
            asset: a,
            request: SemanticActionRequest {
                request_id: SystemIdGenerator.generate(),
                target: graph_semantic_ref(a.into_raw(), graph),
                operation: "blueprint.nodes_move".parse().unwrap(),
                arguments: BTreeMap::from([
                    (
                        "blueprint.nodes".parse().unwrap(),
                        SemanticValue::List(vec![SemanticValue::Reference(Box::new(
                            node_semantic_ref(a.into_raw(), graph, node),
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
                expected_revision: Some(query.document_revision),
                dry_run: false,
            },
        },
    )
    .await;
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
    assert!(after.explicit_root);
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
        assert_eq!(a.source_token, e.source_token);
        assert_eq!(a.explicit_root, e.explicit_root);
        assert_eq!(a.seed_catalog_token, e.seed_catalog_token);
        assert_eq!(a.author_dirty_vs_selected, e.author_dirty_vs_selected);
    }
}
async fn empty_case() {
    let backend = Backend::new();
    let provider = backend.provider().await;
    let s = backend.create(&provider, false).await;
    let initial = same_folders_sources(&s).await;
    assert_eq!(initial[0].folders.len(), 13);
    assert!(initial.iter().all(|v| v.explicit_root));
    let caps = s
        .query_effective_capabilities(ProjectEffectiveCapabilitiesQuery {
            project: s.manifest().project_id,
            expected_revision: s.current_project_revision().unwrap(),
            expected_cursor: s.edit_cursor().unwrap(),
            asset: None,
            create_kinds: Vec::new(),
        })
        .await
        .unwrap();
    assert!(!caps.normal_project_ready);
    let create = caps
        .commands
        .iter()
        .find(|c| c.tag == "create_folder")
        .unwrap();
    assert!(create.implemented && create.authorized && create.supported);
    // R4B2 extends these producers to pure folder subtrees only.
    for tag in ["rename_entry", "move_entries"] {
        assert!(
            caps.commands
                .iter()
                .find(|c| c.tag == tag)
                .unwrap()
                .implemented
        );
    }
    // R4B3 enables delete/restore for the same asset-free folder profile.
    for tag in ["delete_entries", "restore_entries"] {
        assert!(
            caps.commands
                .iter()
                .find(|c| c.tag == tag)
                .unwrap()
                .implemented
        );
    }
    let revision = s.current_project_revision().unwrap();
    let cursor = s.edit_cursor().unwrap();
    let history = s.history_state().unwrap();
    let plan = s
        .prepare_session_edit(
            SystemIdGenerator.generate(),
            create_command(&s, None, "Cancelled"),
            "cancel".into(),
            revision,
            cursor,
        )
        .await
        .unwrap();
    drop(plan);
    compare_sources(&s, &initial).await;
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    assert_eq!(s.history_state().unwrap(), history);
    let (_, original_query) = create_folder(&s, None, "Notes").await;
    create_folder(&s, Some("Notes"), "Empty").await;
    for (parent, name) in [
        (None, "Notes"),
        (Some("Missing"), "Leaf"),
        (None, "../escape"),
    ] {
        let before = same_folders_sources(&s).await;
        let cursor = s.edit_cursor().unwrap();
        let history = s.history_state().unwrap();
        assert!(
            s.prepare_session_edit(
                SystemIdGenerator.generate(),
                create_command(&s, parent, name),
                "reject".into(),
                s.current_project_revision().unwrap(),
                cursor
            )
            .await
            .is_err()
        );
        compare_sources(&s, &before).await;
        assert_eq!(s.edit_cursor().unwrap(), cursor);
        assert_eq!(s.history_state().unwrap(), history);
    }
    assert!(
        s.prepare_session_edit(
            SystemIdGenerator.generate(),
            create_command(&s, None, "Stale"),
            "stale".into(),
            revision,
            cursor
        )
        .await
        .is_err()
    );
    let undone = edit(&s, ProjectCommand::Undo).await;
    assert_eq!(
        undone.changes,
        vec![ProjectChange::EntryRemoved {
            target: ProjectEntryRef::Folder {
                path: db::AssetPath::new("Notes/Empty").unwrap()
            }
        }]
    );
    edit(&s, ProjectCommand::Redo).await;
    edit(&s, ProjectCommand::Undo).await;
    create_folder(&s, Some("Notes"), "Branch").await;
    assert_eq!(s.history_state().unwrap().redo_len, 0);
    let expected = same_folders_sources(&s).await;
    assert_eq!(expected[1].folders, initial[1].folders);
    assert_eq!(expected[2].folders, initial[2].folders);
    let fact = s
        .query_command_result(&original_query, &OperationContext::default())
        .unwrap();
    assert!(matches!(fact, ProjectCommandResultState::Settled { .. }));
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
        s.query_command_result(&original_query, &OperationContext::default())
            .unwrap(),
        fact
    );
}
async fn save_case() {
    let backend = Backend::new();
    let provider = backend.provider().await;
    let s = backend.create(&provider, false).await;
    let initial = folders(&s, ProjectFoldersSource::SelectedSaved).await;
    create_folder(&s, None, "SavedNotes").await;
    let author = folders(&s, ProjectFoldersSource::Author).await;
    let saved = save(&s, false).await;
    assert_eq!(
        s.current_project_revision().unwrap(),
        saved.command.revision
    );
    assert_ne!(saved.command.revision, author.revision);
    for which in [
        ProjectFoldersSource::Author,
        ProjectFoldersSource::SelectedSaved,
        ProjectFoldersSource::Published,
    ] {
        let v = folders(&s, which).await;
        assert_eq!(v.source_token, author.source_token);
        assert!(!v.author_dirty_vs_selected);
    }
    edit(&s, ProjectCommand::Undo).await;
    assert_eq!(
        folders(&s, ProjectFoldersSource::Author).await.source_token,
        author.source_token
    );
    assert_eq!(
        folders(&s, ProjectFoldersSource::SelectedSaved)
            .await
            .source_token,
        initial.source_token
    );
    assert_eq!(
        folders(&s, ProjectFoldersSource::Published)
            .await
            .source_token,
        author.source_token
    );
    edit(&s, ProjectCommand::Redo).await;
    create_folder(&s, Some("SavedNotes"), "Preserved").await;
    let history = s.history_state().unwrap();
    let plan = s
        .prepare_session_save_scoped_with_history(
            SystemIdGenerator.generate(),
            ProjectSessionSaveScope::Project,
            ProjectSessionSaveHistory::Preserve,
            "preserve".into(),
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    let preserved = s.apply_prepared_session_save(plan).await.unwrap();
    assert_eq!(preserved.command.status, ProjectCommandStatus::Applied);
    assert_eq!(s.history_state().unwrap(), history);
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
async fn partial_case() {
    let backend = Backend::new();
    let provider = backend.provider().await;
    let s = backend.create(&provider, true).await;
    let assets: Vec<_> = s
        .current_catalog()
        .unwrap()
        .assets
        .keys()
        .copied()
        .collect();
    let (a, b) = (assets[0], assets[1]);
    let original = same_folders_sources(&s).await;
    let clash = s
        .prepare_session_edit(
            SystemIdGenerator.generate(),
            create_command(&s, Some("Graphs"), "A.bp"),
            "asset path conflict".into(),
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .await;
    assert!(clash.is_err());
    compare_sources(&s, &original).await;
    let b_before = body(&s, b).await;
    create_folder(&s, None, "UnsavedFolder").await;
    move_bp(&s, a).await;
    let settings = s
        .query_project_settings(ProjectSettingsQuery {
            project: s.manifest().project_id,
            expected_revision: s.current_project_revision().unwrap(),
        })
        .await
        .unwrap();
    let mut candidate = settings.settings;
    candidate.description = "R4B isolated settings".into();
    edit(
        &s,
        ProjectCommand::UpdateProjectSettings {
            settings: candidate,
            expected_manifest: settings.manifest_hash,
        },
    )
    .await;
    let settings_saved = save(&s, true).await;
    assert!(settings_saved.saved_through.seq < s.edit_cursor().unwrap().seq);
    let folder_author = folders(&s, ProjectFoldersSource::Author).await;
    assert!(folder_author.author_dirty_vs_selected);
    for which in [
        ProjectFoldersSource::SelectedSaved,
        ProjectFoldersSource::Published,
    ] {
        assert_eq!(
            folders(&s, which).await.source_token,
            original[1].source_token
        );
    }
    let saved = s
        .save_document_session_edits(
            SystemIdGenerator.generate(),
            a,
            "BP only".into(),
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
    assert!(
        folders(&s, ProjectFoldersSource::Author)
            .await
            .author_dirty_vs_selected
    );
    for which in [
        ProjectFoldersSource::SelectedSaved,
        ProjectFoldersSource::Published,
    ] {
        assert_eq!(
            folders(&s, which).await.source_token,
            original[1].source_token
        );
    }
    let mut expected_b = b_before;
    expected_b.project_revision = saved.command.revision;
    assert_eq!(
        s.current_project_revision().unwrap(),
        saved.command.revision
    );
    assert_eq!(body(&s, b).await, expected_b);
    let all = save(&s, false).await;
    assert_eq!(all.command.status, ProjectCommandStatus::Applied);
    let expected = same_folders_sources(&s).await;
    let project = s.manifest().project_id;
    let a_saved = body(&s, a).await;
    assert!(!a_saved.document.dirty);
    assert!(!expected[0].author_dirty_vs_selected);
    s.flush_session_recovery().await.unwrap();
    drop(s);
    drop(provider);
    let provider = backend.provider().await;
    let s = provider
        .open_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    compare_sources(&s, &expected).await;
    assert_eq!(body(&s, a).await, a_saved);
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn public_empty_nested_create_cancel_reject_history_cold() {
    pollster::block_on(empty_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn public_empty_nested_create_cancel_reject_history_cold() {
    empty_case().await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn public_folders_metadata_save_checkpoint_preserve_sources() {
    pollster::block_on(save_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn public_folders_metadata_save_checkpoint_preserve_sources() {
    save_case().await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn public_partial_saves_keep_folder_dirty() {
    pollster::block_on(partial_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn public_partial_saves_keep_folder_dirty() {
    partial_case().await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn legacy_none_cli_project_first_create_materializes_exact_seed_and_cold() {
    fn copy_tree(source: &std::path::Path, target: &std::path::Path) {
        std::fs::create_dir_all(target).unwrap();
        for entry in std::fs::read_dir(source).unwrap() {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            assert!(
                !kind.is_symlink(),
                "legacy producer fixture must be closed and self-contained"
            );
            let destination = target.join(entry.file_name());
            if kind.is_dir() {
                copy_tree(&entry.path(), &destination);
            } else {
                let bytes = std::fs::read(entry.path()).unwrap();
                std::fs::write(&destination, &bytes).unwrap();
                assert_eq!(std::fs::read(destination).unwrap(), bytes);
            }
        }
    }
    fn authority_files(root: &std::path::Path) -> BTreeMap<String, Vec<u8>> {
        fn objects(
            root: &std::path::Path,
            dir: &std::path::Path,
            out: &mut BTreeMap<String, Vec<u8>>,
        ) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                if entry.file_type().unwrap().is_dir() {
                    objects(root, &entry.path(), out);
                } else {
                    out.insert(
                        entry
                            .path()
                            .strip_prefix(root)
                            .unwrap()
                            .to_string_lossy()
                            .into_owned(),
                        std::fs::read(entry.path()).unwrap(),
                    );
                }
            }
        }
        let mut files = BTreeMap::new();
        files.insert(
            ".cell/HEAD.json".into(),
            std::fs::read(root.join(".cell/HEAD.json")).unwrap(),
        );
        objects(root, &root.join(".cell/objects"), &mut files);
        files
    }
    pollster::block_on(async {
        let original=std::path::PathBuf::from(std::env::var_os("CELL_R4B_LEGACY_PROJECT_PATH").expect("QA must supply an untouched R4A final CLI-produced closed legacy None project; no skip or new-Some downgrade"));
        let producer_before = authority_files(&original);
        let backend = Backend::new();
        let target = backend.directory.join("created.cell");
        copy_tree(&original, &target);
        assert_eq!(authority_files(&target), producer_before);
        let provider = backend.provider().await;
        let s = provider
            .open_project(
                ProjectLocator::DesktopPath(target.clone()),
                ProjectAccessMode::Writable,
            )
            .await
            .unwrap();
        let before_queries = authority_files(&target);
        let seed = same_folders_sources(&s).await;
        assert!(
            seed.iter()
                .all(|v| !v.explicit_root && v.seed_catalog_token.is_some())
        );
        assert_eq!(seed[0].folders.len(), 13);
        assert_eq!(
            authority_files(&target),
            before_queries,
            "legacy seed query must not materialize objects or publish"
        );
        create_folder(&s, None, "FirstExplicit").await;
        let expected = same_folders_sources(&s).await;
        assert!(expected[0].explicit_root && expected[1].explicit_root);
        assert!(!expected[2].explicit_root);
        assert_eq!(expected[1].folders, seed[1].folders);
        assert_eq!(expected[1].source_token, seed[1].source_token);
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
        assert_eq!(
            authority_files(&original),
            producer_before,
            "original CLI evidence must remain untouched"
        );
    });
}
