//! Product author-to-Player preparation shared by GUI and non-Widget Hosts.
//! This composes the original freezer/compiler/domain validators; it creates no
//! Project commands, execution approvals, simulation clock or runtime authority.
use crate::{frozen_function_input::FunctionExecutionGrant, run_compile::PreparedRunInput};
use cell_project::{ProjectEditCursor, ProjectRevision, ProjectSessionPort};
use cell_storage::OperationContext;
use std::{collections::BTreeMap, sync::Arc};

pub use cell_publish::compile::TrialSelection;
pub use cell_publish::input::{RunInputLimits, RunReadPolicy};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthorRunEntry {
    Main,
    Asset(db::AssetId),
    UiTest(db::AssetId),
    GraphTrial(TrialSelection),
    InteractiveGraphTrial(TrialSelection),
}
/// The caller captures this baseline from its authorized original Session. A
/// stale baseline is rejected, never replaced with a newer cursor or Saved root.
#[derive(Clone, Debug)]
pub struct AuthorRunRequest {
    pub project: db::ProjectId,
    pub revision: ProjectRevision,
    pub author_cursor: Option<ProjectEditCursor>,
    pub policy: RunReadPolicy,
    pub entry: AuthorRunEntry,
    pub limits: RunInputLimits,
}

/// CPU/source phase. WidgetFactoryRegistry remains on the installing Host thread;
/// this result is not complete Player/UI validation until prepare_player succeeds.
pub async fn prepare_source(
    session: &dyn ProjectSessionPort,
    request: AuthorRunRequest,
    function_grants: &BTreeMap<String, FunctionExecutionGrant>,
    cache: Option<Arc<editor_resources::resource_cache::ResourceCache>>,
    context: OperationContext,
) -> Result<Arc<PreparedRunInput>, String> {
    if session.manifest().project_id != request.project {
        return Err("运行准备来源属于其他项目".into());
    }
    let cursor = crate::run_input::read_with_backoff(&context, || {
        std::future::ready(session.author_cursor())
    })
    .await
    .map_err(|error| error.to_string())?;
    if cursor != request.author_cursor {
        return Err("运行准备期间作者游标已变化，请重新读取运行来源".into());
    }
    if let AuthorRunEntry::GraphTrial(selection)
    | AuthorRunEntry::InteractiveGraphTrial(selection) = request.entry
    {
        if selection.project != request.project || selection.project_revision != request.revision {
            return Err("试跑选择与原运行来源不一致".into());
        }
    }
    let input = match request.entry {
        AuthorRunEntry::Main => {
            crate::run_input::resolve_main(
                session,
                request.revision,
                request.policy,
                request.limits,
                context.clone(),
            )
            .await
        }
        AuthorRunEntry::Asset(asset) | AuthorRunEntry::UiTest(asset) => {
            crate::run_input::resolve_asset(
                session,
                asset,
                request.revision,
                request.policy,
                request.limits,
                context.clone(),
            )
            .await
        }
        AuthorRunEntry::GraphTrial(selection)
        | AuthorRunEntry::InteractiveGraphTrial(selection) => {
            crate::run_input::resolve_asset(
                session,
                selection.asset,
                request.revision,
                request.policy,
                request.limits,
                context.clone(),
            )
            .await
        }
    }
    .map_err(|error| error.to_string())?;
    if input.project != request.project
        || input.project_revision != request.revision
        || input.policy != request.policy
        || input.author_cursor != cursor
    {
        return Err("运行准备冻结来源与原请求不一致".into());
    }
    if matches!(request.entry, AuthorRunEntry::UiTest(_))
        && input
            .assets
            .get(&input.root)
            .is_none_or(|asset| asset.kind != db::AssetKind::Custom("ui".into()))
    {
        return Err("测试当前界面只接受UI资源".into());
    }
    context.check(0).map_err(|error| error.to_string())?;
    let specs = blueprint::builtin_operation_specs();
    let mut prepared = match request.entry {
        AuthorRunEntry::GraphTrial(selection) => {
            crate::run_compile::prepare_graph_trial_selection(Arc::new(input), &specs, selection)?
        }
        AuthorRunEntry::InteractiveGraphTrial(selection) => {
            crate::run_compile::prepare_interactive_graph_trial(Arc::new(input), &specs, selection)?
        }
        _ => crate::run_compile::prepare_run(Arc::new(input), &specs)?,
    };
    let (task_libraries, sync_libraries) =
        crate::frozen_function_input::prepare_functions_with_sync(
            &prepared,
            session,
            function_grants,
            context.clone(),
        )
        .await?;
    prepared.function_libraries = Arc::new(task_libraries);
    prepared.sync_functions = Arc::new(sync_libraries);
    if matches!(
        prepared.entry,
        crate::run_compile::RunEntryKind::Scene | crate::run_compile::RunEntryKind::Prefab
    ) {
        let key = prepared.frozen.root;
        let scene = crate::frozen_scene_input::prepare_scene_with_cache(
            &prepared.frozen,
            session,
            key,
            context.clone(),
            cache,
        )
        .await?;
        prepared.scenes.insert(key, Arc::new(scene));
    }
    context.check(0).map_err(|error| error.to_string())?;
    Ok(Arc::new(prepared))
}

/// Real product registry. Both GUI installation and a non-Widget Host use this
/// same built-in registration; it initializes no UiScene, GPU or audio device.
pub fn runtime_registry() -> Result<eui::WidgetFactoryRegistry, String> {
    cell_ui_eui::widget_registry().map_err(|error| error.to_string())
}

/// Complete original UI/Scene/behavior/constructor validation, on the caller's
/// thread with its real registry. prepare_metadata alone is intentionally absent.
pub fn prepare_player(
    input: &Arc<PreparedRunInput>,
    registry: &eui::WidgetFactoryRegistry,
) -> Result<Arc<cell_player::prepared::PreparedPlayerInput>, String> {
    crate::player_input::prepare(input, registry)
}

#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::{
        ProjectCommand, ProjectCommandStatus, ProjectEntryRef, ProjectSessionHandle,
    };

    async fn fixture(
        name: &str,
        kind: db::AssetKind,
    ) -> (tempfile::TempDir, ProjectSessionHandle, db::AssetId) {
        let directory = tempfile::tempdir().unwrap();
        let provider = cell_project::DesktopProjectStoreProvider::with_user_state_root(
            directory.path().join("state"),
        );
        let session = crate::project_lifecycle_service::execute_create(
            &provider,
            cell_project::ProjectLifecycleRequest::create(cell_project::ProjectCreateRequest {
                name: name.into(),
                locator: Some(cell_project::ProjectLocator::DesktopPath(
                    directory.path().join(format!("{name}.cell")),
                )),
            }),
        )
        .await
        .into_session()
        .unwrap();
        let project = session.manifest().project_id;
        command(
            &session,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: match &kind {
                    db::AssetKind::Blueprint => "Main.bp",
                    db::AssetKind::Scene => "Main.scene",
                    db::AssetKind::Prefab => "Main.prefab",
                    _ => "Main.eui",
                }
                .into(),
                kind: kind.clone(),
            },
        )
        .await;
        let asset = session
            .current_catalog()
            .unwrap()
            .assets
            .values()
            .find(|asset| asset.kind == kind)
            .unwrap()
            .id;
        if kind != db::AssetKind::Prefab {
            command(
                &session,
                ProjectCommand::SetEntrypoint {
                    role: "main".into(),
                    asset: Some(asset),
                },
            )
            .await;
        }
        (directory, session, asset)
    }
    async fn command(session: &ProjectSessionHandle, command: ProjectCommand) {
        let revision =
            ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
        let accepted = session
            .accept_session_edit(
                SystemIdGenerator.generate(),
                command,
                "author factory fixture".into(),
                revision,
                session.edit_cursor().unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            accepted.status,
            cell_project::ProjectSessionEditStatus::AcceptedInSession,
            "{accepted:?}"
        );
        let saved = session
            .save_all_session_edits(
                SystemIdGenerator.generate(),
                "publish author factory baseline".into(),
                revision,
                accepted.to,
            )
            .await
            .unwrap();
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{saved:?}"
        );
        assert_eq!(saved.saved_through, accepted.to);
    }
    fn request(session: &ProjectSessionHandle, entry: AuthorRunEntry) -> AuthorRunRequest {
        AuthorRunRequest {
            project: session.manifest().project_id,
            revision: ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation),
            author_cursor: session.author_cursor().unwrap(),
            policy: RunReadPolicy::ConfirmedAuthor,
            entry,
            limits: Default::default(),
        }
    }
    async fn author(
        session: &ProjectSessionHandle,
        asset: db::AssetId,
    ) -> cell_project::ProjectAuthorDocument {
        session
            .read_author_document(
                cell_project::ProjectAuthorDocumentRequest {
                    project: session.manifest().project_id,
                    asset,
                    expected_project_revision: ProjectRevision::new(
                        session.current_explorer_snapshot().unwrap().generation,
                    ),
                    max_bytes: 32 * 1024 * 1024,
                },
                OperationContext::default(),
            )
            .await
            .unwrap()
    }
    fn authority(
        session: &ProjectSessionHandle,
    ) -> (
        cell_project::ProjectHistoryState,
        Option<ProjectEditCursor>,
        db::ResourceCatalog,
        u64,
    ) {
        (
            session.history_state().unwrap(),
            session.author_cursor().unwrap(),
            session.current_catalog().unwrap(),
            session.current_explorer_snapshot().unwrap().generation,
        )
    }
    fn assert_compiler_parity(left: &PreparedRunInput, right: &PreparedRunInput) {
        assert_eq!(left.frozen.assets, right.frozen.assets);
        assert_eq!(left.frozen.floating, right.frozen.floating);
        assert_eq!(
            (
                left.frozen.project,
                left.frozen.project_revision,
                left.frozen.author_cursor,
                left.frozen.root,
                left.frozen.policy,
                left.frozen.fingerprint
            ),
            (
                right.frozen.project,
                right.frozen.project_revision,
                right.frozen.author_cursor,
                right.frozen.root,
                right.frozen.policy,
                right.frozen.fingerprint
            )
        );
        assert_eq!(
            left.frozen.payload_bytes_limit,
            right.frozen.payload_bytes_limit
        );
        assert_eq!(left.entry, right.entry);
        assert_eq!(left.trial_graph, right.trial_graph);
        assert_eq!(
            format!("{:?}", left.library_catalog),
            format!("{:?}", right.library_catalog)
        );
        assert_eq!(left.compiler_fingerprint, right.compiler_fingerprint);
        assert_eq!(left.resources, right.resources);
        assert_eq!(
            format!("{:?}", left.binding_plans),
            format!("{:?}", right.binding_plans)
        );
        assert_eq!(
            left.programs.keys().collect::<Vec<_>>(),
            right.programs.keys().collect::<Vec<_>>()
        );
        for (key, left) in &left.programs {
            let right = &right.programs[key];
            // HashMap order is irrelevant, but every graph/node/pin and source
            // map entry is compared in full. The remaining complete program is
            // compared after removing just these already-compared HashMaps.
            assert_eq!(left.graphs, right.graphs);
            assert_eq!(left.sources.debug_sources, right.sources.debug_sources);
            assert_eq!(left.sources.public_ports, right.sources.public_ports);
            assert_eq!(left.sources.nodes, right.sources.nodes);
            assert_eq!(left.sources.pins, right.sources.pins);
            let mut left = (**left).clone();
            let mut right = (**right).clone();
            left.graphs.clear();
            right.graphs.clear();
            left.sources = Default::default();
            right.sources = Default::default();
            assert_eq!(format!("{left:?}"), format!("{right:?}"));
        }
    }
    #[test]
    fn shared_main_matches_original_freezer_compiler_and_preserves_author_history() {
        pollster::block_on(async {
            let (_directory, session, asset) =
                fixture("SourceParity", db::AssetKind::Blueprint).await;
            let before = (authority(&session), author(&session, asset).await);
            let request = request(&session, AuthorRunEntry::Main);
            let prepared = prepare_source(
                session.as_ref(),
                request.clone(),
                &BTreeMap::new(),
                None,
                OperationContext::default(),
            )
            .await
            .unwrap();
            let frozen = crate::run_input::resolve_main(
                session.as_ref(),
                request.revision,
                request.policy,
                request.limits,
                OperationContext::default(),
            )
            .await
            .unwrap();
            let original = crate::run_compile::prepare_run(
                Arc::new(frozen),
                &blueprint::builtin_operation_specs(),
            )
            .unwrap();
            assert_compiler_parity(&prepared, &original);
            let player = prepare_player(&prepared, &runtime_registry().unwrap()).unwrap();
            assert_eq!(player.programs.len(), prepared.programs.len());
            assert_eq!((authority(&session), author(&session, asset).await), before);
        });
    }
    #[test]
    fn neutral_trial_matches_gui_context_wrapper_and_rejects_stale_document_identity() {
        pollster::block_on(async {
            let (_directory, session, asset) =
                fixture("NeutralTrial", db::AssetKind::Blueprint).await;
            let document = author(&session, asset).await;
            let program = blueprint_editor::decode_program(&document.document.bytes).unwrap();
            let definition = program.attachment.inline_definition().unwrap();
            let graph = definition
                .graphs
                .iter()
                .find(|graph| graph.id == program.main_graph)
                .unwrap();
            let selection = TrialSelection {
                project: document.project,
                asset,
                project_revision: document.project_revision,
                document_revision: document.document.revision,
                definition: definition.id,
                graph: graph.id,
                selected: graph
                    .data
                    .nodes
                    .iter()
                    .find(|node| node.template == blueprint_editor::NodeTemplate::BeginPlay)
                    .map(|node| node.id),
            };
            let before = authority(&session);
            let prepared = prepare_source(
                session.as_ref(),
                request(&session, AuthorRunEntry::GraphTrial(selection)),
                &BTreeMap::new(),
                None,
                OperationContext::default(),
            )
            .await
            .unwrap();
            let context = crate::blueprint_actions::BlueprintEditContext {
                project: selection.project,
                asset,
                project_revision: selection.project_revision,
                document_revision: selection.document_revision,
                graph: blueprint_editor::GraphTarget::Definition {
                    definition: selection.definition,
                    graph: selection.graph,
                },
            };
            let original = crate::run_compile::prepare_graph_trial_from_entry(
                prepared.frozen.clone(),
                &blueprint::builtin_operation_specs(),
                context,
                selection.selected,
            )
            .unwrap();
            assert_compiler_parity(&prepared, &original);
            assert_eq!(prepared.trial_graph, Some(selection));
            let stale = TrialSelection {
                document_revision: selection.document_revision + 1,
                ..selection
            };
            assert!(
                prepare_source(
                    session.as_ref(),
                    request(&session, AuthorRunEntry::GraphTrial(stale)),
                    &BTreeMap::new(),
                    None,
                    OperationContext::default()
                )
                .await
                .is_err()
            );
            assert_eq!(authority(&session), before);
        });
    }
    #[test]
    fn actual_ui_validation_builds_documents_and_rejects_incomplete_behavior_proof() {
        pollster::block_on(async {
            let (_directory, session, asset) =
                fixture("RealUiValidation", db::AssetKind::Custom("ui".into())).await;
            let before = authority(&session);
            let mut prepared = prepare_source(
                session.as_ref(),
                request(&session, AuthorRunEntry::UiTest(asset)),
                &BTreeMap::new(),
                None,
                OperationContext::default(),
            )
            .await
            .unwrap();
            let registry = runtime_registry().unwrap();
            let player = prepare_player(&prepared, &registry).unwrap();
            assert_eq!(
                player.ui_documents.len(),
                1,
                "full UI lowering must run, not metadata-only acceptance"
            );
            assert!(
                crate::player_input::prepare_metadata(&prepared)
                    .unwrap()
                    .ui_documents
                    .is_empty()
            );
            let (_blueprint_directory, blueprint_session, _) =
                fixture("ForeignCodeProof", db::AssetKind::Blueprint).await;
            let code = prepare_source(
                blueprint_session.as_ref(),
                request(&blueprint_session, AuthorRunEntry::Main),
                &BTreeMap::new(),
                None,
                OperationContext::default(),
            )
            .await
            .unwrap();
            let program = code.programs.values().next().unwrap().clone();
            let root = prepared.frozen.root;
            Arc::get_mut(&mut prepared)
                .unwrap()
                .programs
                .insert(root, program);
            assert!(
                prepare_player(&prepared, &registry).is_err(),
                "a real program without the matching author behavior/slot proof cannot install"
            );
            assert_eq!(authority(&session), before);
        });
    }
    #[test]
    fn real_scene_source_cache_and_full_player_validation_preserve_authority() {
        pollster::block_on(async {
            let (_directory, session, asset) = fixture("SceneFactory", db::AssetKind::Scene).await;
            let before = (authority(&session), author(&session, asset).await);
            let cache = Arc::new(editor_resources::resource_cache::ResourceCache::new(
                Default::default(),
            ));
            let prepared = prepare_source(
                session.as_ref(),
                request(&session, AuthorRunEntry::Main),
                &BTreeMap::new(),
                Some(cache),
                OperationContext::default(),
            )
            .await
            .unwrap();
            assert_eq!(
                prepared.scenes.len(),
                1,
                "original full Scene preparation must finish"
            );
            let player = prepare_player(&prepared, &runtime_registry().unwrap()).unwrap();
            assert_eq!(
                player.scenes.len(),
                1,
                "Scene provenance/content validation cannot be metadata-only"
            );
            assert_eq!(player.frozen.root, prepared.frozen.root);
            assert_eq!((authority(&session), author(&session, asset).await), before);
        });
    }

    #[test]
    fn saved_policy_is_explicit_and_budget_or_cancel_never_changes_authority() {
        pollster::block_on(async {
            let (_directory, session, _) = fixture("SourcePolicy", db::AssetKind::Blueprint).await;
            async fn accept(session: &ProjectSessionHandle, command: ProjectCommand) {
                let plan = session
                    .prepare_session_edit(
                        SystemIdGenerator.generate(),
                        command,
                        "unsaved-policy author fixture".into(),
                        request(session, AuthorRunEntry::Main).revision,
                        session.edit_cursor().unwrap(),
                    )
                    .await
                    .unwrap();
                let accepted = session.apply_prepared_session_edit(plan).await.unwrap();
                assert_eq!(
                    accepted.status,
                    cell_project::ProjectSessionEditStatus::AcceptedInSession
                );
            }
            accept(
                &session,
                ProjectCommand::CreateAsset {
                    parent: ProjectEntryRef::Project {
                        id: session.manifest().project_id,
                    },
                    name: "Unsaved main.bp".into(),
                    kind: db::AssetKind::Blueprint,
                },
            )
            .await;
            let unsaved_main = session
                .current_catalog()
                .unwrap()
                .assets
                .values()
                .find(|asset| asset.display_name == "Unsaved main.bp")
                .unwrap()
                .id;
            accept(
                &session,
                ProjectCommand::SetEntrypoint {
                    role: "main".into(),
                    asset: Some(unsaved_main),
                },
            )
            .await;
            assert!(
                !session
                    .session_is_fully_published(
                        session.manifest().project_id,
                        session.edit_cursor().unwrap(),
                    )
                    .unwrap()
            );
            let mut saved = request(&session, AuthorRunEntry::Main);
            saved.policy = RunReadPolicy::SavedPublished;
            let before = authority(&session);
            assert!(
                prepare_source(
                    session.as_ref(),
                    saved,
                    &BTreeMap::new(),
                    None,
                    OperationContext::default()
                )
                .await
                .is_err(),
                "unsaved bodies cannot silently become SavedPublished"
            );
            let mut limited = request(&session, AuthorRunEntry::Main);
            limited.limits.assets = 0;
            assert!(
                prepare_source(
                    session.as_ref(),
                    limited,
                    &BTreeMap::new(),
                    None,
                    OperationContext::default()
                )
                .await
                .is_err()
            );
            let cancelled = OperationContext::default();
            cancelled.cancellation.cancel();
            assert!(
                prepare_source(
                    session.as_ref(),
                    request(&session, AuthorRunEntry::Main),
                    &BTreeMap::new(),
                    None,
                    cancelled
                )
                .await
                .is_err()
            );
            assert_eq!(authority(&session), before);
            let save = session
                .prepare_session_save(
                    SystemIdGenerator.generate(),
                    None,
                    "publish saved-policy fixture".into(),
                    request(&session, AuthorRunEntry::Main).revision,
                    session.edit_cursor().unwrap(),
                )
                .await
                .unwrap();
            let saved = session.apply_prepared_session_save(save).await.unwrap();
            assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
            assert!(
                session
                    .session_is_fully_published(session.manifest().project_id, saved.saved_through)
                    .unwrap()
            );
            let before = authority(&session);
            let mut saved = request(&session, AuthorRunEntry::Main);
            saved.policy = RunReadPolicy::SavedPublished;
            let prepared = prepare_source(
                session.as_ref(),
                saved,
                &BTreeMap::new(),
                None,
                OperationContext::default(),
            )
            .await
            .unwrap();
            assert_eq!(prepared.frozen.policy, RunReadPolicy::SavedPublished);
            assert_eq!(prepared.frozen.root.asset, unsaved_main);
            assert!(prepared.frozen.root.pinned.is_some());
            assert_eq!(authority(&session), before);
        });
    }
    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn accepted_edit_after_capture_rejects_original_cursor_without_refreshing_it() {
        pollster::block_on(async {
            let (_directory, session, asset) =
                fixture("StaleCursor", db::AssetKind::Blueprint).await;
            let original = request(&session, AuthorRunEntry::Main);
            let edit = session
                .accept_session_edit(
                    SystemIdGenerator.generate(),
                    ProjectCommand::RenameEntry {
                        target: ProjectEntryRef::Asset { id: asset },
                        name: "Renamed.bp".into(),
                    },
                    "actual edit after source capture".into(),
                    original.revision,
                    session.edit_cursor().unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                edit.status,
                cell_project::ProjectSessionEditStatus::AcceptedInSession
            );
            let before = authority(&session);
            assert!(
                prepare_source(
                    session.as_ref(),
                    original,
                    &BTreeMap::new(),
                    None,
                    OperationContext::default()
                )
                .await
                .is_err()
            );
            assert_eq!(authority(&session), before);
        });
    }
    #[test]
    fn external_package_requires_the_existing_explicit_execution_grant() {
        pollster::block_on(async {
            let (_directory, session, asset) =
                fixture("PendingPermission", db::AssetKind::Blueprint).await;
            let project = session.manifest().project_id;
            let revision = request(&session, AuthorRunEntry::Main).revision;
            let candidate = blueprint_editor::prepare_function_package_import(
                session.as_ref(),
                include_bytes!(
                    "../../../blueprint_function_wasm/fixtures/function-library-probe.cellfn"
                ),
                ProjectEntryRef::Project { id: project },
                db::AssetPath::new("Probe.cellfunclib").unwrap(),
                "Probe".into(),
                revision,
                OperationContext::default(),
            )
            .await
            .unwrap();
            assert_eq!(
                session
                    .apply_prepared(candidate.prepared)
                    .await
                    .unwrap()
                    .status,
                ProjectCommandStatus::AcceptedInSession
            );
            let cursor = session.edit_cursor().unwrap();
            let saved = session
                .save_all_session_edits(
                    SystemIdGenerator.generate(),
                    "publish imported function package".into(),
                    revision,
                    cursor,
                )
                .await
                .unwrap();
            assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
            assert_eq!(saved.saved_through, cursor);
            let revision = request(&session, AuthorRunEntry::Main).revision;
            let catalog = crate::function_library_catalog::read_project_function_catalog(
                session.as_ref(),
                project,
                revision,
                OperationContext::default(),
            )
            .await
            .unwrap();
            let entry = catalog
                .iter()
                .flat_map(|package| &package.entries)
                .find(|entry| entry.reference.identity.function_id == "lerp")
                .unwrap()
                .clone();
            let library_namespace = entry.library.namespace;
            async fn edit(
                session: &ProjectSessionHandle,
                asset: db::AssetId,
                kind: blueprint_editor::author_commands::BlueprintEditKind,
            ) {
                let source = author(session, asset).await;
                let program = blueprint_editor::decode_program(&source.document.bytes).unwrap();
                let definition = program.attachment.inline_definition().unwrap();
                let graph = definition
                    .graphs
                    .iter()
                    .find(|graph| graph.id == program.main_graph)
                    .unwrap();
                let document =
                    blueprint_editor::BlueprintEditor::from_graph_data(&graph.data).unwrap();
                let plan =
                    blueprint_editor::author_commands::BlueprintAuthorPlan::from_kind_for_graph(
                        asset,
                        blueprint_editor::GraphTarget::Definition {
                            definition: definition.id,
                            graph: graph.id,
                        },
                        &document,
                        kind,
                    )
                    .unwrap()
                    .unwrap();
                command(
                    session,
                    ProjectCommand::ApplySemanticAction {
                        asset,
                        request: cell_semantics::SemanticActionRequest {
                            request_id: SystemIdGenerator.generate(),
                            target: plan.target,
                            operation: plan.operation.parse().unwrap(),
                            arguments: plan.arguments,
                            expected_revision: Some(source.document.revision),
                            dry_run: false,
                        },
                    },
                )
                .await;
            }
            edit(
                &session,
                asset,
                blueprint_editor::author_commands::BlueprintEditKind::CreateLibraryCall {
                    entry,
                    position: math::Vec2::new(200., 100.),
                },
            )
            .await;
            let source = author(&session, asset).await;
            let program = blueprint_editor::decode_program(&source.document.bytes).unwrap();
            let definition = program.attachment.inline_definition().unwrap();
            let graph = definition
                .graphs
                .iter()
                .find(|graph| graph.id == program.main_graph)
                .unwrap();
            let editor = blueprint_editor::BlueprintEditor::from_graph_data(&graph.data).unwrap();
            let start = editor
                .nodes
                .iter()
                .find(|node| node.template == blueprint_editor::NodeTemplate::BeginPlay)
                .unwrap();
            let call = editor
                .nodes
                .iter()
                .find(|node| node.template == blueprint_editor::NodeTemplate::LibraryCall)
                .unwrap();
            let pin = |node: &blueprint_editor::BlueprintNode, key: &str| {
                (0..node.pin_count())
                    .find(|index| node.pin(*index).is_some_and(|pin| pin.id.as_ref() == key))
                    .and_then(|index| node.pin_id(index))
                    .unwrap()
            };
            edit(
                &session,
                asset,
                blueprint_editor::author_commands::BlueprintEditKind::Connect {
                    from_node: start.id,
                    from_pin: pin(start, "then"),
                    to_node: call.id,
                    to_pin: pin(call, "exec"),
                },
            )
            .await;
            for (key, value) in [("a", 0.0), ("b", 1.0), ("t", 0.5)] {
                let port = blueprint_editor::function_library::derive_port_id(
                    library_namespace,
                    "lerp",
                    blueprint_editor::function_library::CallablePortRole::Input,
                    key,
                )
                .unwrap();
                edit(
                    &session,
                    asset,
                    blueprint_editor::author_commands::BlueprintEditKind::SetProperty {
                        node: call.id,
                        name: "blueprint.library_input".into(),
                        value: blueprint_editor::function_library::override_value(
                            port,
                            cell_semantics::SemanticValue::Number(value),
                        ),
                    },
                )
                .await;
            }
            let before = (authority(&session), author(&session, asset).await);
            let grants = BTreeMap::new();
            let result = prepare_source(
                session.as_ref(),
                request(&session, AuthorRunEntry::Main),
                &grants,
                None,
                OperationContext::default(),
            )
            .await;
            let message = match result {
                Err(message) => message,
                Ok(_) => panic!("external function package cannot be auto-approved"),
            };
            assert!(message.contains("请先批准"), "{message}");
            assert!(grants.is_empty());
            assert_eq!((authority(&session), author(&session, asset).await), before);
        });
    }
}
