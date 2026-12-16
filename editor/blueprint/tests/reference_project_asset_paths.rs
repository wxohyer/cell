//! R4C1 public Provider asset paths contract; same cases on NativeFs and real browser IDB.
#![cfg(feature = "memory-first-authoring")]
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use std::{collections::BTreeMap, sync::Arc};
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
const PROFILE: &str = "qa.r4c1.asset.paths.pair.v1";

struct Backend {
    #[cfg(not(target_arch = "wasm32"))]
    directory: std::path::PathBuf,
}
impl Backend {
    fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let id: ProjectCommandId = SystemIdGenerator.generate();
            let directory = std::path::Path::new("/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r4-normal-project/p3-r4c-asset-lifecycle/r4c1-asset-paths/tests").join(id.to_string());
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
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{result:?}"
    );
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
async fn paths(
    s: &ProjectSessionHandle,
    source: ProjectAssetPathsSource,
) -> ProjectAssetPathsSourceView {
    let v = s
        .query_project_asset_paths_source(ProjectAssetPathsSourceQuery {
            project: s.manifest().project_id,
            expected_revision: s.current_project_revision().unwrap(),
            expected_cursor: s.edit_cursor().unwrap(),
            source,
        })
        .await
        .unwrap();
    assert_eq!(v.coverage, ProjectAssetPathsCoverage::AssetPathsOnly);
    assert_eq!(v.project, s.manifest().project_id);
    assert_eq!(v.revision, s.current_project_revision().unwrap());
    assert_eq!(v.cursor, s.edit_cursor().unwrap());
    assert_eq!(v.source, source);
    assert!(v.explicit_root);
    assert_eq!(v.read_only, source != ProjectAssetPathsSource::Author);
    assert!(v.records.windows(2).all(|w| w[0].asset < w[1].asset));
    v
}
async fn sources(s: &ProjectSessionHandle) -> Vec<ProjectAssetPathsSourceView> {
    let mut out = Vec::new();
    for source in [
        ProjectAssetPathsSource::Author,
        ProjectAssetPathsSource::SelectedSaved,
        ProjectAssetPathsSource::Published,
    ] {
        out.push(paths(s, source).await);
    }
    out
}
fn asset(id: db::AssetId) -> ProjectEntryRef {
    ProjectEntryRef::Asset { id }
}
fn folder(p: &str) -> ProjectEntryRef {
    ProjectEntryRef::Folder {
        path: db::AssetPath::new(p).unwrap(),
    }
}
fn rename(id: db::AssetId, name: &str) -> ProjectCommand {
    ProjectCommand::RenameEntry {
        target: asset(id),
        name: name.into(),
    }
}
fn relocate(ids: &[db::AssetId], destination: ProjectEntryRef) -> ProjectCommand {
    ProjectCommand::MoveEntries {
        targets: ids.iter().map(|id| asset(*id)).collect(),
        destination,
    }
}
async fn destination(s: &ProjectSessionHandle, name: &str) {
    edit(
        s,
        ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project {
                id: s.manifest().project_id,
            },
            name: name.into(),
        },
    )
    .await;
}
async fn unchanged(
    s: &ProjectSessionHandle,
    command: ProjectCommand,
    expect: Option<ProjectErrorCode>,
) {
    let catalog = s.current_catalog().unwrap();
    let before = sources(s).await;
    let cursor = s.edit_cursor().unwrap();
    let history = s.history_state().unwrap();
    let result = s
        .accept_session_edit(
            SystemIdGenerator.generate(),
            command,
            "atomic/noop".into(),
            s.current_project_revision().unwrap(),
            cursor,
        )
        .await;
    let result = result.expect("formal accept must return its typed terminal result");
    assert_eq!(result.from, cursor);
    assert_eq!(result.to, cursor, "{result:?}");
    assert!(result.changes.is_empty());
    if let Some(code) = expect {
        let expected_status = if code == ProjectErrorCode::Unsupported {
            ProjectSessionEditStatus::Unsupported
        } else {
            ProjectSessionEditStatus::Rejected
        };
        assert_eq!(result.status, expected_status, "{result:?}");
        assert!(
            !result.diagnostics.is_empty(),
            "rejection must retain its exact diagnostic"
        );
        assert!(
            result
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == code),
            "expected {code:?}: {result:?}"
        );
    } else {
        assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
        assert!(
            result.diagnostics.is_empty(),
            "verified no-op has no rejection diagnostic"
        );
    }
    assert_eq!(s.current_catalog().unwrap(), catalog);
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    assert_eq!(s.history_state().unwrap(), history);
    assert_eq!(sources(s).await, before);
}
async fn cold(
    backend: &Backend,
    provider: ProjectStoreProviderHandle,
    s: ProjectSessionHandle,
    query: Option<ProjectCommandResultQuery>,
) -> (ProjectStoreProviderHandle, ProjectSessionHandle) {
    let before = sources(&s).await;
    let catalog = s.current_catalog().unwrap();
    let cursor = s.edit_cursor().unwrap();
    let history = s.history_state().unwrap();
    let fact = query.as_ref().map(|q| {
        s.query_command_result(q, &OperationContext::default())
            .unwrap()
    });
    let project = s.manifest().project_id;
    s.flush_session_recovery().await.unwrap();
    drop(s);
    drop(provider);
    let provider = backend.provider().await;
    let s = provider
        .open_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    assert_eq!(sources(&s).await, before);
    assert_eq!(s.current_catalog().unwrap(), catalog);
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    assert_eq!(s.history_state().unwrap(), history);
    if let Some(q) = query {
        assert_eq!(
            Some(
                s.query_command_result(&q, &OperationContext::default())
                    .unwrap()
            ),
            fact
        );
    }
    (provider, s)
}
async fn lifecycle_case() {
    let backend = Backend::new();
    let provider = backend.provider().await;
    let s = backend.create(&provider, true).await;
    let initial = sources(&s).await;
    assert!(
        initial
            .iter()
            .all(|view| view.source_token == initial[0].source_token)
    );
    let catalog = s.current_catalog().unwrap();
    let ids: Vec<_> = catalog.assets.keys().copied().collect();
    assert_eq!(ids.len(), 2);
    let a = ids[0];
    let b = ids[1];
    let a_body = body(&s, a).await;
    let b_body = body(&s, b).await;
    destination(&s, "Destination").await;
    let cursor = s.edit_cursor().unwrap();
    let history = s.history_state().unwrap();
    let before = sources(&s).await;
    let plan = s
        .prepare_session_edit(
            SystemIdGenerator.generate(),
            rename(a, "Renamed.bp"),
            "cancel".into(),
            s.current_project_revision().unwrap(),
            cursor,
        )
        .await
        .unwrap();
    drop(plan);
    assert_eq!(sources(&s).await, before);
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    assert_eq!(s.history_state().unwrap(), history);
    let cid = SystemIdGenerator.generate();
    let plan = s
        .prepare_session_edit(
            cid,
            rename(a, "Renamed.bp"),
            "original rename".into(),
            s.current_project_revision().unwrap(),
            cursor,
        )
        .await
        .unwrap();
    let query = plan.result_query(1 << 20).unwrap();
    let renamed = s.apply_prepared_session_edit(plan).await.unwrap();
    assert_eq!(renamed.command_id, cid);
    assert_eq!(
        renamed.changes,
        vec![ProjectChange::EntryRenamed {
            target: asset(a),
            before: catalog.assets[&a].display_name.clone(),
            after: "Renamed.bp".into()
        }]
    );
    unchanged(&s, rename(a, "Renamed.bp"), None).await;
    unchanged(&s, relocate(&[a, b], folder("Graphs")), None).await;
    edit(&s, relocate(&[a], folder("Destination"))).await;
    // Mixed changed/unchanged all-Asset batch must retain the changed second owner.
    let moved = edit(&s, relocate(&[a, b], folder("Destination"))).await;
    assert_eq!(moved.changes.len(), 1);
    assert!(matches!(&moved.changes[0],ProjectChange::EntryMoved {target,..} if *target==asset(b)));
    unchanged(&s, relocate(&[a, b], folder("Destination")), None).await;
    assert_eq!(body(&s, a).await, a_body);
    assert_eq!(body(&s, b).await, b_body);
    let current = s.current_catalog().unwrap();
    assert_eq!(current.revisions, catalog.revisions);
    for id in ids {
        let mut after = current.assets[&id].clone();
        let original = &catalog.assets[&id];
        after.path = original.path.clone();
        after.display_name = original.display_name.clone();
        assert_eq!(&after, original);
    }
    assert_eq!(
        paths(&s, ProjectAssetPathsSource::SelectedSaved)
            .await
            .source_token,
        initial[1].source_token
    );
    let author_before_save = paths(&s, ProjectAssetPathsSource::Author).await;
    assert!(author_before_save.author_dirty_vs_selected);
    assert_ne!(author_before_save.source_token, initial[1].source_token);
    let original_fact = match s
        .query_command_result(&query, &OperationContext::default())
        .unwrap()
    {
        ProjectCommandResultState::Settled {
            fact,
            details: ProjectCommandResultDetails::Available { .. },
        } => fact,
        other => panic!("original path result before save: {other:?}"),
    };
    let resource_selection_changes = |changes: &[ProjectChange]| {
        changes
            .iter()
            .filter_map(|change| match change {
                ProjectChange::ResourceSavedSelectionChanged { before, after } => {
                    Some((*before, *after))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let save_result = save(&s, false).await;
    let save_selection_changes = resource_selection_changes(&save_result.command.diff.changes);
    let [(saved_before, saved_after)] = save_selection_changes.as_slice() else {
        panic!("expected one resource Saved selection change: {save_selection_changes:?}");
    };
    assert_ne!(saved_before, saved_after);
    assert_eq!(
        s.query_command_result(&query, &OperationContext::default())
            .unwrap(),
        ProjectCommandResultState::Settled {
            fact: original_fact,
            details: ProjectCommandResultDetails::Expired
        }
    );
    let saved = sources(&s).await;
    assert!(saved.iter().all(|v| v.records == saved[0].records
        && v.source_token == author_before_save.source_token
        && !v.author_dirty_vs_selected));
    assert_eq!(s.current_catalog().unwrap().revisions, catalog.revisions);
    let (_provider, s) = cold(&backend, provider, s, Some(query)).await;
    let undo = edit(&s, ProjectCommand::Undo).await;
    assert_eq!(
        resource_selection_changes(&undo.changes),
        vec![(*saved_after, *saved_before)]
    );
    assert_eq!(
        paths(&s, ProjectAssetPathsSource::SelectedSaved)
            .await
            .source_token,
        initial[1].source_token
    );
    assert_eq!(
        paths(&s, ProjectAssetPathsSource::Author).await.records,
        saved[0].records
    );
    assert_eq!(
        paths(&s, ProjectAssetPathsSource::Published).await.records,
        saved[0].records
    );
    edit(&s, ProjectCommand::Undo).await;
    edit(&s, rename(a, "Branch.bp")).await;
    assert_eq!(s.history_state().unwrap().redo_len, 0);
}
async fn conflicts_case() {
    let backend = Backend::new();
    let provider = backend.provider().await;
    let s = backend.create(&provider, true).await;
    destination(&s, "Destination").await;
    let catalog = s.current_catalog().unwrap();
    let ids: Vec<_> = catalog.assets.keys().copied().collect();
    let a = ids[0];
    let b = ids[1];
    let before_a = body(&s, a).await;
    let before_b = body(&s, b).await;
    let b_name = catalog.assets[&b]
        .path
        .as_str()
        .rsplit('/')
        .next()
        .unwrap()
        .to_string();
    let root = ProjectEntryRef::Project {
        id: s.manifest().project_id,
    };
    for (cmd, code) in [
        (rename(a, &b_name), ProjectErrorCode::PathConflict),
        (rename(a, "../Escape.bp"), ProjectErrorCode::InvalidRequest),
        (
            relocate(&[], folder("Destination")),
            ProjectErrorCode::InvalidRequest,
        ),
        (
            relocate(&[a, a], folder("Destination")),
            ProjectErrorCode::InvalidRequest,
        ),
        (
            relocate(&[a, SystemIdGenerator.generate()], folder("Destination")),
            ProjectErrorCode::TargetNotFound,
        ),
        (
            relocate(&[a, b], folder("Missing")),
            ProjectErrorCode::TargetNotFound,
        ),
        (
            ProjectCommand::MoveEntries {
                targets: vec![asset(a), folder("Destination")],
                destination: root.clone(),
            },
            ProjectErrorCode::Unsupported,
        ),
        (
            ProjectCommand::RenameEntry {
                target: folder("Graphs"),
                name: "Destination".into(),
            },
            ProjectErrorCode::PathConflict,
        ),
        (
            ProjectCommand::MoveEntries {
                targets: vec![folder("Graphs"), folder("Missing")],
                destination: folder("Destination"),
            },
            ProjectErrorCode::TargetNotFound,
        ),
        (
            relocate(
                &[a, b],
                ProjectEntryRef::Project {
                    id: SystemIdGenerator.generate(),
                },
            ),
            ProjectErrorCode::TargetNotFound,
        ),
    ] {
        unchanged(&s, cmd, Some(code)).await;
    }
    // A single folder edit rewrites both owner paths, leaving saved sources untouched.
    let original = sources(&s).await;
    for (command, prefix) in [
        (
            ProjectCommand::RenameEntry {
                target: folder("Graphs"),
                name: "WithAssets".into(),
            },
            "WithAssets",
        ),
        (
            ProjectCommand::MoveEntries {
                targets: vec![folder("Graphs")],
                destination: folder("Destination"),
            },
            "Destination/Graphs",
        ),
    ] {
        let depth = s.history_state().unwrap().undo_len;
        let result = edit(&s, command).await;
        assert_eq!(result.history.undo_len, depth + 1);
        let current = sources(&s).await;
        let mut expected = original[0].records.clone();
        assert_eq!(expected.len(), 2);
        for record in &mut expected {
            let leaf = record.path.as_str().strip_prefix("Graphs/").unwrap();
            record.path = db::AssetPath::new(format!("{prefix}/{leaf}")).unwrap();
        }
        assert_eq!(current[0].records, expected);
        assert!(current[0].author_dirty_vs_selected);
        for index in [1, 2] {
            assert_eq!(current[index].catalog_token, original[index].catalog_token);
            assert_eq!(current[index].records, original[index].records);
        }
        assert_eq!(body(&s, a).await, before_a);
        assert_eq!(body(&s, b).await, before_b);
        edit(&s, ProjectCommand::Undo).await;
        let restored = paths(&s, ProjectAssetPathsSource::Author).await;
        assert_eq!(restored.records, original[0].records);
        assert_eq!(restored.source_token, original[0].source_token);
        assert!(!restored.author_dirty_vs_selected);
    }
    // Cross-owner collision after a successful first source: no partial batch write.
    edit(&s, relocate(&[a], folder("Destination"))).await;
    edit(&s, rename(a, &b_name)).await;
    unchanged(
        &s,
        relocate(&[a, b], folder("Destination")),
        Some(ProjectErrorCode::PathConflict),
    )
    .await;
    assert_eq!(body(&s, a).await, before_a);
    assert_eq!(body(&s, b).await, before_b);
}
async fn assert_revision_layers(
    s: &ProjectSessionHandle,
    asset: db::AssetId,
    logical_pin: Option<db::AssetRevisionId>,
    inventory: &db::ResourceCatalog,
    published_pin: Option<db::AssetRevisionId>,
) {
    let catalog = s.current_catalog().unwrap();
    assert_eq!(catalog.assets[&asset].current_revision, logical_pin);
    assert_eq!(
        catalog.revisions, inventory.revisions,
        "complete immutable revision inventory survives history moves"
    );
    let published_paths = paths(s, ProjectAssetPathsSource::Published).await;
    let published_path = &published_paths
        .records
        .iter()
        .find(|entry| entry.asset == asset)
        .unwrap()
        .path;
    let snapshot = s
        .saved_publication_snapshot(
            s.manifest().project_id,
            s.current_project_revision().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        snapshot.project_revision,
        s.current_project_revision().unwrap()
    );
    assert_eq!(
        snapshot.catalog.assets[&asset].current_revision,
        published_pin
    );
    assert_eq!(&snapshot.catalog.assets[&asset].path, published_path);
    let mut query = ProjectAssetQuery::new(s.manifest().project_id);
    query.expected_revision = Some(s.current_project_revision().unwrap());
    query.limit = 2;
    let published = s.query_saved_assets(query).await.unwrap();
    assert_eq!(
        published.project_revision,
        s.current_project_revision().unwrap()
    );
    assert_eq!(published.assets.len(), 2);
    assert!(published.next_cursor.is_none());
    assert_eq!(
        &published
            .assets
            .iter()
            .find(|entry| entry.asset == asset)
            .unwrap()
            .relative_path,
        published_path
    );
    assert_eq!(
        published
            .assets
            .iter()
            .find(|entry| entry.asset == asset)
            .unwrap()
            .saved_revision,
        published_pin,
        "Saved asset metadata reads Published independently of logical selection"
    );
}
async fn assert_published_domain(
    s: &ProjectSessionHandle,
    asset: db::AssetId,
    expected: &ProjectDomainView,
) {
    let actual = s
        .query_saved_domain(ProjectDomainQuery::new(asset))
        .await
        .unwrap();
    assert_eq!(actual.project, expected.project);
    assert_eq!(actual.asset, expected.asset);
    assert_eq!(
        actual.project_revision,
        s.current_project_revision().unwrap()
    );
    assert_eq!(actual.document_revision, expected.document_revision);
    assert!(actual.read_only);
    assert!(!actual.dirty);
    assert_eq!(actual.snapshot.schema_id, expected.snapshot.schema_id);
    assert_eq!(
        actual.snapshot.schema_version,
        expected.snapshot.schema_version
    );
    assert_eq!(actual.snapshot.domain, expected.snapshot.domain);
    assert_eq!(actual.snapshot.scope, expected.snapshot.scope);
    assert_eq!(actual.snapshot.revision, expected.snapshot.revision);
    assert!(actual.snapshot.next_cursor.is_none());
    assert!(expected.snapshot.next_cursor.is_none());
    assert_eq!(actual.snapshot.nodes.len(), expected.snapshot.nodes.len());
    // Compare persistent semantic identities, values and relations. Affordances,
    // UI state and origin labels are delivery projections rather than body data.
    for (actual, expected) in actual.snapshot.nodes.iter().zip(&expected.snapshot.nodes) {
        assert_eq!(actual.reference, expected.reference);
        assert_eq!(actual.kind, expected.kind);
        assert_eq!(actual.properties, expected.properties);
        assert_eq!(actual.relations, expected.relations);
    }
}
async fn preserve_body_save_then_path_undo_case() {
    let backend = Backend::new();
    let provider = backend.provider().await;
    let s = backend.create(&provider, true).await;
    let original = s.current_catalog().unwrap();
    let a = *original.assets.keys().next().unwrap();
    let initial_body = body(&s, a).await;
    edit(&s, rename(a, "PreservePath.bp")).await;
    move_bp(&s, a).await;
    let plan = s
        .prepare_session_save_scoped_with_history(
            SystemIdGenerator.generate(),
            ProjectSessionSaveScope::Document(a),
            ProjectSessionSaveHistory::Preserve,
            "later body publication without checkpoint".into(),
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        s.apply_prepared_session_save(plan)
            .await
            .unwrap()
            .command
            .status,
        ProjectCommandStatus::Applied
    );
    let inventory = s.current_catalog().unwrap();
    let latest = inventory.assets[&a].current_revision;
    assert_ne!(latest, original.assets[&a].current_revision);
    assert_revision_layers(&s, a, latest, &inventory, latest).await;
    edit(&s, ProjectCommand::Undo).await; // body delta, Preserve adds no save checkpoint.
    assert_revision_layers(&s, a, latest, &inventory, latest).await;
    assert_eq!(
        body(&s, a)
            .await
            .document
            .bytes
            .materialize(32 << 20)
            .unwrap(),
        initial_body.document.bytes.materialize(32 << 20).unwrap()
    );
    edit(&s, ProjectCommand::Undo).await; // path undo must preserve the later body publication pin.
    assert_revision_layers(&s, a, latest, &inventory, latest).await;
    assert_eq!(
        s.current_catalog().unwrap().assets[&a].path,
        original.assets[&a].path
    );
    let (_provider, s) = cold(&backend, provider, s, None).await;
    assert_revision_layers(&s, a, latest, &inventory, latest).await;
}
async fn isolation_case() {
    let backend = Backend::new();
    let provider = backend.provider().await;
    let s = backend.create(&provider, true).await;
    let catalog = s.current_catalog().unwrap();
    let a = *catalog.assets.keys().next().unwrap();
    let initial = paths(&s, ProjectAssetPathsSource::SelectedSaved).await;
    // Original Folder and Settings entries precede the path history.
    destination(&s, "PathB").await;
    destination(&s, "PathC").await;
    destination(&s, "TrashMe").await;
    let settings = s
        .query_project_settings_source(ProjectSettingsSourceQuery {
            project: s.manifest().project_id,
            expected_revision: s.current_project_revision().unwrap(),
            expected_cursor: s.edit_cursor().unwrap(),
            source: ProjectSettingsSource::Author,
        })
        .await
        .unwrap();
    let mut changed = settings.settings;
    changed.description = "mixed path and settings".into();
    edit(
        &s,
        ProjectCommand::UpdateProjectSettings {
            settings: changed,
            expected_manifest: settings.source_token,
        },
    )
    .await;
    edit(&s, rename(a, "PathOnly.bp")).await;
    move_bp(&s, a).await;
    let dirty = body(&s, a).await;
    edit(&s, relocate(&[a], folder("PathB"))).await;
    edit(&s, relocate(&[a], folder("PathC"))).await;
    // PathB is now empty, but remains an endpoint of the original move effect.
    edit(
        &s,
        ProjectCommand::DeleteEntries {
            targets: vec![folder("PathB")],
        },
    )
    .await;
    edit(
        &s,
        ProjectCommand::DeleteEntries {
            targets: vec![folder("TrashMe")],
        },
    )
    .await;
    save(&s, true).await;
    assert_eq!(
        paths(&s, ProjectAssetPathsSource::SelectedSaved)
            .await
            .source_token,
        initial.source_token
    );
    assert_eq!(
        paths(&s, ProjectAssetPathsSource::Published)
            .await
            .source_token,
        initial.source_token
    );
    let plan = s
        .prepare_session_save_scoped_with_history(
            SystemIdGenerator.generate(),
            ProjectSessionSaveScope::Document(a),
            ProjectSessionSaveHistory::Checkpoint,
            "owner only".into(),
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        s.apply_prepared_session_save(plan)
            .await
            .unwrap()
            .command
            .status,
        ProjectCommandStatus::Applied
    );
    assert_eq!(
        paths(&s, ProjectAssetPathsSource::SelectedSaved)
            .await
            .source_token,
        initial.source_token
    );
    assert_eq!(
        paths(&s, ProjectAssetPathsSource::Published)
            .await
            .source_token,
        initial.source_token
    );
    assert!(
        paths(&s, ProjectAssetPathsSource::Author)
            .await
            .author_dirty_vs_selected
    );
    let published = s.current_catalog().unwrap();
    assert_ne!(
        published.assets[&a].current_revision,
        catalog.assets[&a].current_revision
    );
    let content_revision = published.assets[&a].current_revision;
    let saved = save(&s, false).await;
    assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
    assert_eq!(
        s.current_catalog().unwrap().assets[&a].current_revision,
        content_revision
    );
    let version_inventory = s.current_catalog().unwrap();
    let expected_published_domain = s
        .query_saved_domain(ProjectDomainQuery::new(a))
        .await
        .unwrap();
    let author = paths(&s, ProjectAssetPathsSource::Author).await;
    assert!(!author.author_dirty_vs_selected);
    assert_ne!(author.source_token, initial.source_token);
    let (_provider, s) = cold(&backend, provider, s, None).await;
    let actual = body(&s, a).await;
    assert_eq!(actual.document.domain, dirty.document.domain);
    assert_eq!(actual.document.revision, dirty.document.revision);
    assert_eq!(
        actual.document.bytes.materialize(32 << 20).unwrap(),
        dirty.document.bytes.materialize(32 << 20).unwrap()
    );
    assert!(!actual.document.dirty);
    edit(&s, ProjectCommand::Undo).await; // SaveAll selection.
    assert_revision_layers(
        &s,
        a,
        content_revision,
        &version_inventory,
        content_revision,
    )
    .await;
    edit(&s, ProjectCommand::Undo).await; // owner save selection.
    let logical_pin = s.current_catalog().unwrap().assets[&a].current_revision;
    assert_eq!(logical_pin, catalog.assets[&a].current_revision);
    assert_published_domain(&s, a, &expected_published_domain).await;
    assert_revision_layers(&s, a, logical_pin, &version_inventory, content_revision).await;
    edit(&s, ProjectCommand::Undo).await; // settings save selection.
    assert_revision_layers(&s, a, logical_pin, &version_inventory, content_revision).await;
    edit(&s, ProjectCommand::Undo).await; // TrashMe deletion.
    assert_revision_layers(&s, a, logical_pin, &version_inventory, content_revision).await;
    edit(&s, ProjectCommand::Undo).await; // PathB deletion restores original endpoint.
    assert_revision_layers(&s, a, logical_pin, &version_inventory, content_revision).await;
    edit(&s, ProjectCommand::Undo).await; // C -> B.
    assert_revision_layers(&s, a, logical_pin, &version_inventory, content_revision).await;
    assert_eq!(
        s.current_catalog().unwrap().assets[&a].path.as_str(),
        "PathB/PathOnly.bp"
    );
    edit(&s, ProjectCommand::Undo).await; // B -> original Graphs parent.
    assert_revision_layers(&s, a, logical_pin, &version_inventory, content_revision).await;
    assert_eq!(
        s.current_catalog().unwrap().assets[&a].path.as_str(),
        "Graphs/PathOnly.bp"
    );
    edit(&s, ProjectCommand::Undo).await; // body.
    assert_published_domain(&s, a, &expected_published_domain).await;
    let author_after_body_undo = s.query_domain(ProjectDomainQuery::new(a)).await.unwrap();
    let values = |view: &ProjectDomainView| {
        view.snapshot
            .nodes
            .iter()
            .map(|node| {
                node.properties
                    .iter()
                    .map(|(key, property)| (key.clone(), property.value.clone()))
                    .collect::<BTreeMap<_, _>>()
            })
            .collect::<Vec<_>>()
    };
    assert_ne!(
        values(&author_after_body_undo),
        values(&expected_published_domain),
        "actual author values reverted while Published domain retains later body; mutability/UI flags cannot satisfy this difference"
    );
    assert_revision_layers(&s, a, logical_pin, &version_inventory, content_revision).await;
    edit(&s, ProjectCommand::Undo).await; // path; preserve selected pin and complete later revision inventory.
    assert_revision_layers(&s, a, logical_pin, &version_inventory, content_revision).await;
    edit(&s, ProjectCommand::Undo).await; // old Settings entry with original path Catalog.
    assert_revision_layers(&s, a, logical_pin, &version_inventory, content_revision).await;
    edit(&s, ProjectCommand::Undo).await; // old TrashMe creation.
    assert_revision_layers(&s, a, logical_pin, &version_inventory, content_revision).await;
    edit(&s, ProjectCommand::Undo).await; // old PathC creation.
    assert_revision_layers(&s, a, logical_pin, &version_inventory, content_revision).await;
    edit(&s, ProjectCommand::Undo).await; // old PathB creation.
    assert_revision_layers(&s, a, logical_pin, &version_inventory, content_revision).await;
    assert_eq!(
        paths(&s, ProjectAssetPathsSource::Author)
            .await
            .source_token,
        initial.source_token
    );
    assert_eq!(
        paths(&s, ProjectAssetPathsSource::Published).await.records,
        author.records
    );
    let (_provider, s) = cold(&backend, _provider, s, None).await;
    assert_revision_layers(&s, a, logical_pin, &version_inventory, content_revision).await;
    preserve_body_save_then_path_undo_case().await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn public_asset_paths_original_identity_noops_history_cold() {
    pollster::block_on(lifecycle_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn public_asset_paths_original_identity_noops_history_cold() {
    lifecycle_case().await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn public_asset_paths_batch_conflicts_are_atomic() {
    pollster::block_on(conflicts_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn public_asset_paths_batch_conflicts_are_atomic() {
    conflicts_case().await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn public_asset_paths_partial_save_settings_trash_domain_and_late_revision() {
    pollster::block_on(isolation_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn public_asset_paths_partial_save_settings_trash_domain_and_late_revision() {
    isolation_case().await;
}
