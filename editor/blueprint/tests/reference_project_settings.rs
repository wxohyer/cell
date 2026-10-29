//! R4A public Provider settings contract; same cases on NativeFs and real browser IDB.
#![cfg(feature = "memory-first-authoring")]
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use std::{collections::BTreeMap, sync::Arc};
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
const PROFILE: &str = "qa.r4a.settings.pair.v1";

struct Backend {
    #[cfg(not(target_arch = "wasm32"))]
    directory: std::path::PathBuf,
}
impl Backend {
    fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let id: ProjectCommandId = SystemIdGenerator.generate();
            let directory = std::path::Path::new("/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r4-normal-project/p3-r4a-settings/tests").join(id.to_string());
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
            name: "R4A settings".into(),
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
async fn source(
    s: &ProjectSessionHandle,
    which: ProjectSettingsSource,
) -> ProjectSettingsSourceView {
    s.query_project_settings_source(ProjectSettingsSourceQuery {
        project: s.manifest().project_id,
        expected_revision: s.current_project_revision().unwrap(),
        expected_cursor: s.edit_cursor().unwrap(),
        source: which,
    })
    .await
    .unwrap()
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
async fn set(
    s: &ProjectSessionHandle,
    label: &str,
) -> (ProjectSessionEditResult, ProjectCommandResultQuery) {
    let before = source(s, ProjectSettingsSource::Author).await;
    let mut after = before.settings.clone();
    after.name = format!("R4A {label}");
    after.author = format!("Author {label}");
    after.description = format!("Description {label}");
    after.version = label.into();
    after.raytracing_enabled = !after.raytracing_enabled;
    let cid = SystemIdGenerator.generate();
    let from = s.edit_cursor().unwrap();
    let plan = s
        .prepare_session_edit(
            cid,
            ProjectCommand::UpdateProjectSettings {
                settings: after.clone(),
                expected_manifest: before.source_token,
            },
            "reviewed settings".into(),
            s.current_project_revision().unwrap(),
            from,
        )
        .await
        .unwrap();
    let query = plan.result_query(1 << 20).unwrap();
    let result = s.apply_prepared_session_edit(plan).await.unwrap();
    assert_eq!(result.command_id, cid);
    assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(result.to.seq, from.seq + 1);
    assert_eq!(
        result.changes,
        vec![ProjectChange::ProjectSettingsChanged {
            before: Box::new(before.settings),
            after: Box::new(after.clone())
        }]
    );
    assert_eq!(
        source(s, ProjectSettingsSource::Author).await.settings,
        after
    );
    (result, query)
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
async fn rejected(s: &ProjectSessionHandle, settings: db::ProjectSettings, token: db::BlobId) {
    let before = source(s, ProjectSettingsSource::Author).await;
    let history = s.history_state().unwrap();
    let catalog = s.current_catalog().unwrap();
    let result = s
        .prepare_session_edit(
            SystemIdGenerator.generate(),
            ProjectCommand::UpdateProjectSettings {
                settings,
                expected_manifest: token,
            },
            "invalid settings".into(),
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .await;
    assert!(result.is_err(), "invalid candidate unexpectedly prepared");
    assert_eq!(source(s, ProjectSettingsSource::Author).await, before);
    assert_eq!(s.history_state().unwrap(), history);
    assert_eq!(s.current_catalog().unwrap(), catalog);
}
async fn empty_case() {
    let backend = Backend::new();
    let provider = backend.provider().await;
    let session = backend.create(&provider, false).await;
    let initial = source(&session, ProjectSettingsSource::Author).await;
    let cap = session
        .query_effective_capabilities(ProjectEffectiveCapabilitiesQuery {
            project: initial.project,
            expected_revision: initial.revision,
            expected_cursor: initial.cursor,
            asset: None,
            create_kinds: Vec::new(),
        })
        .await
        .unwrap();
    assert!(!cap.normal_project_ready);
    for tag in ["update_project_settings", "save_settings"] {
        let c = cap.commands.iter().find(|c| c.tag == tag).unwrap();
        assert!(c.implemented && c.authorized && c.supported);
    }
    assert_eq!(cap.settings_fields.len(), 5);
    let mut candidate = initial.settings.clone();
    candidate.name = "Cancelled".into();
    let plan = session
        .prepare_session_edit(
            SystemIdGenerator.generate(),
            ProjectCommand::UpdateProjectSettings {
                settings: candidate,
                expected_manifest: initial.source_token,
            },
            "drop review".into(),
            initial.revision,
            initial.cursor,
        )
        .await
        .unwrap();
    drop(plan);
    assert_eq!(
        source(&session, ProjectSettingsSource::Author).await,
        initial
    );
    let (accepted, original_query) = set(&session, "one").await;
    let original_fact = session
        .query_command_result(&original_query, &OperationContext::default())
        .unwrap();
    assert!(
        matches!(&original_fact, ProjectCommandResultState::Settled { fact, .. } if fact.command_id == accepted.command_id)
    );
    let changed = source(&session, ProjectSettingsSource::Author).await;
    assert!(changed.author_dirty_vs_selected);
    assert_eq!(
        source(&session, ProjectSettingsSource::SelectedSaved)
            .await
            .settings,
        initial.settings
    );
    assert_eq!(
        source(&session, ProjectSettingsSource::Published)
            .await
            .settings,
        initial.settings
    );
    rejected(&session, initial.settings.clone(), initial.source_token).await;
    let mut invalid = changed.settings.clone();
    invalid.icon = if invalid.icon == "cube" {
        "book"
    } else {
        "cube"
    }
    .into();
    rejected(&session, invalid, changed.source_token).await;
    let mut invalid = changed.settings.clone();
    invalid.main = Some(SystemIdGenerator.generate());
    rejected(&session, invalid, changed.source_token).await;
    edit(&session, ProjectCommand::Undo).await;
    assert_eq!(
        source(&session, ProjectSettingsSource::Author)
            .await
            .settings,
        initial.settings
    );
    edit(&session, ProjectCommand::Redo).await;
    assert_eq!(
        source(&session, ProjectSettingsSource::Author)
            .await
            .settings,
        changed.settings
    );
    let cursor = session.edit_cursor().unwrap();
    let history = session.history_state().unwrap();
    assert_eq!(session.flush_session_recovery().await.unwrap(), cursor.seq);
    let project = initial.project;
    drop(session);
    drop(provider);
    let provider = backend.provider().await;
    let session = provider
        .open_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    assert_eq!(session.edit_cursor().unwrap(), cursor);
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(
        session
            .query_command_result(&original_query, &OperationContext::default())
            .unwrap(),
        original_fact
    );
    assert_eq!(
        source(&session, ProjectSettingsSource::Author)
            .await
            .source_token,
        changed.source_token
    );
    assert_eq!(
        source(&session, ProjectSettingsSource::SelectedSaved)
            .await
            .source_token,
        initial.source_token
    );
    assert_eq!(
        source(&session, ProjectSettingsSource::Published)
            .await
            .source_token,
        initial.source_token
    );
    let published = save(&session, true).await;
    assert!(published.command.diff.changes.iter().any(|c| matches!(c,
        ProjectChange::SettingsSavedSelectionChanged { before, after }
            if *before == initial.source_token && *after == changed.source_token)));
    assert!(
        !published
            .command
            .diff
            .changes
            .iter()
            .any(|c| matches!(c, ProjectChange::ProjectSettingsChanged { .. }))
    );
    for which in [
        ProjectSettingsSource::Author,
        ProjectSettingsSource::SelectedSaved,
        ProjectSettingsSource::Published,
    ] {
        let v = source(&session, which).await;
        assert_eq!(v.settings, changed.settings);
        assert_eq!(v.source_token, changed.source_token);
        assert!(!v.author_dirty_vs_selected);
    }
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
async fn revision_bytes(
    s: &ProjectSessionHandle,
    asset: db::AssetId,
    revision: db::AssetRevisionId,
) -> Vec<u8> {
    s.read_saved_author_document(
        ProjectSavedAuthorDocumentRequest {
            project: s.manifest().project_id,
            asset,
            revision,
            expected_project_revision: s.current_project_revision().unwrap(),
            max_bytes: 32 << 20,
        },
        OperationContext::default(),
    )
    .await
    .unwrap()
    .bytes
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
async fn pair_case() {
    let backend = Backend::new();
    let provider = backend.provider().await;
    let s = backend.create(&provider, true).await;
    let catalog = s.current_catalog().unwrap();
    let assets: Vec<_> = catalog.assets.keys().copied().collect();
    assert_eq!(assets.len(), 2);
    let a = assets[0];
    let b = assets[1];
    let b_before = body(&s, b).await;
    move_bp(&s, a).await;
    let moved = body(&s, a).await;
    assert!(moved.document.dirty);
    set(&s, "pair").await;
    let settings = source(&s, ProjectSettingsSource::Author).await;
    let original_selected = source(&s, ProjectSettingsSource::SelectedSaved).await;
    let saved = save(&s, true).await;
    assert!(
        saved.saved_through.seq < s.edit_cursor().unwrap().seq,
        "settings-only save must not mark BP edits saved"
    );
    assert_eq!(
        s.current_project_revision().unwrap(),
        saved.command.revision
    );
    assert_ne!(saved.command.revision, moved.project_revision);
    let mut moved_after_settings_save = moved.clone();
    moved_after_settings_save.project_revision = saved.command.revision;
    let mut b_after_settings_save = b_before.clone();
    b_after_settings_save.project_revision = saved.command.revision;
    assert_eq!(body(&s, a).await, moved_after_settings_save);
    assert_eq!(body(&s, b).await, b_after_settings_save);
    let undo_save = edit(&s, ProjectCommand::Undo).await;
    assert_eq!(
        source(&s, ProjectSettingsSource::SelectedSaved)
            .await
            .source_token,
        original_selected.source_token
    );
    assert_eq!(
        source(&s, ProjectSettingsSource::Author).await.source_token,
        settings.source_token
    );
    assert_eq!(
        source(&s, ProjectSettingsSource::Published)
            .await
            .source_token,
        settings.source_token
    );
    assert!(undo_save.changes.iter().any(|c| matches!(c, ProjectChange::SettingsSavedSelectionChanged { before, after } if *before == settings.source_token && *after == original_selected.source_token)));
    assert!(
        !undo_save
            .changes
            .iter()
            .any(|c| matches!(c, ProjectChange::ProjectSettingsChanged { .. }))
    );
    edit(&s, ProjectCommand::Redo).await;
    assert_eq!(
        source(&s, ProjectSettingsSource::SelectedSaved)
            .await
            .source_token,
        settings.source_token
    );
    let all = save(&s, false).await;
    assert_eq!(all.command.status, ProjectCommandStatus::Applied);
    assert_eq!(s.current_project_revision().unwrap(), all.command.revision);
    assert_ne!(all.command.revision, saved.command.revision);
    let mut b_after_all_save = b_before.clone();
    b_after_all_save.project_revision = all.command.revision;
    let pinned = s.current_catalog().unwrap();
    let retained_pin = pinned.assets[&a].current_revision.unwrap();
    let retained_bytes = revision_bytes(&s, a, retained_pin).await;
    let after_a = body(&s, a).await;
    assert!(!after_a.document.dirty);
    edit(&s, ProjectCommand::Undo).await;
    assert_eq!(
        source(&s, ProjectSettingsSource::Author).await.source_token,
        settings.source_token
    );
    assert_eq!(
        source(&s, ProjectSettingsSource::Published)
            .await
            .source_token,
        settings.source_token
    );
    assert_eq!(
        s.current_catalog().unwrap().assets[&a].current_revision,
        catalog.assets[&a].current_revision
    );
    assert_eq!(s.current_catalog().unwrap().revisions, pinned.revisions);
    edit(&s, ProjectCommand::Undo).await; // Undo Settings SaveCP.
    assert_eq!(
        source(&s, ProjectSettingsSource::SelectedSaved)
            .await
            .source_token,
        original_selected.source_token
    );
    let undo_settings = edit(&s, ProjectCommand::Undo).await;
    assert!(undo_settings.changes.iter().any(|c| matches!(c, ProjectChange::ProjectSettingsChanged { before, after } if **before == settings.settings && **after == original_selected.settings)));
    assert!(
        !undo_settings
            .changes
            .iter()
            .any(|c| matches!(c, ProjectChange::SettingsSavedSelectionChanged { .. }))
    );
    assert_eq!(s.current_catalog().unwrap().revisions, pinned.revisions);
    assert_eq!(
        s.current_catalog().unwrap().assets[&a].current_revision,
        catalog.assets[&a].current_revision
    );
    assert_eq!(revision_bytes(&s, a, retained_pin).await, retained_bytes);
    edit(&s, ProjectCommand::Redo).await; // Redo Settings author entry.
    assert_eq!(
        source(&s, ProjectSettingsSource::Author).await.source_token,
        settings.source_token
    );
    assert_eq!(s.current_catalog().unwrap().revisions, pinned.revisions);
    edit(&s, ProjectCommand::Redo).await; // Redo Settings SaveCP.
    edit(&s, ProjectCommand::Redo).await; // Redo owner SaveCP.
    let cursor = s.edit_cursor().unwrap();
    let history = s.history_state().unwrap();
    s.flush_session_recovery().await.unwrap();
    let project = s.manifest().project_id;
    drop(s);
    drop(provider);
    let provider = backend.provider().await;
    let s = provider
        .open_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    assert_eq!(s.history_state().unwrap(), history);
    assert_eq!(body(&s, a).await, after_a);
    assert_eq!(body(&s, b).await, b_after_all_save);
    for which in [
        ProjectSettingsSource::Author,
        ProjectSettingsSource::SelectedSaved,
        ProjectSettingsSource::Published,
    ] {
        assert_eq!(source(&s, which).await.source_token, settings.source_token);
    }
}
async fn owner_undo_then_settings_case() {
    let backend = Backend::new();
    let provider = backend.provider().await;
    let s = backend.create(&provider, true).await;
    let original_settings = source(&s, ProjectSettingsSource::Author).await;
    let original_catalog = s.current_catalog().unwrap();
    let assets: Vec<_> = original_catalog.assets.keys().copied().collect();
    assert_eq!(assets.len(), 2);
    let (a, b) = (assets[0], assets[1]);
    let b_before = body(&s, b).await;
    move_bp(&s, a).await;
    let moved = body(&s, a).await;
    let saved = s
        .save_document_session_edits(
            SystemIdGenerator.generate(),
            a,
            "owner checkpoint".into(),
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
    assert_eq!(
        s.current_project_revision().unwrap(),
        saved.command.revision
    );
    assert_ne!(saved.command.revision, moved.project_revision);
    let mut b_after_owner_save = b_before.clone();
    b_after_owner_save.project_revision = saved.command.revision;
    let published_catalog = s.current_catalog().unwrap();
    let new_pin = published_catalog.assets[&a].current_revision.unwrap();
    assert_ne!(Some(new_pin), original_catalog.assets[&a].current_revision);
    assert!(published_catalog.revisions.contains_key(&new_pin));
    let retained_bytes = revision_bytes(&s, a, new_pin).await;
    edit(&s, ProjectCommand::Undo).await;
    assert_eq!(
        s.current_catalog().unwrap().assets[&a].current_revision,
        original_catalog.assets[&a].current_revision
    );
    assert_eq!(
        s.current_catalog().unwrap().revisions,
        published_catalog.revisions
    );
    assert_eq!(
        body(&s, a)
            .await
            .document
            .bytes
            .materialize(32 << 20)
            .unwrap()
            .to_vec(),
        moved.document.bytes.materialize(32 << 20).unwrap().to_vec()
    );
    let (accepted, query) = set(&s, "after-owner-undo").await;
    let facts = s
        .query_command_result(&query, &OperationContext::default())
        .unwrap();
    assert!(
        matches!(&facts, ProjectCommandResultState::Settled { fact, .. } if fact.command_id == accepted.command_id)
    );
    let author = source(&s, ProjectSettingsSource::Author).await;
    assert_ne!(author.source_token, original_settings.source_token);
    for which in [
        ProjectSettingsSource::SelectedSaved,
        ProjectSettingsSource::Published,
    ] {
        assert_eq!(
            source(&s, which).await.source_token,
            original_settings.source_token
        );
    }
    let a_after = body(&s, a).await;
    assert!(a_after.document.dirty);
    assert_eq!(body(&s, b).await, b_after_owner_save);
    let catalog = s.current_catalog().unwrap();
    assert_eq!(catalog.revisions, published_catalog.revisions);
    assert_eq!(
        catalog.assets[&a].current_revision,
        original_catalog.assets[&a].current_revision
    );
    let cursor = s.edit_cursor().unwrap();
    let history = s.history_state().unwrap();
    s.flush_session_recovery().await.unwrap();
    let project = s.manifest().project_id;
    drop(s);
    drop(provider);
    let provider = backend.provider().await;
    let s = provider
        .open_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    assert_eq!(s.history_state().unwrap(), history);
    assert_eq!(s.current_catalog().unwrap(), catalog);
    assert_eq!(revision_bytes(&s, a, new_pin).await, retained_bytes);
    assert_eq!(body(&s, a).await, a_after);
    assert_eq!(body(&s, b).await, b_after_owner_save);
    assert_eq!(
        s.query_command_result(&query, &OperationContext::default())
            .unwrap(),
        facts
    );
    assert_eq!(
        source(&s, ProjectSettingsSource::Author).await.source_token,
        author.source_token
    );
    for which in [
        ProjectSettingsSource::SelectedSaved,
        ProjectSettingsSource::Published,
    ] {
        assert_eq!(
            source(&s, which).await.source_token,
            original_settings.source_token
        );
    }
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn default_reference_settings_author_save_and_cold() {
    pollster::block_on(empty_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn default_reference_settings_author_save_and_cold() {
    empty_case().await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn pair_settings_save_preserves_bp_dirty_and_catalog_revisions() {
    pollster::block_on(pair_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn pair_settings_save_preserves_bp_dirty_and_catalog_revisions() {
    pair_case().await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn owner_save_undo_then_settings_edit_preserves_raw_revision_inventory_on_cold() {
    pollster::block_on(owner_undo_then_settings_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn owner_save_undo_then_settings_edit_preserves_raw_revision_inventory_on_cold() {
    owner_undo_then_settings_case().await;
}
